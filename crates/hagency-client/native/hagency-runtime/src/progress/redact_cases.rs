//! Adversarial redaction table: every bypass from the Nov 15 ChatGPT reviews
//! (module review and PR #118 review) plus the earlier dotted-token cases.
use super::{redact, REDACTED};

/// (step text, fragments that must not survive)
const LEAKS: &[(&str, &[&str])] = &[
    // Quoted multi-word secrets after a flag or header.
    ("tool --password 'correct horse battery staple'", &["correct", "horse", "staple"]),
    ("tool --password=\"correct horse battery\"", &["correct", "horse"]),
    ("curl -H 'X-Api-Key: first second' https://x/", &["first", "second"]),
    ("tool --password 'never closed hunter2", &["never", "hunter2"]),
    // Compact and spaced headers.
    ("curl -H 'X-Api-Key:hunter2' https://x/", &["hunter2"]),
    ("curl -H 'X-Api-Key:abc123' https://x/", &["abc123"]),
    ("curl -H 'Authorization:Basic dXNlcjpwYXNz' https://x/", &["dXNlcjpwYXNz"]),
    ("curl -H Authorization:Basic dXNlcjpwYXNz https://x/", &["dXNlcjpwYXNz"]),
    ("curl -H 'Authorization: Bearer abc.def' https://x/", &["abc.def"]),
    ("grep Authorization: Bearer hunter2 logs", &["hunter2"]),
    ("curl -H 'Cookie: session=hunter2' https://x/", &["hunter2"]),
    // Wrappers before the program.
    ("sudo mysql -p hunter2", &["hunter2"]),
    ("env X=1 mysql -p hunter2", &["hunter2"]),
    ("sudo curl -u alice:hunter2 https://x/", &["hunter2"]),
    ("sudo -u root mysql -phunter2 db", &["hunter2"]),
    ("nice -n 5 mysql -p hunter2", &["hunter2"]),
    ("time curl -u alice:hunter2 https://x/", &["hunter2"]),
    ("ls | xargs mysql -p hunter2", &["hunter2"]),
    ("command /usr/bin/mysql -p hunter2", &["hunter2"]),
    ("sh -c \"curl -u alice:hunter2 https://x/\"", &["hunter2"]),
    // Attached short options and long user flags.
    ("mysql -phunter2", &["hunter2"]),
    ("curl -ualice:hunter2 https://x/", &["hunter2"]),
    ("curl --user alice:hunter2 https://x/", &["hunter2"]),
    ("curl --user=alice:hunter2 https://x/", &["hunter2"]),
    ("mysql --password=hunter2", &["hunter2"]),
    // Dotted and opaque tokens without a marker.
    ("echo a.b.c.secretvalue", &["secretvalue"]),
    ("echo eyJhbGciOi.eyJzdWIiOi.c2lnbmF0dXJl", &["eyJzdWIiOi"]),
    ("echo abc_def-ghi.jkl0123456789x", &["jkl0123456789x"]),
    // Re-review: attached headers and JSON bodies.
    ("curl -H'Authorization: Bearer hunter2' https://x/", &["hunter2"]),
    ("curl --header='Authorization: Bearer hunter2' https://x/", &["hunter2"]),
    ("curl -HAuthorization:Bearer hunter2 https://x/", &["hunter2"]),
    ("curl --data '{\"password\":\"hunter2\"}' https://x/", &["hunter2"]),
    ("curl -d '{\"api_key\": \"two words\"}' https://x/", &["two", "words"]),
    // Earlier review_cases (dotted bearer tokens inside header values).
    ("curl -H 'Authorization: Bearer sk.secret1234567890abcd' https://api.example/", &["secret1234567890abcd"]),
    ("curl -H \"Authorization: Bearer eyJhbGciOi.eyJzdWIiOi.c2lnbmF0dXJl\" https://x/", &["eyJzdWIiOi"]),
    ("curl -H 'X-Api-Key: a.b.c.secretvalue123' https://x/", &["secretvalue123"]),
    // Short values under names the first list missed (review, 17 Dec).
    ("DB_PASS=hunter2 ./migrate", &["hunter2"]),
    ("tool --pass hunter2", &["hunter2"]),
    ("PRIVATE_KEY=short make deploy", &["short"]),
    ("tool --key k3y run", &["k3y"]),
    ("KEY=k3y ./run", &["k3y"]),
    ("ssh-add --passphrase hunter2", &["hunter2"]),
    ("SESSION_ID=abc123 curl https://x/", &["abc123"]),
    ("tool --private-key=k3y", &["k3y"]),
];

