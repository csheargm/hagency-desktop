//! Which command shapes outside mode lets run, and which words of them name
//! files (the caller path-checks those).
//!
//! Git: hooks and fsmonitor are switched off in the environment of a Claude
//! process started in outside mode (`git_env::GIT_HELPERS_OFF_ENV`; git writes
//! ask in a process started without it); here every option that runs a helper or
//! points git elsewhere (`-c`/`-C` before the subcommand, `--git-dir`,
//! `--ext-diff`, `--textconv`, `--no-index`, ...) asks, and `git branch` may
//! only list.
//!
//! `gh`: issue/PR reads go to the network with the Agent's own token, for any
//! repository it can read. That is a read of data the Agent may already see,
//! so it stays allowed; but only on github.com (`--hostname`, a
//! `HOST/OWNER/REPO` repository and `gh auth status -h` ask) and never opening
//! a browser (`--web`/`-w`).

const READ_ONLY_PROGRAMS: [&str; 10] = ["ls", "pwd", "cat", "head", "tail", "wc", "grep", "rg", "echo", "date"];
/// Git subcommands that only read local history. `fetch` is deliberately not
/// here: `-u`/`--upload-pack`, URLs, `remote::` helpers, remotes, submodules
/// and refspecs make it a network and code-execution surface (GPT review,
/// Nov 15).
const READ_ONLY_GIT: [&str; 10] =
    ["status", "log", "diff", "show", "rev-parse", "ls-files", "blame", "shortlog", "describe", "merge-base"];
/// `git branch` forms that only list.
const BRANCH_LISTING: [&str; 8] = ["-a", "--all", "-r", "--remotes", "-v", "-vv", "--list", "--show-current"];
/// Git options that run a helper program or move git to another repository or
/// config. Global options (`-c`, `-C`, `--git-dir` before the subcommand) never
/// match a known shape, so they ask too. `--no-index` compares two arbitrary
/// files, wherever git finds (or is led to) a configuration for their diff.
const GIT_DENIED: [&str; 13] = [
    "--ext-diff", "--textconv", "--exec-path", "--git-dir", "--work-tree", "--config-env", "--output", "--upload-pack",
    "--receive-pack", "--open-files-in-pager", "--namespace", "--super-prefix", "--no-index",
];
/// Per program: short option letters and long options that ask. `rg` runs
/// another program on the files it reads (`--pre`, `-z`) or to name the host
/// in hyperlinks (`--hostname-bin`); `rg`, `grep` and
/// `ls` follow symlinks out of the checked paths while walking or listing
/// (`-L`/`--follow`, `-R`/`-S`/`-O`/`--dereference-recursive`, `-L`/`-H`);
/// `wc --files0-from` reads further, unchecked paths from a file. Short
/// letters count inside a cluster (`-iL`), and a long option also by any
/// prefix that GNU tools would expand to it (`--deref`).
const DENIED_OPTIONS: [(&str, &[char], &[&str]); 4] = [
    ("rg", &['L', 'z'], &["--follow", "--search-zip", "--pre", "--pre-glob", "--hostname-bin"]),
    ("grep", &['R', 'S', 'O'], &["--dereference-recursive"]),
    ("ls", &['L', 'H'], &["--dereference", "--dereference-command-line", "--dereference-command-line-symlink-to-dir"]),
    ("wc", &[], &["--files0-from"]),
];
/// Per program: short options whose value is a file the program reads
/// (`rg -f`/`grep -f` patterns, GNU `date -f` dates and `date -r` reference,
/// `git diff -O` order file). A value given as the next word is path-checked
/// like any other path word; one attached in the same word (`-flink`, `-iflink`)
/// is not, so a cluster with such a letter before its last character asks.
/// Git subcommands add their own: `blame -S` revisions, `ls-files -X` excludes.
const FILE_VALUE_LETTERS: [(&str, &[char]); 4] = [("rg", &['f']), ("grep", &['f']), ("date", &['f', 'r']), ("git", &['O'])];
/// `gh` reads: `(area, verb)`. None of these changes anything on GitHub.
/// `gh run` is left out: Actions logs can carry secrets a job printed.
const READ_ONLY_GH: [(&str, &str); 12] = [
    ("issue", "view"), ("issue", "list"), ("issue", "status"),
    ("pr", "view"), ("pr", "list"), ("pr", "diff"), ("pr", "checks"), ("pr", "status"),
    ("repo", "view"), ("release", "list"), ("release", "view"), ("label", "list"),
];

