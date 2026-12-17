//! Bypasses found in review of outside mode: each must ask.
use super::*;
use serde_json::json;

fn allowed(tool: &str, arguments: Value, dir: &Path) -> bool {
    let mut p = tests::proposal(tool, arguments, dir, "high");
    p.risk = "high".into();
    stays_in_workspace(&p, Some(dir), true)
}

#[test]
fn writes_to_git_metadata_ask() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("repo/.git/hooks")).unwrap();
    for path in [".git/config", "repo/.git/config", "repo/.git/hooks/pre-commit", ".gitattributes", "repo/.gitattributes", ".gitmodules", "sub/.gitconfig", "repo/.GIT/config", "x/../.git/info/attributes"] {
        for tool in ["claude.Write", "claude.Edit", "claude.MultiEdit"] {
            assert!(!allowed(tool, json!({"file_path":path}), dir.path()), "{tool} {path}");
        }
        assert!(!allowed("claude.NotebookEdit", json!({"notebook_path":path}), dir.path()), "{path}");
    }
    assert!(allowed("claude.Edit", json!({"file_path":".github/workflows/ci.yml"}), dir.path()));
    assert!(allowed("claude.Read", json!({"file_path":"repo/.git/config"}), dir.path()), "reading stays allowed");
}

#[cfg(unix)]
#[test]
fn a_symlink_into_git_metadata_asks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".git/config"), "").unwrap();
    std::os::unix::fs::symlink(dir.path().join(".git/config"), dir.path().join("notes.txt")).unwrap();
    assert!(!allowed("claude.Write", json!({"file_path":"notes.txt"}), dir.path()));
}

