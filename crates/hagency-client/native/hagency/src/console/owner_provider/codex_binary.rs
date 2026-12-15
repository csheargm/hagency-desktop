//! Resolve npm and pnpm launchers without running their shell or Node runtime.
use super::{ProviderError, failure};
use std::{
    fs::File,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

const PACKAGE_ENTRY: &str = "@openai/codex/bin/codex.js";

pub(super) fn for_managed_launch(program: PathBuf) -> Result<PathBuf, ProviderError> {
    let entry = if program.ends_with(PACKAGE_ENTRY) {
        program.clone()
    } else {
        let unavailable = || failure(503, "codex_binary_unavailable");
        let mut file = File::open(&program).map_err(|_| unavailable())?;
        let mut prefix = [0; 2];
        file.read_exact(&mut prefix).map_err(|_| unavailable())?;
        if prefix != *b"#!" {
            return Ok(program);
        }
        pnpm_entry(&program, file).ok_or_else(unavailable)?
    };
    entry.parent().and_then(Path::parent)
        .and_then(|package| package.canonicalize().ok())
        .filter(|package| package.ends_with("node_modules/@openai/codex"))
        .and_then(|package| packaged_binary(&package))
        .ok_or(failure(503, "codex_binary_unavailable"))
}

fn pnpm_entry(program: &Path, file: File) -> Option<PathBuf> {
    let mut script = String::new();
    file.take(16 * 1024).read_to_string(&mut script).ok()?;
    let parent = program.parent()?;
    script.lines().find_map(|line| {
        let command = line.trim_start().strip_prefix("exec ")?;
        let target = command.split('"').skip(1).step_by(2).find_map(|word| word.strip_prefix("$basedir/").filter(|path| {
            let path = Path::new(path);
            path.is_relative() && path.ends_with(PACKAGE_ENTRY)
        }))?;
        Some(parent.join(target))
    })
}

fn platform_package() -> Option<(&'static str, &'static str)> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("codex-darwin-arm64", "aarch64-apple-darwin"),
        ("macos", "x86_64") => ("codex-darwin-x64", "x86_64-apple-darwin"),
        ("linux", "aarch64") => ("codex-linux-arm64", "aarch64-unknown-linux-musl"),
        ("linux", "x86_64") => ("codex-linux-x64", "x86_64-unknown-linux-musl"),
        _ => return None,
    })
}

fn packaged_binary(package: &Path) -> Option<PathBuf> {
    let (platform, triple) = platform_package()?;
    // npm may nest the optional platform package or hoist it; pnpm links
    // it next to the canonical @openai/codex package in the virtual store.
    for root in [
        package.join("node_modules/@openai").join(platform),
        package.parent()?.join(platform),
        package.to_owned(),
    ] {
        let vendor = root.join("vendor").join(triple);
        for relative in ["bin/codex", "codex"] {
            if let Ok(path) = vendor.join(relative).canonicalize()
                && is_native_executable(&path)
            {
                return Some(path);
            }
        }
    }
    None
}

fn is_native_executable(path: &Path) -> bool {
    if !path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
        return false;
    }
    let mut magic = [0; 4];
    File::open(path).and_then(|mut file| file.read_exact(&mut magic)).is_ok()
        && match std::env::consts::OS {
            "macos" => matches!(u32::from_be_bytes(magic), 0xfeedfacf | 0xcffaedfe | 0xcafebabe | 0xbebafeca | 0xcafebabf | 0xbfbafeca),
            "linux" => magic == *b"\x7fELF",
            _ => false,
        }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux"), any(target_arch = "aarch64", target_arch = "x86_64")))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn managed_codex_rejects_an_unresolved_launcher_script() {
        let temp = tempfile::tempdir().unwrap();
        let launcher = temp.path().canonicalize().unwrap().join("codex");
        std::fs::write(&launcher, "#!/bin/sh\nexec volta run codex \"$@\"\n").unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(for_managed_launch(launcher).unwrap_err().code, "codex_binary_unavailable");
    }

    #[test]
    fn managed_npm_codex_resolves_the_legacy_vendored_binary() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let package = root.join("lib/node_modules/@openai/codex");
        let entry = package.join("bin/codex.js");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "#!/usr/bin/env node\n").unwrap();
        std::fs::create_dir(root.join("bin")).unwrap();
        let launcher = root.join("bin/codex");
        symlink(&entry, &launcher).unwrap();
        let (_, triple) = platform_package().unwrap();
        let binary = package.join("vendor").join(triple).join("codex");
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::write(&binary, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let program = launcher.canonicalize().unwrap();
        assert_eq!(for_managed_launch(program.clone()).unwrap_err().code, "codex_binary_unavailable");
        std::fs::remove_file(&binary).unwrap();
        symlink("/usr/bin/true", &binary).unwrap();
        let executable = for_managed_launch(program).unwrap();
        assert_eq!(executable, binary.canonicalize().unwrap());
        assert!(std::process::Command::new(executable).env_clear().env("PATH", "").status().unwrap().success());
    }

    #[test]
    fn managed_pnpm_codex_uses_the_linked_platform_package() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let scope = "global/5/.pnpm/@openai+codex@0.174.0/node_modules/@openai";
        let entry = format!("{scope}/codex/bin/codex.js");
        std::fs::create_dir_all(root.join(&entry).parent().unwrap()).unwrap();
        std::fs::write(root.join(&entry), "#!/usr/bin/env node\n").unwrap();
        let launcher = root.join("codex");
        std::fs::write(&launcher, format!("#!/bin/sh\n  exec \"$basedir/node\" \"$basedir/{entry}\" \"$@\"\n")).unwrap();
        let (platform, triple) = platform_package().unwrap();
        let native = root.join("platform-package");
        let binary = native.join("vendor").join(triple).join("bin/codex");
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        symlink("/usr/bin/true", &binary).unwrap();
        symlink(&native, root.join(scope).join(platform)).unwrap();
        assert_eq!(for_managed_launch(launcher).unwrap(), binary.canonicalize().unwrap());
    }
}