/// A known command shape (path words are checked by the caller).
pub(super) fn segment_allowed(words: &[&str]) -> bool {
    let flags_in = |allowed: &[&str]| words[2..].iter().filter(|w| w.starts_with('-')).all(|w| allowed.contains(w));
    if !flag_words_safe(words) || words.split_first().is_some_and(|(program, args)| attached_file_value(program, args)) {
        return false;
    }
    match words {
        ["git", ..] if !git_options_safe(words) => false,
        ["git", "checkout", "-b", name] | ["git", "switch", "-c", name] => !name.starts_with('-'),
        ["git", "remote"] | ["git", "remote", "-v"] => true,
        ["git", "branch", rest @ ..] => rest.iter().all(|w| BRANCH_LISTING.contains(w)),
        ["git", "add", rest @ ..] => !rest.is_empty() && flags_in(&["-A", "-u", "--all", "-v", "--"]),
        ["git", "commit", ..] => flags_in(&["-", "-q", "--quiet", "-m", "--message", "-F", "--file", "-s", "--signoff", "-a", "--all"]),
        ["git", sub, ..] => READ_ONLY_GIT.contains(sub),
        ["gh", ..] if !gh_options_safe(words) => false,
        ["gh", "repo", "clone", repo, path] => github_repo_name(repo) && !path.starts_with('-'),
        ["gh", "auth", "status", rest @ ..] => rest.is_empty(),
        ["gh", area, verb, rest @ ..] => READ_ONLY_GH.contains(&(*area, *verb)) && gh_targets_safe(rest),
        [program, ..] if denied_option(program, &words[1..]) => false,
        ["mkdir", rest @ ..] => !rest.is_empty() && words[1..].iter().filter(|w| w.starts_with('-')).all(|w| *w == "-p"),
        [program, ..] => READ_ONLY_PROGRAMS.contains(program),
        [] => false,
    }
}

/// Whether `args` of `program` hold an option of [`DENIED_OPTIONS`].
fn denied_option(program: &str, args: &[&str]) -> bool {
    let Some((_, short, long)) = DENIED_OPTIONS.iter().find(|(name, ..)| *name == program) else {
        return false;
    };
    args.iter().any(|w| match w.strip_prefix("--") {
        Some("") => false,
        Some(rest) => {
            let name = rest.split('=').next().unwrap_or(rest);
            long.iter().any(|d| d.strip_prefix("--").is_some_and(|d| d.starts_with(name)))
        }
        None => w.strip_prefix('-').is_some_and(|letters| letters.chars().any(|c| short.contains(&c))),
    })
}

/// Whether a short-option cluster in `args` of `program` carries a file value
/// attached to a letter of [`FILE_VALUE_LETTERS`] (`-fNAME`), which the path
/// check would not see.
fn attached_file_value(program: &str, args: &[&str]) -> bool {
    let letters = FILE_VALUE_LETTERS.iter().find(|(name, _)| *name == program).map_or(&[] as &[char], |(_, letters)| *letters);
    let subcommand = match (program, args.first()) {
        ("git", Some(&"blame")) => Some('S'),
        ("git", Some(&"ls-files")) => Some('X'),
        _ => None,
    };
    args.iter().filter_map(|w| w.strip_prefix('-')).filter(|cluster| !cluster.starts_with('-')).any(|cluster| {
        cluster
            .char_indices()
            .any(|(at, c)| (letters.contains(&c) || subcommand == Some(c)) && at + c.len_utf8() < cluster.len())
    })
}

/// `word` is option `name`, bare or as `name=value`.
fn option_is(word: &str, name: &str) -> bool {
    word == name || word.strip_prefix(name).is_some_and(|rest| rest.starts_with('='))
}

