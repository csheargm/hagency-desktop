//! "Ask only for outside changes": an owner-chosen approval mode (stored per
//! Agent on this device) under which a tool request that cannot change
//! anything outside the Agent's own workspace is allowed without asking.
//!
//! It narrows what an Ask-owner policy asks; it never allows more than the
//! policy layers already permit, never touches Deny, and never applies to a
//! `permission_expansion` request (Codex asking to leave its Room-folder
//! sandbox, reach the network or write elsewhere). The classifier is
//! deliberately small: Codex file changes whose every path stays in the turn's
//! folder, Claude's reads and file edits whose path stays in the working
//! directory (never git metadata), and a short list of plain read-only shell
//! commands (and `gh` issue/PR reads; see `rules` for the git and `gh` limits), plus local-only steps of an issue fix
//! (`cd`/`mkdir -p` inside, `gh repo clone` into it, a new branch, `git add`,
//! `git commit`) chained with `&&`/`;`/`|`. Everything else, including git
//! pushes, `gh` writes and every Codex command, asks.
//!
//! The workspace is the turn's working directory as the runtime started it,
//! passed in by the caller. It is never derived from the request: a request's
//! own directory is the folder of the file it names, wherever that file is.
//!
//! A Codex command asks because Codex's `untrusted` policy may run an approved
//! command again outside its sandbox after the sandbox denied it, and that
//! retry arrives in the same request shape as a sandboxed command.
use crate::ToolProposal;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The stored mode of an Agent that asks for every high-risk tool (the default).
pub const MODE_ASK: &str = "ask";
/// The stored mode that skips the question for changes inside the workspace.
pub const MODE_OUTSIDE: &str = "outside";

/// Create the per-Agent mode table.
pub(crate) fn ensure_schema(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS approval_modes (agent TEXT PRIMARY KEY, mode TEXT NOT NULL CHECK(mode IN ('ask','outside'))) STRICT")
}

/// True when `proposal` can only touch the Agent's own `workspace` (the
/// turn's working directory, canonical). Without a workspace only a Codex file
/// change can qualify: its request carries no directory of its own (the
/// parser refuses one), so its directory is the turn's.
pub(crate) fn stays_in_workspace(proposal: &ToolProposal, workspace: Option<&Path>) -> bool {
    if proposal.risk == "permission_expansion" {
        return false;
    }
    let args = &proposal.arguments;
    let tool = proposal.tool.as_str();
    if tool == "codex.file_change" {
        let root = workspace.unwrap_or(Path::new(&proposal.canonical_directory));
        return codex_changes_in(args, root);
    }
    let Some(root) = workspace else { return false };
    if !tool.starts_with("claude.") || !resolves_inside(&proposal.canonical_directory, root) {
        return false;
    }
    match tool {
        "claude.Read" | "claude.Glob" | "claude.Grep" => path_in(args.get("path").or(args.get("file_path")), root, true),
        "claude.Write" | "claude.Edit" | "claude.MultiEdit" => writable_in(args.get("file_path"), root),
        "claude.NotebookEdit" => writable_in(args.get("notebook_path"), root),
        "claude.Bash" => args["command"].as_str().is_some_and(|line| read_only_shell(line, root)),
        _ => false,
    }
}

/// A Codex file change with a preview whose every path (and move target)
/// stays in `root` and is not git metadata; a session-wide grant asks.
fn codex_changes_in(args: &Value, root: &Path) -> bool {
    if !args["request"]["grantRoot"].is_null() {
        return false;
    }
    let Some(changes) = args["item"]["changes"].as_array().filter(|c| !c.is_empty()) else {
        return false;
    };
    changes.iter().all(|change| {
        let moved = ["move_path", "movePath"]
            .into_iter()
            .flat_map(|key| [&change[key], &change["kind"][key]])
            .filter(|value| !value.is_null());
        change["path"].is_string()
            && std::iter::once(&change["path"]).chain(moved).all(|value| writable_in(Some(value), root))
    })
}

/// A path argument that resolves inside `cwd`; an absent one means `cwd` itself
/// where `absent_ok` (the search tools default to the working directory).
fn path_in(value: Option<&Value>, cwd: &Path, absent_ok: bool) -> bool {
    match value.map(Value::as_str) {
        None => absent_ok,
        Some(Some(path)) => resolves_inside(path, cwd),
        Some(None) => false,
    }
}

/// A write target inside `cwd` that is not git metadata: a `.git` directory
/// (config, hooks) or a `.gitattributes`/`.gitmodules`/`.gitconfig` file can make
/// a later auto-allowed git command run a program, so those writes ask.
fn writable_in(value: Option<&Value>, cwd: &Path) -> bool {
    let Some(path) = value.and_then(Value::as_str) else { return false };
    let joined = shell::lexical_join(cwd, path);
    let real = std::fs::canonicalize(&joined).unwrap_or_else(|_| joined.clone());
    resolves_inside(path, cwd) && !is_git_metadata(&joined) && !is_git_metadata(&real)
}

fn is_git_metadata(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(name.as_str(), ".git" | ".gitattributes" | ".gitmodules" | ".gitconfig")
    })
}

/// Resolve `path` from `cwd` and require it to stay in `cwd`.
fn resolves_inside(path: &str, cwd: &Path) -> bool {
    resolves_within(path, cwd, cwd)
}

