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
//! directory (never git metadata or an Agent runtime's project settings, see
//! `PROTECTED_NAMES`), and a short list of plain read-only shell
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
///
/// `git_helpers_off` says whether the Claude process of this turn was started
/// with [`git_env::GIT_HELPERS_OFF_ENV`] (it is only for an Agent in outside
/// mode at launch). Without it a git write would run the repository's hooks,
/// which may be workspace files the Agent wrote (`.husky/pre-commit`), so git
/// writes ask.
pub(crate) fn stays_in_workspace(proposal: &ToolProposal, workspace: Option<&Path>, git_helpers_off: bool) -> bool {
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
    // Every path field a request carries is checked, whichever one the tool
    // reads: a `path` inside must not vouch for a `file_path` outside.
    let optional = |key: &str| path_in(args.get(key), root, true);
    match tool {
        "claude.Read" => path_in(args.get("file_path"), root, false) && optional("path"),
        "claude.Glob" => relative_pattern(&args["pattern"]) && optional("path") && optional("file_path"),
        "claude.Grep" => optional("path") && optional("file_path"),
        "claude.Write" | "claude.Edit" | "claude.MultiEdit" => writable_in(args.get("file_path"), root),
        "claude.NotebookEdit" => writable_in(args.get("notebook_path"), root),
        "claude.Bash" => args["command"].as_str().is_some_and(|line| read_only_shell(line, root, git_helpers_off)),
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

/// A `claude.Glob` pattern that cannot leave its search directory: in every
/// `{a,b}` expansion, not absolute (`/x`, `\\x`, `C:x`), not from a home
/// (`~`), and with no `..` anywhere (a glob engine's own range syntax could
/// make one from parts this reader does not expand). A pattern longer than
/// [`GLOB_PATTERN_BYTES`], with unbalanced braces, more than
/// [`GLOB_BRACE_DEPTH`] brace levels or more than [`GLOB_EXPANSIONS`]
/// expansions asks.
fn relative_pattern(value: &Value) -> bool {
    let mut expansions = Vec::new();
    value
        .as_str()
        .is_some_and(|pattern| pattern.len() <= GLOB_PATTERN_BYTES && expand_braces(pattern, &mut expansions, 0))
        && expansions.iter().all(|pattern| {
            !pattern.contains(':') && !pattern.starts_with(['/', '\\', '~']) && !pattern.contains("..")
        })
}

const GLOB_EXPANSIONS: usize = 64;
/// Longest Glob pattern read; the expansion copies it once per level.
const GLOB_PATTERN_BYTES: usize = 1024;
/// Brace groups expanded one inside or after another; each is one recursion.
const GLOB_BRACE_DEPTH: usize = 8;

/// Push every brace expansion of `pattern` (`.{.,}/x` gives `../x` and
/// `./x`) to `out`; false when the braces do not balance, nest or follow one
/// another more than [`GLOB_BRACE_DEPTH`] deep, or there are too many
/// expansions to check.
fn expand_braces(pattern: &str, out: &mut Vec<String>, level: usize) -> bool {
    if out.len() >= GLOB_EXPANSIONS {
        return false;
    }
    let Some(open) = pattern.find('{') else {
        out.push(pattern.to_owned());
        return true;
    };
    if level >= GLOB_BRACE_DEPTH {
        return false;
    }
    let mut depth = 0usize;
    let mut cuts = Vec::new();
    let mut close = None;
    for (at, byte) in pattern.bytes().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b',' if depth == 1 => cuts.push(at),
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else { return false };
    let (head, tail) = (&pattern[..open], &pattern[close + 1..]);
    let mut start = open + 1;
    cuts.into_iter().chain([close]).all(|end| {
        let alternative = &pattern[start..end];
        start = end + 1;
        expand_braces(&format!("{head}{alternative}{tail}"), out, level + 1)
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

/// A write target inside `cwd` that is not protected metadata (see
/// [`PROTECTED_NAMES`]), as written or where its existing ancestors' symlinks
/// lead: such a write would let a later auto-allowed command, or the Agent's
/// next start, run a program the Agent chose, so it asks.
fn writable_in(value: Option<&Value>, cwd: &Path) -> bool {
    let Some(path) = value.and_then(Value::as_str) else { return false };
    resolves_inside(path, cwd) && !names_protected(&shell::lexical_join(cwd, path), cwd)
}

/// Path parts (compared without case) under which a write, a clone or a new
/// directory asks: git metadata (a `.git` directory's config and hooks,
/// `.gitattributes` drivers, `.gitmodules`, a `.gitconfig`), whose settings a
/// later auto-allowed git command obeys; and the project settings the Agent
/// runtimes load at start (Claude's `.claude/` hooks and `env`, `.claude.json`,
/// `.mcp.json` servers, Codex's `.codex/`), which run outside every sandbox.
const PROTECTED_NAMES: [&str; 8] =
    [".git", ".gitattributes", ".gitmodules", ".gitconfig", ".claude", ".claude.json", ".mcp.json", ".codex"];

/// Names are compared as Windows opens them too: without case, trailing dots
/// and spaces (`.git.`), or a `:stream` suffix (`.mcp.json::$DATA`).
fn is_protected(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        let name = name.split(':').next().unwrap_or("").trim_end_matches(['.', ' ']);
        PROTECTED_NAMES.contains(&name)
    })
}

/// A git directory under any name (a bare `project.git` behind worktrees, a
/// `--separate-git-dir`): `.git` files elsewhere may point git at it.
fn looks_like_git_dir(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// Whether `path` (absolute, in `root`) has a protected part below `root`, as
/// written or through the symlinks of its existing ancestors, or lies in a git
/// directory of another name inside `root`. Parts of `root` itself do not
/// count (a project may live under a `.claude` folder); a path whose real
/// location cannot be read counts as protected.
fn names_protected(path: &Path, root: &Path) -> bool {
    let canonical_root = std::fs::canonicalize(root).ok();
    let below = |path: &Path| {
        let rest = path
            .strip_prefix(root)
            .ok()
            .or_else(|| canonical_root.as_deref().and_then(|real| path.strip_prefix(real).ok()))
            .unwrap_or(path);
        is_protected(rest)
    };
    let in_git_dir = |real: &Path| {
        canonical_root.as_deref().is_none_or(|top| {
            real.ancestors().take_while(|dir| dir.starts_with(top)).any(looks_like_git_dir)
        })
    };
    below(path) || real_path(path).is_none_or(|real| below(real.as_path()) || in_git_dir(real.as_path()))
}

/// Resolve `path` from `cwd` and require it to stay in `cwd`.
fn resolves_inside(path: &str, cwd: &Path) -> bool {
    resolves_within(path, cwd, cwd)
}

/// Lexically resolve `path` from `base` (no `..` may leave `root`), then
/// resolve symlinks through the deepest existing ancestor so a link cannot lead
/// out ([`real_path`]; a dangling link fails). A path from a home (`~/x`,
/// which Claude's file tools expand) is never inside.
fn resolves_within(path: &str, base: &Path, root: &Path) -> bool {
    if path.starts_with('~') {
        return false;
    }
    let Ok(root) = std::fs::canonicalize(root) else { return false };
    real_path(&shell::lexical_join(base, path)).is_some_and(|real| real.starts_with(&root))
}

/// Every segment of `line` is a known command whose path words stay in `root`.
/// A `cd` adds a working directory; later paths must stay inside from every
/// directory the line may be in (a failed `cd` leaves the earlier one).
/// Segments that create or rewrite directories/symlinks cannot be followed by
/// path-reading or directory-changing segments in the same line, `gh repo clone`
/// cannot be chained at all, and every git command requires a `.git` owned
/// inside `root` and no git directory of another name around it
/// ([`git_dir_is_own`]). Git writes also need the turn's git helpers off.
fn read_only_shell(line: &str, root: &Path, git_helpers_off: bool) -> bool {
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
                        || rules::paths(&words).all(|w| !names_protected_from(w, &dirs, root)))
                    && (!rules::is_gh_clone(&words) || rules::paths(&words).all(|w| !is_root(w, root)))
                    && (!rules::is_git(&words) || dirs.iter().all(|d| git_dir_is_own(d, root)))
                    && (!rules::is_git_write(&words) || git_helpers_off)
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

/// Where a git command run in `dir` finds the repository the workspace owns:
/// a `.git` in `dir` or an ancestor inside `root` that resolves inside `root`
/// ([`git_repo_within`]), so git never walks up to a repository outside the
/// workspace; and no folder from `dir` up to `root` is a git directory under
/// another name. Git before 2.38 ignores `safe.bareRepository` and would take
/// such a folder (a cloned repository may carry one, with a `diff.external` or
/// textconv in its `config`) as the repository.
fn git_dir_is_own(dir: &Path, root: &Path) -> bool {
    let (Ok(top), Ok(real)) = (std::fs::canonicalize(root), std::fs::canonicalize(dir)) else { return false };
    git_repo_within(dir, root)
        && !real
            .ancestors()
            .take_while(|folder| folder.starts_with(&top))
            .any(|folder| folder.file_name().is_none_or(|name| name != ".git") && looks_like_git_dir(folder))
}

fn inside_all(path: &str, dirs: &[PathBuf], root: &Path) -> bool {
    dirs.iter().all(|dir| resolves_within(path, dir, root))
}

/// Whether `path`, from any of `dirs`, is or lies in protected metadata (see
/// [`names_protected`]): a clone or a new directory there could give later
/// auto-allowed git commands a configuration (`diff.external`, filters), or
/// the Agent's runtime hooks, that the Agent chose.
fn names_protected_from(path: &str, dirs: &[PathBuf], root: &Path) -> bool {
    dirs.iter().any(|dir| names_protected(&shell::lexical_join(dir, path), root))
}

/// Whether `path` is the workspace `root` itself: a clone there would put the
/// cloned repository's `.claude/` and `.mcp.json` where the Agent's own
/// runtime reads its project settings.
fn is_root(path: &str, root: &Path) -> bool {
    let canonical_root = std::fs::canonicalize(root).ok();
    real_path(&shell::lexical_join(root, path)).is_none_or(|real| Some(real) == canonical_root)
}

/// `path` with the symlinks of its deepest existing ancestor resolved, or
/// `None` when that cannot be read. A symlink whose target does not exist
/// (`stat` fails but `lstat` succeeds) is `None` too: writing through it would
/// create its target, wherever that is.
fn real_path(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut tail = PathBuf::new();
    while !existing.exists() {
        if existing.symlink_metadata().is_ok() {
            return None;
        }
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