/// A flag word may carry a value only as `--opt=value`, and that value is
/// path-checked by `paths`; a short flag with an attached path (`-f/etc/x`) or
/// a `~` anywhere in a flag asks.
fn flag_words_safe(words: &[&str]) -> bool {
    words.iter().filter(|w| w.starts_with('-')).all(|w| match w.split_once('=') {
        Some((name, value)) => name.starts_with("--") && !value.starts_with('~'),
        None => !w.contains('/') && !w.contains('~'),
    })
}

fn git_options_safe(words: &[&str]) -> bool {
    !words[1..].iter().any(|w| GIT_DENIED.iter().any(|d| option_is(w, d)))
}

fn gh_options_safe(words: &[&str]) -> bool {
    let mut repo_next = false;
    words.iter().all(|w| {
        let repo_value = std::mem::replace(&mut repo_next, matches!(*w, "-R" | "--repo"));
        let repo = if repo_value { Some(*w) } else { w.strip_prefix("--repo=") };
        if repo.is_some_and(|r| !github_repo_name(r)) {
            return false;
        }
        !["--web", "-w", "--hostname", "-h"].iter().any(|d| option_is(w, d))
    }) && !repo_next
}

/// Positional `gh` arguments: a number, a branch/tag-like word, or
/// `OWNER/REPO`; never a `HOST/OWNER/REPO` or a URL, which could pick another
/// configured host. Option values are checked by [`gh_options_safe`].
fn gh_targets_safe(rest: &[&str]) -> bool {
    rest.iter().all(|w| w.starts_with('-') || !(w.contains(':') || w.matches('/').count() > 1 || (w.contains('/') && !github_repo_name(w))))
}

/// `OWNER/REPO` on github.com (no host prefix).
fn github_repo_name(value: &str) -> bool {
    let mut parts = value.split('/');
    let ok = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && p != "..");
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// `gh repo clone` checks out an external repository whose tree (including
/// symlinks) does not exist at pre-check time, so it may never be chained with
/// any other segment in the same command line.
pub(super) fn is_gh_clone(words: &[&str]) -> bool {
    matches!(words, ["gh", "repo", "clone", ..])
}

/// Segments that create or rewrite filesystem entries or symlinks inside the
/// workspace; once one runs in a command line, no later segment that reads or
/// traverses paths may be auto-allowed before disk state can be re-checked.
pub(super) fn mutates_tree(words: &[&str]) -> bool {
    matches!(
        words,
        ["gh", "repo", "clone", ..]
            | ["git", "checkout", ..]
            | ["git", "switch", ..]
            | ["mkdir", ..]
    )
}

/// Any git command: it reads the configuration of the repository it finds.
pub(super) fn is_git(words: &[&str]) -> bool {
    words.first() == Some(&"git")
}

/// Git subcommands that mutate the repository's `.git` state or working tree;
/// the owning `.git` directory must live inside the Agent's workspace.
pub(super) fn is_git_write(words: &[&str]) -> bool {
    matches!(words, ["git", "add" | "commit" | "checkout" | "switch", ..])
}

/// Whether `words` can read, walk or change directory on workspace paths.
pub(super) fn reads_or_walks_paths(words: &[&str]) -> bool {
    !matches!(
        words,
        ["echo", ..]
            | ["pwd"]
            | ["date"]
            | ["git", "remote"]
            | ["git", "remote", "-v"]
            | ["git", "branch", ..]
    )
}

/// The words that may name files: non-flag arguments and `--opt=value`
/// values, minus the repository of `gh repo clone`, a branch name, and a
/// `git commit -m` message.
pub(super) fn paths<'a>(words: &'a [&'a str]) -> impl Iterator<Item = &'a str> + 'a {
    let skip = match words {
        ["gh", "repo", "clone", ..] | ["git", "checkout", "-b", ..] | ["git", "switch", "-c", ..] => 4,
        _ => 1,
    };
    let commit = words.get(1) == Some(&"commit");
    let mut after_message = false;
    words.iter().skip(skip).copied().filter_map(move |w| {
        let message = std::mem::replace(&mut after_message, commit && matches!(w, "-m" | "--message"));
        if message || (commit && w.starts_with("--message=")) {
            return None;
        }
        match w.split_once('=') {
            Some((name, value)) if name.starts_with("--") => Some(value),
            _ => (!w.starts_with('-')).then_some(w),
        }
    })
}