/// Lexically resolve `path` from `base` (no `..` may leave `root`), then
/// resolve symlinks through the deepest existing ancestor so a link cannot lead out.
fn resolves_within(path: &str, base: &Path, root: &Path) -> bool {
    let Ok(root) = std::fs::canonicalize(root) else { return false };
    let resolved = shell::lexical_join(base, path);
    let mut existing = resolved.as_path();
    let mut tail = PathBuf::new();
    while !existing.exists() {
        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else { return false };
        tail = Path::new(name).join(&tail);
        existing = parent;
    }
    std::fs::canonicalize(existing).is_ok_and(|real| real.join(tail).starts_with(&root))
}

/// Every segment of `line` is a known command whose path words stay in `root`.
/// A `cd` adds a working directory; later paths must stay inside from every
/// directory the line may be in (a failed `cd` leaves the earlier one).
/// Segments that create or rewrite directories/symlinks cannot be followed by
/// path-reading or directory-changing segments in the same line, `gh repo clone`
/// cannot be chained at all, and git writes require a `.git` owned inside `root`.
fn read_only_shell(line: &str, root: &Path) -> bool {
    let Some(parsed) = shell::parse(line) else { return false };
    let mut dirs = vec![root.to_path_buf()];
    let mut mutated_tree = false;
    let segment_count = parsed.segments.len();
    parsed.segments.iter().enumerate().all(|(index, words)| {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        if parsed.heredoc_at == Some(index) && !is_commit_from_stdin(&words) {
            return false;
        }
        if rules::is_gh_clone(&words) && segment_count > 1 {
            return false;
        }
        if mutated_tree && rules::reads_or_walks_paths(&words) {
            return false;
        }
        let ok = match words.as_slice() {
            ["cd", target] => {
                if target.starts_with('-') || !inside_all(target, &dirs, root) { return false; }
                let next: Vec<PathBuf> = dirs.iter().map(|dir| shell::lexical_join(dir, target)).collect();
                dirs.extend(next);
                true
            }
            _ => {
                rules::segment_allowed(&words)
                    && rules::paths(&words).all(|w| inside_all(w, &dirs, root))
                    && (!rules::mutates_tree(&words)
                        || rules::paths(&words).all(|w| !names_git_metadata(w, &dirs)))
                    && (!rules::is_git_write(&words)
                        || dirs.iter().all(|d| git_repo_within(d, root)))
            }
        };
        if ok && rules::mutates_tree(&words) {
            mutated_tree = true;
        }
        ok
    })
}

/// True when `dir` (or an ancestor inside `root`) owns a `.git` directory or
/// `.git` worktree pointer whose target resolves inside `root`. Prevents
/// auto-allowed git writes (`add`, `commit`, `checkout`, `switch`) from
/// mutating a parent git repository outside the workspace.
fn git_repo_within(dir: &Path, root: &Path) -> bool {
    let Ok(canonical_root) = std::fs::canonicalize(root) else { return false };
    let Ok(canonical_dir) = std::fs::canonicalize(dir) else { return false };
    if !canonical_dir.starts_with(&canonical_root) {
        return false;
    }
    let mut current = canonical_dir.as_path();
    loop {
        let dot_git = current.join(".git");
        if dot_git.is_dir() {
            return std::fs::canonicalize(&dot_git)
                .is_ok_and(|real| real.starts_with(&canonical_root));
        }
        if dot_git.is_file() {
            let Ok(text) = std::fs::read_to_string(&dot_git) else { return false };
            let Some(target) = text
                .lines()
                .next()
                .and_then(|line| line.trim().strip_prefix("gitdir:"))
                .map(str::trim)
                .filter(|t| !t.is_empty())
            else {
                return false;
            };
            let target_path = if Path::new(target).is_absolute() {
                PathBuf::from(target)
            } else {
                current.join(target)
            };
            return std::fs::canonicalize(&target_path)
                .is_ok_and(|real| real.starts_with(&canonical_root));
        }
        if current == canonical_root {
            return false;
        }
        let Some(parent) = current.parent() else { return false };
        current = parent;
    }
}

fn inside_all(path: &str, dirs: &[PathBuf], root: &Path) -> bool {
    dirs.iter().all(|dir| resolves_within(path, dir, root))
}

/// Whether `path`, from any of `dirs`, is or lies in git metadata, read
/// as written or through the symlinks of its existing ancestors: a clone or a
/// new directory there could give later auto-allowed git commands a
/// configuration (`diff.external`, filters) the Agent chose.
fn names_git_metadata(path: &str, dirs: &[PathBuf]) -> bool {
    dirs.iter().any(|dir| {
        let joined = shell::lexical_join(dir, path);
        is_git_metadata(&joined) || real_path(&joined).is_none_or(|real| is_git_metadata(&real))
    })
}

/// `path` with the symlinks of its deepest existing ancestor resolved.
fn real_path(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut tail = PathBuf::new();
    while !existing.exists() {
        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else { return None };
        tail = Path::new(name).join(&tail);
        existing = parent;
    }
    std::fs::canonicalize(existing).ok().map(|real| real.join(tail))
}

/// `git commit ... -F -` (the heredoc is its message).
fn is_commit_from_stdin(words: &[&str]) -> bool {
    words.starts_with(&["git", "commit"]) && words.windows(2).any(|pair| matches!(pair, ["-F" | "--file", "-"]))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod bypass_tests;
mod rules;
pub mod git_env;
mod shell;