#[test]
fn every_review_bypass_is_hidden() {
    for (text, secrets) in LEAKS {
        let shown = redact(text);
        assert!(shown.contains(REDACTED), "{text:?} -> {shown:?}");
        for secret in *secrets {
            assert!(!shown.contains(secret), "{text:?} leaks {secret:?}: {shown:?}");
        }
    }
}

#[test]
fn common_safe_commands_read_unchanged() {
    for text in ["mkdir -p src/bin", "cargo test -p hagency-progress", "ls -la && echo hello world",
        "npm run build | tee out.log", "sudo apt-get install -y graphviz", "git checkout -b fix/redact",
        "git checkout release-2026-11-15-hotfix", "git push fork integration/demo-2026-11-14",
        "cat crates/hagency-client/native/hagency-progress/src/step.rs",
        "curl https://example.com/users/alice/profile",
        "curl https://example.com/home/bob/index.html"] {
        assert_eq!(redact(text), text);
    }
}

#[test]
fn local_home_directory_prefixes_are_generalized_to_tilde() {
    assert_eq!(redact("cat /Users/alice/Projects/app/src/main.rs"), "cat ~/Projects/app/src/main.rs");
    assert_eq!(redact("python3 /home/bob/work/run.py"), "python3 ~/work/run.py");
    assert_eq!(redact(r"type C:\Users\carol\app\config.toml"), r"type ~/app\config.toml");
    assert_eq!(redact("cat C:/Users/carol/app/config.toml"), "cat ~/app/config.toml");
    assert_eq!(redact("rg foo \"/Users/alice/my dir/file.rs\""), "rg foo \"~/my dir/file.rs\"");
    assert_eq!(redact("env DIR=/home/bob/repo --cwd=/Users/alice"), "env DIR=~/repo --cwd=~");
    assert_eq!(redact("sh -c \"cat /Users/alice/notes.md\""), "sh -c \"cat ~/notes.md\"");
    assert_eq!(redact("open file:///Users/alice/report.html"), "open file://~/report.html");
    assert_eq!(redact("cat /Users/alice/文档/说明.md"), "cat ~/文档/说明.md");
    assert_eq!(redact(r"type C:\中文\文档.txt"), r"type C:\中文\文档.txt");
}

/// Review fix (17 Dec): paths after `@`, `>`, `<`, `|` and glued one-letter
/// options kept the user name, and a quoted Windows name with a space kept
/// its second half.
#[test]
fn home_directories_after_redirects_options_and_in_quoted_names_are_generalized() {
    assert_eq!(redact("cc @/Users/alice/args.txt"), "cc @~/args.txt");
    assert_eq!(redact("echo hi >/home/bob/out.log"), "echo hi >~/out.log");
    assert_eq!(redact("sort </home/bob/in.txt"), "sort <~/in.txt");
    assert_eq!(redact("cc -I/Users/alice/include -L/home/bob/lib x.c"), "cc -I~/include -L~/lib x.c");
    assert_eq!(redact(r#"type "C:\Users\John Smith\app\a.toml""#), r#"type "~/app\a.toml""#);
    assert_eq!(redact(r#"cat "/Users/Ann Lee/notes.md""#), r#"cat "~/notes.md""#);
    for (text, name) in [("cc @/Users/alice/a", "alice"), ("x >/home/bob/y", "bob"), ("y |/home/bob/z", "bob"),
        (r#"type "C:\Users\John Smith\a""#, "Smith"), (r#"cat "/Users/Ann Lee/n""#, "Lee")] {
        assert!(!redact(text).contains(name), "{text:?} leaks {name}: {}", redact(text));
    }
    // Not a path start: a URL path and a word that merely contains a dash.
    assert_eq!(redact("curl https://a-b.io/home/bob/x"), "curl https://a-b.io/home/bob/x");
    assert_eq!(redact("see x-y/home/bob"), "see x-y/home/bob");
}