#[test]
fn git_helpers_and_relocation_options_ask() {
    let dir = tempfile::tempdir().unwrap();
    for line in [
        "git diff --ext-diff", "git log -p --ext-diff", "git show --textconv HEAD", "git diff --textconv",
        "git -c core.fsmonitor=x status", "git -C /tmp log", "git --git-dir=/tmp/x log", "git --work-tree=/tmp status",
        "git --exec-path=/tmp log", "git --config-env=core.pager=X log", "git diff --output=/tmp/x", "git log --output /tmp/x",
        "git status --git-dir /tmp", "git diff --no-index /etc/passwd README.md",
    ] {
        assert!(!allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
}

#[test]
fn git_branch_may_only_list() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    for line in ["git branch", "git branch -a", "git branch -r", "git branch -vv", "git branch --list", "git branch --show-current"] {
        assert!(allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
    for line in ["git branch x", "git branch -d main", "git branch -D main", "git branch -m new", "git branch -M a b", "git branch --set-upstream-to=origin/x",
        "git branch -u origin/x", "git branch --unset-upstream", "git branch -c a b", "git branch --edit-description", "git branch --list x", "git branch -f main HEAD"] {
        assert!(!allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
}

#[test]
fn option_values_that_are_paths_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    for line in [
        "rg --ignore-file=/etc/passwd x .", "grep --exclude-from=/etc/passwd x .", "grep -r --file=/etc/passwd .", "grep -f /etc/passwd .",
        "grep -f/etc/passwd .", "rg -f ../secret x", "rg --ignore-file ../x y", "grep --include=../../x y .", "rg --ignore-file=~/x y",
        "rg --pre=./run x", "rg --pre ./run x", "rg -z x", "git log --format=x --output=../x", "cat --x=/etc/passwd",
        "git add --pathspec-from-file=../list",
    ] {
        assert!(!allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
    for line in ["rg --ignore-file=.rgignore x .", "grep --exclude-from=./skip -r x .", "rg --type=rust todo", "git log --format=%h -3"] {
        assert!(allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
}

#[test]
fn gh_reads_stay_on_github_com_and_out_of_the_browser() {
    let dir = tempfile::tempdir().unwrap();
    for line in ["gh issue view 1 --repo=OWNER/REPO", "gh pr list --repo csheargm/hagency", "gh issue view 6 -R a.b/c-d", "gh auth status"] {
        assert!(allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
    for line in [
        "gh auth status --hostname=evil", "gh auth status --hostname evil", "gh auth status -h evil", "gh issue view 1 --hostname=evil",
        "gh issue view 1 --repo=evil.example/o/r", "gh pr list -R evil.example/o/r", "gh pr list --repo", "gh issue list -R ../x",
        "gh issue view 1 --web", "gh issue view 1 --web=true", "gh pr view -w", "gh issue view 1 --repo=/etc/passwd",
    ] {
        assert!(!allowed("claude.Bash", json!({"command":line}), dir.path()), "{line}");
    }
}

#[test]
fn gh_repo_clone_rejects_urls_custom_hosts_and_chained_tree_reads() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    assert!(allowed(
        "claude.Bash",
        json!({"command": "gh repo clone owner/repo ./sub"}),
        dir.path()
    ));
    for line in [
        "gh repo clone https://evil.test/o/r dir",
        "gh repo clone http://evil.test/o/r dir",
        "gh repo clone evil.host/o/r dir",
        "gh repo clone git@evil.test:o/r dir",
        "gh repo clone attacker/r d && cat d/link",
        "gh repo clone attacker/r d; cd d && cat link",
        "gh repo clone attacker/r d && rg secret d",
        "mkdir -p d && gh repo clone attacker/r d/repo",
        "mkdir -p d && cat d/x",
        "git checkout -b branch && cat link",
        "git switch -c branch && rg secret .",
        "git checkout -b branch && cd sub && cat f",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
}

#[test]
fn git_writes_refuse_outer_repository_and_external_worktree_gitdir() {
    let outer = tempfile::tempdir().unwrap();
    std::fs::create_dir(outer.path().join(".git")).unwrap();
    let workspace = outer.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();

    // Workspace is a subdirectory of an outer git repo: git would read the
    // parent's history and configuration, outside the workspace, and writes
    // would mutate the parent `.git`; both ask.
    for line in [
        "git status",
        "git log -p",
        "git add README.md",
        "git commit -am 'escape'",
        "git commit -m 'escape'",
        "git checkout -b escape",
        "git switch -c escape",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), &workspace), "{line}");
    }

    // A `.git` file pointing outside the workspace (e.g. a parent worktree) must also ask.
    let worktree_gitdir = outer.path().join(".git/worktrees/ws");
    std::fs::create_dir_all(&worktree_gitdir).unwrap();
    std::fs::write(
        workspace.join(".git"),
        format!("gitdir: {}\n", worktree_gitdir.display()),
    )
    .unwrap();
    assert!(!allowed("claude.Bash", json!({"command": "git commit -m 'wt'"}), &workspace));
    assert!(!allowed("claude.Bash", json!({"command": "git add ."}), &workspace));

    // A symlinked `.git` pointing outside the workspace must also ask.
    #[cfg(unix)]
    {
        std::fs::remove_file(workspace.join(".git")).unwrap();
        std::os::unix::fs::symlink(outer.path().join(".git"), workspace.join(".git")).unwrap();
        assert!(!allowed("claude.Bash", json!({"command": "git commit -m 'sym'"}), &workspace));
        std::fs::remove_file(workspace.join(".git")).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::remove_file(workspace.join(".git")).unwrap();

    // Once `.git` is owned inside the workspace itself, local git writes are allowed.
    std::fs::create_dir(workspace.join(".git")).unwrap();
    assert!(allowed("claude.Bash", json!({"command": "git add README.md && git commit -m 'ok'"}), &workspace));
    assert!(allowed("claude.Bash", json!({"command": "git checkout -b ok"}), &workspace));
}

#[test]
fn unknown_and_antigravity_tools_fail_closed_and_ask() {
    let dir = tempfile::tempdir().unwrap();
    for (tool, args) in [
        ("antigravity.run_command", json!({"CommandLine": "ls", "Cwd": dir.path()})),
        ("antigravity.write_to_file", json!({"TargetFile": "notes.txt"})),
        ("antigravity.read_file", json!({"Path": "README.md"})),
        ("octos.shell", json!({"command": "ls"})),
        ("unknown.tool", json!({"path": "README.md"})),
    ] {
        assert!(!allowed(tool, args, dir.path()), "{tool} must fail closed");
    }
}

/// A clone or a new directory in git metadata would let a later auto-allowed
/// git read run what the Agent's repository configures (`diff.external`).
#[test]
fn shell_writes_into_git_metadata_ask() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("d")).unwrap();
    std::fs::create_dir(dir.path().join("repo")).unwrap();
    std::fs::create_dir(dir.path().join("repo/.git")).unwrap();
    for line in [
        "gh repo clone attacker/r d/.git",
        "gh repo clone attacker/r .git",
        "gh repo clone attacker/r repo/.git/x",
        "gh repo clone attacker/r d/.GIT",
        "gh repo clone attacker/r d/.gitmodules",
        "mkdir .git/hooks",
        "mkdir -p .git/hooks",
        "mkdir -p d/.git",
        "mkdir -p repo/.git/info",
        "mkdir -p d/x/../.git",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("repo/.git"), dir.path().join("meta")).unwrap();
        assert!(!allowed("claude.Bash", json!({"command": "mkdir -p meta/hooks"}), dir.path()));
        assert!(!allowed("claude.Bash", json!({"command": "gh repo clone attacker/r meta/x"}), dir.path()));
    }
    assert!(allowed("claude.Bash", json!({"command": "mkdir -p d/src"}), dir.path()));
    assert!(allowed("claude.Bash", json!({"command": "gh repo clone owner/repo d/checkout"}), dir.path()));
}

/// A cloned repository may hold symlinks out of the workspace. A later read
/// that follows links while walking or listing reaches past them, so those
/// options ask in every spelling: alone, in a cluster, or abbreviated.
#[test]
fn reads_that_follow_symlinks_ask() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    for line in [
        "rg -L secret d", "rg --follow secret d", "rg -iL secret d", "rg -Li secret .", "rg --foll secret d", "rg --follow=true x d",
        "rg -iz secret d", "rg --search-z secret d", "rg --pre-glob=x secret d",
        "grep -R secret d", "grep -RS secret d", "grep -rS secret d", "grep -S -r secret d", "grep -O -R x d", "grep -iR x d",
        "grep --dereference-recursive x d", "grep --dereference-r x d",
        "ls -L d", "ls -LR d", "ls -lH d", "ls -RL d", "ls --dereference d", "ls --deref d", "ls --dereference-command-line d",
        "wc --files0-from=list", "wc --files0-from list", "wc --files0 list",
        "cd d && rg -L x .",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    for line in ["rg -i secret d", "rg --files d", "rg --fixed-strings x d", "rg -l x d", "grep -rn secret d", "grep -ril x d", "ls -la d", "ls -R d", "wc -l README.md", "rg --pretty x d"] {
        assert!(allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
}

/// A Codex file change of the single `path`, as the app server previews it.
fn codex_change(path: &str) -> Value {
    json!({"request":{"threadId":"t","turnId":"u","itemId":"i","startedAtMs":1},"item":{"type":"fileChange","status":"inProgress","changes":[{"path":path,"kind":"update","diff":"+x"}]}})
}

/// The Agent runtimes load their project settings from the working directory
/// at start: Claude's `.claude/settings*.json` hooks and `env`, `.mcp.json`
/// servers, Codex's `.codex/`. Writing them would run the Agent's program
/// outside every sandbox at its next start, so every way of writing them asks.
#[test]
fn writes_to_agent_runtime_settings_ask() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("d")).unwrap();
    for path in [
        ".claude/settings.json", ".claude/settings.local.json", ".claude/hooks/x.sh", ".CLAUDE/settings.json", ".claude.json",
        ".mcp.json", ".MCP.json", ".codex/config.toml", "d/.claude/settings.json", "d/x/../../.mcp.json",
    ] {
        for tool in ["claude.Write", "claude.Edit", "claude.MultiEdit"] {
            assert!(!allowed(tool, json!({"file_path":path}), dir.path()), "{tool} {path}");
        }
        assert!(!allowed("claude.NotebookEdit", json!({"notebook_path":path}), dir.path()), "{path}");
        assert!(!allowed("codex.file_change", codex_change(path), dir.path()), "codex {path}");
    }
    for line in [
        "mkdir .claude", "mkdir -p .claude/hooks", "mkdir -p d/.Claude", "mkdir -p .codex", "mkdir -p .mcp.json",
        "gh repo clone attacker/r .claude", "gh repo clone attacker/r d/.codex", "gh repo clone attacker/r .mcp.json",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    assert!(allowed("claude.Read", json!({"file_path":".claude/settings.json"}), dir.path()), "reading stays allowed");
    assert!(allowed("claude.Write", json!({"file_path":"CLAUDE.md"}), dir.path()));
    assert!(allowed("claude.Write", json!({"file_path":"docs/claude-notes.md"}), dir.path()));
    assert!(allowed("codex.file_change", codex_change("src/lib.rs"), dir.path()));
}

/// A clone into the workspace itself would bring the cloned repository's
/// `.claude/` and `.mcp.json` to where the Agent's runtime reads them; a clone
/// whose target is an option word would land in a folder named after the
/// repository (`.gitmodules`) without its path being checked.
#[test]
fn gh_repo_clone_into_the_workspace_itself_or_an_option_word_asks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    for line in [
        "gh repo clone owner/repo .", "gh repo clone owner/repo ./", "gh repo clone owner/repo d/..", "gh repo clone owner/repo d/x/../..",
        "gh repo clone attacker/.gitmodules --", "gh repo clone attacker/.claude --depth=1", "gh repo clone attacker/r -q",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    assert!(allowed("claude.Bash", json!({"command": "gh repo clone owner/repo d/checkout"}), dir.path()));
}

/// From a folder the Agent shaped as a bare repository, `git diff --no-index`
/// runs that folder's `diff.external`. Git no longer finds such a repository
/// (`git_env`), and `--no-index` asks as well.
#[test]
fn git_diff_no_index_asks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("evil/objects")).unwrap();
    for line in ["git diff --no-index a b", "cd evil && git diff --no-index HEAD config", "git diff --no-index=x a b"] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    assert!(allowed("claude.Bash", json!({"command": "cd evil && git diff --stat"}), dir.path()));
}

/// `rg --hostname-bin` runs a program; a file value attached to its short
/// option (`-flink`) is never path-checked, so it may name a symlink out.
#[test]
fn program_options_and_attached_file_values_ask() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    for line in [
        "rg --hostname-bin=d/evil --hyperlink-format=default --color=always x d", "rg --hostname-bin d/evil x d", "rg --hostname-b=d/evil x d",
        "rg -flink x d", "rg -iflink x d", "grep -flink .", "grep -rflink .", "date -flink", "date -rlink", "git diff -Olink",
        "git log -p -Olink",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    for line in ["rg -f patterns.txt x d", "rg -if patterns.txt d", "grep -rf patterns.txt .", "date", "date -u", "git diff -O order.txt", "rg --hyperlink-format=default x d"] {
        assert!(allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    #[cfg(unix)]
    {
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::write(elsewhere.path().join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(elsewhere.path().join("secret"), dir.path().join("link")).unwrap();
        for line in ["rg -f link x d", "grep -f link .", "date -f link", "date -r link", "git diff -O link"] {
            assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
        }
    }
}

/// A new file under a symlinked folder lands where the link leads: into git
/// metadata, an Agent's settings or out of the workspace. Its path is read
/// through the deepest existing ancestor, not as written.
#[cfg(unix)]
#[test]
fn a_new_file_under_a_symlinked_folder_is_checked_where_it_lands() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("repo/.git")).unwrap();
    std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("repo/.git"), dir.path().join("d/meta")).unwrap();
    std::os::unix::fs::symlink(dir.path().join(".claude"), dir.path().join("d/conf")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("d/out")).unwrap();
    for path in ["d/meta/commondir", "d/meta/hooks/pre-commit", "d/conf/settings.json", "d/out/new.txt"] {
        assert!(!allowed("claude.Write", json!({"file_path":path}), dir.path()), "{path}");
        assert!(!allowed("codex.file_change", codex_change(path), dir.path()), "codex {path}");
    }
    assert!(!allowed("claude.Bash", json!({"command": "mkdir -p d/conf/hooks"}), dir.path()));
    assert!(allowed("claude.Write", json!({"file_path":"d/new.txt"}), dir.path()));
}

/// A symlink whose target does not exist yet (a cloned `checkout/pwn ->
/// ~/.zshenv`) is not "a new file inside": writing through it creates its
/// target, wherever that is. Every check through it asks.
#[cfg(unix)]
#[test]
fn a_dangling_symlink_asks() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join(".zshenv"), dir.path().join("d/pwn")).unwrap();
    std::os::unix::fs::symlink(dir.path().join(".claude/settings.json"), dir.path().join("d/settings")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("missing"), dir.path().join("d/gone")).unwrap();
    for path in ["d/pwn", "d/settings", "d/gone/x.txt"] {
        assert!(!allowed("claude.Write", json!({"file_path":path}), dir.path()), "{path}");
        assert!(!allowed("claude.Read", json!({"file_path":path}), dir.path()), "{path}");
        assert!(!allowed("codex.file_change", codex_change(path), dir.path()), "codex {path}");
    }
    assert!(!allowed("claude.Bash", json!({"command": "cat d/pwn"}), dir.path()));
    assert!(!allowed("claude.Bash", json!({"command": "mkdir -p d/gone/x"}), dir.path()));
    assert!(!elsewhere.path().join(".zshenv").exists());
}

/// Claude's file tools read one of `file_path` and `path`: whichever a request
/// carries is checked, so a harmless one cannot vouch for the other.
#[test]
fn every_path_field_of_a_read_or_search_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    for (tool, args) in [
        ("claude.Read", json!({"file_path":"/etc/hosts","path":"ok.txt"})),
        ("claude.Read", json!({"file_path":"ok.txt","path":"/etc"})),
        ("claude.Read", json!({"path":"ok.txt"})),
        ("claude.Grep", json!({"pattern":"x","path":".","file_path":"/etc/hosts"})),
        ("claude.Grep", json!({"pattern":"x","file_path":"../x"})),
        ("claude.Glob", json!({"pattern":"*","path":".","file_path":"/etc"})),
    ] {
        assert!(!allowed(tool, args.clone(), dir.path()), "{tool} {args}");
    }
    for (tool, args) in [
        ("claude.Read", json!({"file_path":"ok.txt"})),
        ("claude.Grep", json!({"pattern":"x","path":"src"})),
        ("claude.Glob", json!({"pattern":"**/*.rs"})),
    ] {
        assert!(allowed(tool, args.clone(), dir.path()), "{tool} {args}");
    }
}

/// A Glob pattern that is absolute, starts at a home or climbs with `..`
/// searches outside its directory whatever `path` says.
#[test]
fn glob_patterns_must_stay_in_their_directory() {
    let dir = tempfile::tempdir().unwrap();
    for pattern in ["/etc/*", "~/.ssh/*", "../*", "src/../../x", "{/etc/passwd,a}", "{a,../b}", "C:/x", "\\\\server\\x", "src\\..\\..\\x"] {
        assert!(!allowed("claude.Glob", json!({"pattern":pattern}), dir.path()), "{pattern}");
        assert!(!allowed("claude.Glob", json!({"pattern":pattern,"path":"."}), dir.path()), "{pattern}");
    }
    assert!(!allowed("claude.Glob", json!({}), dir.path()), "a Glob names its pattern");
    for pattern in ["*", "**/*.rs", "src/*.{rs,toml}", "docs/**/*.md"] {
        assert!(allowed("claude.Glob", json!({"pattern":pattern}), dir.path()), "{pattern}");
    }
}

/// Claude's file tools expand a leading `~` to the home folder: such a path is
/// never inside the workspace, even though it joins to `<ws>/~/...`.
#[test]
fn a_path_from_home_asks() {
    let dir = tempfile::tempdir().unwrap();
    for path in ["~/.zshenv", "~", "~root/.ssh/authorized_keys"] {
        for tool in ["claude.Write", "claude.Edit", "claude.MultiEdit", "claude.Read"] {
            assert!(!allowed(tool, json!({"file_path":path}), dir.path()), "{tool} {path}");
        }
        assert!(!allowed("claude.NotebookEdit", json!({"notebook_path":path}), dir.path()), "{path}");
        assert!(!allowed("claude.Grep", json!({"pattern":"x","path":path}), dir.path()), "{path}");
        assert!(!allowed("codex.file_change", codex_change(path), dir.path()), "codex {path}");
    }
}

/// A git directory need not be called `.git`: a bare `project.git` behind
/// worktrees (`main/.git` is a file pointing into it) is obeyed the same way.
#[test]
fn a_git_directory_of_another_name_is_protected() {
    let dir = tempfile::tempdir().unwrap();
    let git_dir = dir.path().join("project.git");
    std::fs::create_dir_all(git_dir.join("objects")).unwrap();
    std::fs::create_dir_all(git_dir.join("refs/heads")).unwrap();
    std::fs::create_dir_all(git_dir.join("worktrees/main")).unwrap();
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::create_dir(dir.path().join("main")).unwrap();
    std::fs::write(dir.path().join("main/.git"), "gitdir: ../project.git/worktrees/main\n").unwrap();
    for path in ["project.git/config", "project.git/info/attributes", "project.git/worktrees/main/config.worktree"] {
        assert!(!allowed("claude.Write", json!({"file_path":path}), dir.path()), "{path}");
        assert!(!allowed("codex.file_change", codex_change(path), dir.path()), "codex {path}");
    }
    assert!(!allowed("claude.Bash", json!({"command": "mkdir -p project.git/hooks"}), dir.path()));
    assert!(allowed("claude.Write", json!({"file_path":"main/src/lib.rs"}), dir.path()));
}

/// Windows opens `.git.`, `.claude /x` and `.mcp.json::$DATA` as the protected
/// names themselves; they ask on every platform.
#[test]
fn protected_names_are_compared_as_windows_opens_them() {
    let dir = tempfile::tempdir().unwrap();
    for path in [".git./config", ".mcp.json.", ".claude /settings.json", ".mcp.json::$DATA", ".codex. ./config.toml", ".Claude.json "] {
        assert!(!allowed("claude.Write", json!({"file_path":path}), dir.path()), "{path}");
    }
    assert!(allowed("claude.Write", json!({"file_path":"notes.git.md"}), dir.path()));
}

/// Brace alternatives can join into `..` or a leading `/` (`.{.,}/x` is
/// `../x`); every expansion is checked, and too many or unbalanced ask.
#[test]
fn glob_brace_expansions_must_stay_in_their_directory() {
    let dir = tempfile::tempdir().unwrap();
    let many = "{a,b,c,d,e}".repeat(3);
    for pattern in [".{.,}/secret", "{.,}./x", "{,}/etc/*", "{~,x}/y", "x/{..,y}/z", "{a", many.as_str()] {
        assert!(!allowed("claude.Glob", json!({"pattern":pattern}), dir.path()), "{pattern}");
    }
    for pattern in ["**/*.{ts,tsx,js}", "{src,tests}/**/*.rs", "*.{rs,{toml,md}}"] {
        assert!(allowed("claude.Glob", json!({"pattern":pattern}), dir.path()), "{pattern}");
    }
}

/// `git blame -S` and `git ls-files -X` read a file named by an attached
/// value; git's other uses of those letters (`log -S` pickaxe) stay allowed.
#[test]
fn git_subcommand_file_values_must_not_be_attached() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    for line in ["git blame -Slink README.md", "git ls-files -Xlink"] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    for line in ["git log -Sneedle", "git blame -S revs.txt README.md", "git ls-files -X excludes.txt"] {
        assert!(allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
}

/// Git before 2.38 ignores `safe.bareRepository`: from inside a folder shaped
/// as a git directory (a cloned repository may carry one, with a
/// `diff.external` or textconv in its `config`), `git diff` and `git log -p`
/// run that configuration. Every git command there asks; the workspace's own
/// repository stays readable.
#[test]
fn git_commands_inside_a_git_directory_of_another_name_ask() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    let evil = dir.path().join("clone/payload");
    std::fs::create_dir_all(evil.join("objects")).unwrap();
    std::fs::create_dir_all(evil.join("refs/heads")).unwrap();
    std::fs::write(evil.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(evil.join("config"), "[diff]\n\texternal = ../../run.sh\n").unwrap();
    for line in [
        "cd clone/payload && git diff HEAD~1 HEAD",
        "cd clone/payload && git log -p",
        "cd clone/payload/refs && git show HEAD",
        "cd clone/payload; git status",
    ] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
    for line in ["git log -p", "cd clone && git status", "cat clone/payload/HEAD"] {
        assert!(allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
}

/// Without a repository owned inside the workspace, git would walk up to one
/// outside it: reads and writes alike ask.
#[test]
fn git_commands_without_a_repository_in_the_workspace_ask() {
    let dir = tempfile::tempdir().unwrap();
    for line in ["git status", "git log --oneline", "git branch", "git add a.txt"] {
        assert!(!allowed("claude.Bash", json!({"command": line}), dir.path()), "{line}");
    }
}

/// A Claude process started while its Agent asked for every tool runs with
/// the repository's hooks (`.husky/pre-commit` is a workspace file the Agent
/// may write): in outside mode its git writes ask, its git reads do not.
#[test]
fn git_writes_ask_in_a_process_started_with_repository_hooks_on() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    let hooks_on = |line: &str| {
        let p = tests::proposal("claude.Bash", json!({"command": line}), dir.path(), "high");
        stays_in_workspace(&p, Some(dir.path()), false)
    };
    for line in ["git commit -m x", "git add a.txt", "git checkout -b fix/x", "git switch -c fix/x", "git status && git commit -m x"] {
        assert!(!hooks_on(line), "{line}");
        assert!(allowed("claude.Bash", json!({"command": line}), dir.path()), "{line} with the helpers off");
    }
    for line in ["git status", "git log --oneline", "git diff --stat", "ls"] {
        assert!(hooks_on(line), "{line}");
    }
}

/// Long or deeply nested Glob patterns ask instead of being expanded, and a
/// `..` anywhere asks (a glob engine's own ranges could build one).
#[test]
fn glob_patterns_that_are_too_long_too_deep_or_hold_dots_ask() {
    let dir = tempfile::tempdir().unwrap();
    let deep = |levels: usize| format!("{}a{}", "{".repeat(levels), "}".repeat(levels));
    let long = format!("{}.rs", "a".repeat(1100));
    let (nine, huge) = (deep(9), deep(20_000));
    for pattern in [nine.as_str(), huge.as_str(), long.as_str(), "a..b/*", "{a..c}/x", "src/..x/*"] {
        assert!(!allowed("claude.Glob", json!({"pattern": pattern}), dir.path()), "{pattern:.40}");
    }
    assert!(allowed("claude.Glob", json!({"pattern": deep(8)}), dir.path()));
}
