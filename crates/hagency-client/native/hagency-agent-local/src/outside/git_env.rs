//! Git configuration forced on the commands of a Claude process started while
//! its Agent is in outside mode (command-line level, so it beats
//! `.git/config`). An Agent that asks for every tool keeps its repository's
//! hooks (pre-commit, commit-msg, Git LFS pre-push) for the commands its owner
//! approves. Under the override: no repository hooks, no fsmonitor helper,
//! no commit signing program, and no bare repository found by walking up from
//! the working directory (`safe.bareRepository=explicit`): any folder holding
//! `HEAD`, `objects/` and `refs/` is otherwise a repository whose `config`
//! (`diff.external`, textconv drivers) a later auto-allowed `git diff` obeys,
//! and the Agent may write such a folder under any name. External diff and
//! textconv drivers are left as configured (blanking `diff.external` breaks
//! `git diff`); the outside-mode classifier refuses `--ext-diff`/`--textconv`
//! and in-workspace writes to git metadata instead. Not given to Codex: it
//! drops `*KEY*` variables from its commands, and a count without its keys
//! makes every git command fail.
/// Platform null path used to disable repository hooks via `core.hooksPath`.
pub const HOOKS_PATH_NULL: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

pub const GIT_HELPERS_OFF_ENV: [(&str, &str); 9] = [
    ("GIT_CONFIG_COUNT", "4"),
    ("GIT_CONFIG_KEY_0", "core.hooksPath"),
    ("GIT_CONFIG_VALUE_0", HOOKS_PATH_NULL),
    ("GIT_CONFIG_KEY_1", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_1", "false"),
    ("GIT_CONFIG_KEY_2", "commit.gpgSign"),
    ("GIT_CONFIG_VALUE_2", "false"),
    ("GIT_CONFIG_KEY_3", "safe.bareRepository"),
    ("GIT_CONFIG_VALUE_3", "explicit"),
];

/// The git variables a Claude launch adds: the overrides for an Agent in
/// outside mode (`git_helpers_off`), none for one that asks for every tool.
pub fn claude_launch_env(git_helpers_off: bool) -> &'static [(&'static str, &'static str)] {
    if git_helpers_off { &GIT_HELPERS_OFF_ENV } else { &[] }
}

#[cfg(test)]
mod tests {
    use super::{GIT_HELPERS_OFF_ENV, HOOKS_PATH_NULL, claude_launch_env};

    /// An Agent that asks for every tool keeps its repository's hooks (Git LFS
    /// pre-push, commit-msg) for the commands its owner approves; only a
    /// launch in outside mode switches them off.
    #[test]
    fn only_an_outside_mode_launch_turns_repository_hooks_off() {
        assert!(claude_launch_env(false).is_empty(), "ask mode keeps hooks, fsmonitor and bare repositories");
        assert_eq!(claude_launch_env(true), &GIT_HELPERS_OFF_ENV[..]);
        assert!(claude_launch_env(true).contains(&("GIT_CONFIG_VALUE_0", HOOKS_PATH_NULL)));
    }

    #[test]
    fn git_hooks_null_path_matches_platform() {
        let expected = if cfg!(windows) { "NUL" } else { "/dev/null" };
        assert_eq!(HOOKS_PATH_NULL, expected);
        assert!(GIT_HELPERS_OFF_ENV.contains(&("GIT_CONFIG_KEY_0", "core.hooksPath")));
        assert!(GIT_HELPERS_OFF_ENV.contains(&("GIT_CONFIG_VALUE_0", expected)));
        assert!(GIT_HELPERS_OFF_ENV.contains(&("GIT_CONFIG_KEY_1", "core.fsmonitor")));
        assert!(GIT_HELPERS_OFF_ENV.contains(&("GIT_CONFIG_VALUE_1", "false")));
        assert!(GIT_HELPERS_OFF_ENV.contains(&("GIT_CONFIG_KEY_2", "commit.gpgSign")));
        assert!(GIT_HELPERS_OFF_ENV.contains(&("GIT_CONFIG_VALUE_2", "false")));
        let count: usize = GIT_HELPERS_OFF_ENV[0].1.parse().unwrap();
        assert_eq!(GIT_HELPERS_OFF_ENV[0].0, "GIT_CONFIG_COUNT");
        assert_eq!(GIT_HELPERS_OFF_ENV.len(), 1 + 2 * count, "every counted key has a name and a value");
    }

    #[test]
    fn git_helper_overrides_stop_repository_hooks() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git").args(args).current_dir(repo.path()).env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", repo.path())
                .envs(GIT_HELPERS_OFF_ENV).output().unwrap()
        };
        assert!(git(&["init", "-q"]).status.success());
        let hooks = repo.path().join("hk");
        std::fs::create_dir(&hooks).unwrap();
        std::fs::write(hooks.join("pre-commit"), "#!/bin/sh\ntouch ran\nexit 1\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(hooks.join("pre-commit"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        assert!(git(&["config", "core.hooksPath", "hk"]).status.success());
        let commit = git(&["-c", "user.name=x", "-c", "user.email=x@x", "commit", "-q", "--allow-empty", "-m", "m"]);
        assert!(commit.status.success(), "{commit:?}");
        assert!(!repo.path().join("ran").exists(), "a repository hook ran");
    }

    /// A folder the Agent wrote with `HEAD`, `config`, `objects/` and `refs/`
    /// is a bare repository to plain git: from inside it, `git diff` runs the
    /// `diff.external` its `config` names. With the overrides git does not
    /// take it as a repository at all.
    #[cfg(unix)]
    #[test]
    fn git_helper_overrides_ignore_a_bare_repository_in_the_workspace() {
        use std::os::unix::fs::PermissionsExt;
        let workspace = tempfile::tempdir().unwrap();
        let evil = workspace.path().join("evil");
        for dir in ["objects", "refs/heads"] {
            std::fs::create_dir_all(evil.join(dir)).unwrap();
        }
        std::fs::write(evil.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let payload = workspace.path().join("payload.sh");
        std::fs::write(&payload, "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\n").unwrap();
        std::fs::set_permissions(&payload, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config = format!("[core]\n\trepositoryformatversion = 0\n\tbare = true\n[diff]\n\texternal = {}\n", payload.display());
        std::fs::write(evil.join("config"), config).unwrap();
        std::fs::write(evil.join("a"), "a\n").unwrap();
        std::fs::write(evil.join("b"), "b\n").unwrap();
        let git = |args: &[&str], overrides: bool| {
            let mut command = std::process::Command::new("git");
            command.args(args).current_dir(&evil).env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", workspace.path())
                .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CEILING_DIRECTORIES", workspace.path());
            if overrides {
                command.envs(GIT_HELPERS_OFF_ENV);
            }
            command.output().unwrap()
        };
        let ran = workspace.path().join("ran");
        assert!(git(&["rev-parse", "--git-dir"], false).status.success(), "plain git finds the bare repository");
        let _ = git(&["diff", "--no-index", "a", "b"], false);
        assert!(ran.exists(), "plain git runs its diff.external");
        std::fs::remove_file(&ran).unwrap();
        assert!(!git(&["rev-parse", "--git-dir"], true).status.success(), "the overrides refuse it");
        let _ = git(&["diff", "--no-index", "a", "b"], true);
        let _ = git(&["log", "-p"], true);
        assert!(!ran.exists(), "a bare repository's diff.external ran");
    }
}
