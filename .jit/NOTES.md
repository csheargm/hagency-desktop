# Hagency Desktop on the makepad JIT line: port notes

Development and test policy: use JIT. Native compilation is reserved for
explicitly requested release work. Reuse existing matching runner and native
helper binaries; do not run Cargo builds to prepare a development test. Cargo
commands and timings below document release/CI behavior and earlier runs,
and do not override this policy. If a test driver cannot run under the JIT,
report the limitation or reuse an existing driver while the actual product
UI and daemon run under JIT.

The desktop app (package `rinx`) builds against the makepad JIT line: upstream makepad `work`
(the HAL rewrite with the relax JIT) plus the fixes on OctoSense-org/makepad branch `main`.
That branch was named `hagency-jit` until 13 Nov 2026; the fork's earlier line is now
`legacy-main`. It runs two ways from the same sources:

- under the JIT runner, `makepad run`, where an edit is patched into the running app in about
  0.1 s instead of a 10–37 s cargo rebuild and restart;
- as a plain `cargo build`, which is what CI and release packaging use.

STATUS 13 Nov 2026: the window, the unit tests and the owner daemon run under the JIT (see
"Owner daemon under the JIT"); signed-in windows and a daemon serving real Agents were run that
way on an Apple silicon Mac. A packaged release is still a cargo release build.

STATUS 11 Nov 2026: runs signed in, `html_preview` included. Since the pin of makepad#142 the
JIT run lists the same rooms as the cargo build; before it, an account with many rooms got an
empty room list under the JIT (a JIT compiler fault). The JIT run is checked on an Apple
silicon Mac, where its log lists one body it cannot compile (in typewit, never reached), and it
starts on Linux x86_64; the cargo build has also been run on Linux x86_64 and arm64, Intel macOS
and Windows (see "Platforms the build was run on").

## Setup

    .jit/sources.sh            # fetches the pinned makepad checkout into .sources/ (git-ignored)

`.jit/sources.lock` pins one checkout, `.sources/makepad` (OctoSense-org/makepad `main`),
and `Cargo.toml` reaches it by path; every URL the dependency graph names makepad by resolves
to it. `compat/` there keeps the fork's `makepad-markdown` and `makepad-markdown-widgets` crate
names. The Octoscript-Makepad kits are an ordinary git dependency, pinned on that repository's
`jit` branch. The CI workflows run the same script after checking out this repository.

A checkout that already exists is left alone, so `.sources/makepad` may be a symlink to a working
tree of your own; `.jit/sources.sh --check` says whether it is at the pin. Without the checkout
no cargo command works here, because the manifest names it.

**For `makepad run` the checkout must lie outside this repository's folder**, with
`.sources/makepad` a symlink to it:

    .jit/sources.sh --outside  # checkouts go to ../<this folder's name>-sources (or $HAGENCY_SOURCES_DIR)

The JIT takes every path crate whose real path is inside the launched app's folder for app code
and gives its structs a hidden slot for live edits. With the makepad checkout as a real directory
under `.sources/`, makepad's own structs get that slot: the run prints notes like "provided type
... rustc lays it out in N bytes, makepad run in N+8 ... opaque" and stops at "compile error in
makepad_script::traits::register_type_inner ... a field of `ScriptTypeObject` (`type_id`) is
reached from JIT-compiled code". A cargo build is not affected, which is why CI uses the plain
script. A copy of the whole app folder (for a second window on another profile) keeps the
symlink and works.

The standalone workspaces that are built and tested on their own use the same checkout through
`../../.sources/makepad`: `crates/article-makepad`, `crates/owner-dashboard` and
`tools/hagency-script-review` (so mini-app scripts are reviewed on the script VM the app runs).
`tools/windows-render-probe` still pins the fork makepad; it is a Windows release tool and was
not ported.

The runner is built from that same makepad tree. It builds makepad's own proc macros into
itself and refuses a program whose makepad tree differs, so rebuild it whenever the pin moves:

    cd .sources/makepad
    cargo build --release -p makepad-run -p relax-runner     # target/release/makepad and relax

## Run

    export MAKEPAD_RUN_ALLOW_C=1 MAKEPAD_RUN_TRUST_PROC_MACROS=1
    .sources/makepad/target/release/makepad run --allow-c rinx

- `MAKEPAD_RUN_ALLOW_C=1` / `--allow-c`: dependencies with C or Swift build steps link natively.
- `MAKEPAD_RUN_TRUST_PROC_MACROS=1`: third-party proc macros run unsandboxed, as cargo runs them.
- A development run should not share state with an installed Hagency Desktop. Give it its own
  `HAGENCY_DESKTOP_DATA_DIR` and `HAGENCY_OWNER_DAEMON_HOME`, and do not use hosting Setup from
  it: Setup replaces the owner-daemon LaunchAgent, which on a machine with the installed app is
  that app's service.
- Signed-in test profiles: a locally built or JIT-run app is a new program to the macOS Keychain
  on every build, so each saved sign-in asks for the login password again, item by item. For a
  developer's own test profiles, run with `--features development-credential-files` (after the
  package name, like any cargo flag) and `HAGENCY_NATIVE_CREDENTIAL_IO=development-files`: saved
  sign-ins are then kept in private files under the profile's data folder. Distributed builds
  are made without that feature and ignore the variable.
- One run per app folder: the runs share `target/makepad-run`. For a second window (another
  profile) copy the app folder and run from the copy.
- A saved edit is patched into the running app in a fraction of a second. Two traps when a
  window is open for someone else to use: an edit to a file that holds `script_mod!` while a
  mini-app panel is open panics the window (a `GenVec ... used in heap` assertion in
  `MiniAppsPanel::script_apply`, a path only a live-edit design reload takes), and an edit to
  the makepad checkout is best made with the windows closed.
- `RINX_OCTOS_BIN` must name an octos binary for `packaged_kernel()` in a development run.
- The first run compiles everything (about 1.5 min on an M-series MacBook); later runs start
  from the cache in `target/makepad-run`. That cache grows to tens of GB; `makepad clean`
  reclaims it.

Headless: add `MAKEPAD_HIDE_WINDOWS=1 MAKEPAD_NO_FOCUS=1`, read the pid from the
`makepad-remote: pid <n>` line the runner prints, then drive the app with
`makepad inspect <pid> ui`, `ui act node=<id> press`, `ui type node=<id> t=<text>`,
`ui wait q=<text>`, `grab out=<file.png>` and `quit`.

## Tests

    makepad=.sources/makepad/target/release/makepad
    $makepad test --allow-c rinx --lib -- <filter>             # one shot; several filters may follow
    $makepad test --live --allow-c rinx --lib -- <filter>      # warm session: reruns on each edit

Each run ends with a `testverdict group=N ran= passed= failed=` line, and a failing test's
message is in a `report: {json}` line. A warm session applies an edit in about 2 s and reruns
only the affected tests, where cargo rebuilt the test program for 45 to 120 s per edit
(measured 12 Nov 2026). In `crates/hagency-client` the `hagency-runtime` integration tests run
the same way (`$makepad test --allow-c hagency-runtime --test transport --test session --test
claude_session`, about 30 s). Two crates there still need cargo for their tests: `hagency`
(the runner reports E0283 "cannot satisfy `?N: Sized`" on a `#[tokio::test]` and on an
`include!`; cargo builds both) and `hagency-agent-local` (its tests start a helper binary
through `CARGO_BIN_EXE_...`).

The whole suite, and the checks that compile every function:

    relax=.sources/makepad/target/release/relax
    $relax check --allow-c rinx                                # type and borrow check
    $relax selftest rinx --allow-c                             # compiles every reachable fn
    $relax test rinx --lib --allow-c -- --test-threads=1       # the app's unit tests under the JIT

Results on 10 Nov 2026 (Apple silicon Mac):

- JIT: selftest 26 crates, 1,233,542 fns, 0 failed builds, 0 errors, no unresolved imports;
  app suite 800 passed, 0 failed, 2 ignored; with `--features agent_chat,octosense-module`
  802 passed, 0 failed, 2 ignored.
- cargo: `cargo test --locked --features agent_chat,octosense-module --lib` 802 passed,
  0 failed, 2 ignored; `cargo build --locked --features agent_chat` links, and that binary
  runs signed in like the JIT run.
- `python3 tools/check-hagency-regressions.py` (the release gate): 117 checks passed, exit 0.
- With `-D warnings` off, the five desktop CI builds (Ubuntu x86_64 and arm64, macOS arm64 and
  x86_64, Windows) compile and link this line.
- `cargo check --locked --no-default-features --features agent_chat` fails here exactly as it
  does on the fork line (`OwnerGrant*` imports); it is not a port problem.
- With `html_preview`: `cargo test --locked --features agent_chat,octosense-module,html_preview
  --lib` 808 passed, 0 failed, 2 ignored; `$relax test rinx --lib --allow-c --features
  agent_chat,html_preview -- --test-threads=4` 806 passed, 0 failed, 2 ignored (peak resident
  memory of the JIT run: about 20 GB).

With the pin of OctoSense-org/makepad#140 (the compiler and std fixes listed under "Fixed in
makepad after the port") on `main` at c0242243 (11 Nov 2026), Apple silicon Mac, `html_preview`
on:

- `$relax test rinx --lib --allow-c --features agent_chat,html_preview -- --test-threads=1`:
  859 passed, 0 failed, 2 ignored.
- `makepad run` with a hidden window: the sign-in screen. The log lists no compile error with
  an error code (371 lines on 10 Nov before makepad#138) and one line without a code, for
  typewit (see "Gaps against the fork build").
- `$relax selftest rinx --allow-c --features html_preview`: 26 crates, 1,347,688 fns, 0 failed
  builds, 0 errors (peak resident memory about 20 GB).

With the pin of OctoSense-org/makepad#142 (makepad#141 plus a JIT compiler fix) on `main` at
fa58b7f8 plus the idle and font changes (11 Nov 2026), Apple silicon Mac, `html_preview` on:

- `cargo test --locked --features agent_chat,octosense-module,html_preview --lib`: 872 passed,
  0 failed, 2 ignored. Run on the pin of makepad#141; #142 changes only the JIT compiler, which
  a cargo build does not compile.
- `$relax test rinx --lib --allow-c --features agent_chat,html_preview -- --test-threads=1`:
  870 passed, 0 failed, 2 ignored (cold cache, peak resident memory 24 GB).
- `$relax selftest rinx --allow-c --features html_preview`: 26 crates, 1,348,283 fns, 0 failed
  builds, 0 errors.
- `python3 tools/check-hagency-regressions.py --output <dir>`: 130 checks passed, exit 0.
- `makepad run` with a hidden window on a stored signed-in session, three runs. In all three:
  no compile error with an error code, and the room list fills with the same 34 joined rooms
  the cargo build lists from that session. In the two scripted runs the 1,000-message room
  opens and scrolls, and switching rooms and typing in the composer answer; the one with a warm
  cache ends 2.4 s after a quit through the remote. In the third the window goes idle
  (`makepad-remote app <pid> settled` answers true), and its log has the compile-thread panic
  listed under "Gaps against the fork build".

Memory of the test run. A dozen tests (in `matrix_links`, `matrix_context`,
`verification_modal`, `settings::crypto_settings` and `profile::user_verification_cache`)
run themselves again in a child process through `current_exe()`. Under the JIT the child is a
whole JIT process: about 5 GB with a warm cache, more while it compiles. The peak of the suite
therefore follows `--test-threads`:

| `--test-threads` | cold cache | warm cache |
|---|---|---|
| 1 | 20 to 24 GB (Mac) | 9 GB (Mac), 11 GB (Linux) |
| 4 | 42 to 47 GB (Linux) | 24 to 26 GB (Linux) |

On Linux the results are the same either way. The cache is cold again whenever the makepad pin or the JIT's
std changes. A cold run also takes three `article_app::preview` tests past their 10 s limit
(one times out, two then find its lock poisoned); they pass on the next run.

A JIT compiler fault can take tens of GB before it stops: a single-file test with
`#[derive(Debug)]` on a 300-variant enum reached 69 GB before makepad#138 fixed that one (it now
takes 0.2 s). On a shared machine run `relax` and `makepad run` experiments under a memory limit.

## Owner daemon under the JIT

The owner daemon (`rinx daemon run`: it holds the owner database and runs the Agents) runs
under the runner like the window does:

    cargo build --bin hagency          # once: a native binary for the helper processes
    export MAKEPAD_RUN_ALLOW_C=1 MAKEPAD_RUN_TRUST_PROC_MACROS=1 RUST_MIN_STACK=16777216
    export HAGENCY_NATIVE_HELPER=$PWD/target/debug/hagency MAKEPAD_RUN_INSPECT=0
    ulimit -n 10240
    run=".sources/makepad/target/release/makepad run --no-live --allow-c rinx
         --features development-native-helper --"
    $run daemon run --home <daemon home>
    $run daemon status --home <daemon home>      # the daemon's own commands, same runner

- The helper is native. The daemon starts a `guardian` copy of its own executable for every
  provider process, with a cleared environment and a 15 s limit. Under the JIT the executable
  is the runner, and a guardian started through it is a whole JIT instance: it took 39 s and
  the Agent run failed to start. A build with the `development-native-helper` feature takes
  the helper from `HAGENCY_NATIVE_HELPER` instead, an absolute path to a native build of this
  program (a cargo build of this folder, or an installed app of the same line). Without the
  feature the variable is never read; distributed builds are made without it.
- `MAKEPAD_RUN_INSPECT=0` switches the runner's debug socket off. That socket accepts changes
  to running code (`eval`, a probe with `mutate=1`), and the sandbox of a shared run does not
  keep a process from local sockets. A daemon that serves other people's runs must not have it.
- `--no-live` switches hot reload off. For a daemon that serves real Agents, run it from a
  source folder nobody edits (a git worktree of its own, at the commit to run): the runner
  reads the sources after start too. A fix is then a new commit there and a restart. On a
  test installation live reload of the daemon works for plain functions (the first edit of a
  file with a derive takes about 3 s, later ones 45 to 110 ms); an edit to an `async fn` still
  needs a restart.
- `ulimit -n 10240` is what the macOS service sets. With the shell's default of 256 a busy
  daemon runs out of file handles and reports `source_root_changed` on every step.
- It is not a service. The JIT daemon is an ordinary process, so after a logout or a restart
  the installed app's LaunchAgent is what comes back. To hand the daemon home over, stop
  hosting, stop the LaunchAgent (`launchctl bootout`; its plist stays), start the JIT daemon
  and resume hosting; the way back is the same with `launchctl bootstrap`. One daemon per
  home at a time.
- It needs the pin of 13 Nov 2026 or later (OctoSense-org/makepad#148): before it, a signal
  to the process (SIGTERM for a stop, SIGCHLD when a provider process ends) could abort the
  run with "We shall be set up already".

Measured on 13 Nov 2026, Apple silicon Mac, on an owner's own daemon home against an HTTPS
Hagency server, with the installed app's service stopped: from start to hosting online 27 to
52 s on a warm cache, resident memory 8 to 11 GB. Local Claude Code and Codex Agents answered,
and pooled Agents of both kinds ran for another account: start, an instruction added to a
running turn, Stop, a question card, and the owner's `/clear` to a local Claude Agent. The
windows that talked to it were JIT runs too.

## Signed-in session test

The app signs in only to Hagency servers through browser OAuth. For a headless run:

- build with `--features palpo-instrument` and set `HAGENCY_INSTRUMENT_LOGIN_URL=<file>`: the
  app writes the authorization URL to that file instead of opening a browser;
- the test server is a local Matrix homeserver behind a small loopback front that serves the
  Hagency discovery document and grants the OAuth authorization to one test account. A script
  fetches the URL from the file to complete the redirect.

Checked this way, cold cache and warm: sign-in through the UI, the room list, a timeline with
state events, plain and HTML messages, a mermaid diagram and a link with its preview card, a
markdown message sent from the composer, quit, and session restore on the next start.

## Idle CPU and memory against the build before the port

Measured on 10 Nov 2026 on an Apple silicon Mac: release cargo builds, hidden window, the same
stored signed-in session (34 rooms, one of them with 1,000 messages) on a local homeserver, the
same scripted steps. "Before the port" is commit 0d8a5923 on the fork makepad (two runs);
"`main`" is the content of ecc10898 (one run); the last column is that plus the changes below
(two runs).

| | before the port | `main` | with the changes |
|---|---|---|---|
| CPU while idle with a room open, of one core | 4.9 to 5.0% | 17.4% | 4.5 to 4.9% |
| Resident memory, idle | 618 to 625 MB | 1,462 MB | 534 to 535 MB |
| Resident memory after the script | 706 MB | 1,553 MB | 625 to 633 MB |
| CPU time, 20 room switches | 5.3 s | 8.5 s | 6.4 to 6.6 s |
| CPU time, 60 scroll steps | 1.4 to 1.5 s | 2.7 s | 2.2 s |
| CPU time, the whole script | 20.8 to 21.2 s | 35.0 s | 22.4 s |
| Launch to room list | 0.66 s | 0.95 s | 0.58 to 0.65 s |

The same script on the commit that pins makepad#141 (`main` at fa58b7f8 plus the changes), on
11 Nov on a busier machine, where the build without the changes read 21.9% idle and 47.7 s for
the whole script: 5.3 to 5.4% idle, 536 to 542 MB, 31 to 34 s for the whole script, and
`settled` true with either test room open and with the composer focused.

Wall-clock times of single steps are not comparable between the two lines: the fork's remote
answers over HTTP in about 3 ms and `makepad-remote` takes about 20 ms per call, and a hidden
window renders at 2x on the fork and at 1x on the JIT line.

**A redraw asked for while drawing.** On the fork, `Cx::redraw_list` returned at once during a
draw event, so a widget that asked for a redraw from `draw_walk` got none. On the JIT line that
request is carried to the next frame (`redraw_while_drawing` and `carry_in_draw_redraws` in
makepad's `platform/src/cx_api.rs`). Code that puts a widget into the state it already has on
every draw, and redraws it, therefore keeps the window drawing at the display rate, and the
app never goes idle. Four places did that with a room open; each now acts only on a change:

- `RoomScreen::layout_desktop_chat_info` patched the room information toggle's icon;
- `RobrixHtmlLink::set_text` and the plain link beside it (`src/shared/html_or_plaintext.rs`)
  redrew for the label Html hands every custom widget on each draw;
- `LinkPreviewRef::clear` (`src/home/link_preview.rs`), called for every article and mini-app
  message, rebuilt an already empty preview;
- makepad's `TextInput::set_empty_text`, `set_is_password`, `set_is_read_only` and
  `set_is_numeric_only` (OctoSense-org/makepad#141), which the app calls from draw.

To find the next one:

    makepad-remote app <pid> settled                      # {"settled":true,"reasons":[]} once idle
    makepad-remote app <pid> trace topics=frame_sources   # the app's log then names who asked for each frame

and, on a debug cargo build under lldb, a breakpoint on the widget's redraw
(`breakpoint set -r "icon::Icon as .*WidgetNode>::redraw"`), `continue`, `bt`.

After the changes `settled` is true with either test room open and on the tabs that were
visited. Other screens were not traced.

**Font copies.** The JIT line's text stack keeps its own copy of the bytes of every font it
opens, in several places (the font pool, the glyph clients, the command buffers). The app
handed it each PingFang weight as the whole 78 MB collection with the first directory entry
repointed, and fifteen copies of that were live: 1.1 GB of the 1.46 GB. `face_at_index_zero`
(`crates/article-makepad/src/apple_fonts.rs`) now hands over the one face as a font of its
own, 13 MB per weight, with table data and table checksums unchanged.

Under `makepad run` the same sources go idle as well. Resident memory there is mostly the
JIT's own: 3.5 to 4.5 GB once settled, 8 to 14 GB at the peak of a cold start.

## HTML/CSS preview (`html_preview`)

The feature is on again. `makepad-html-renderer` is OctoSense-org/makepad-html at branch
`hagency-jit`: that repository's main plus one manifest line (makepad-widgets without the
`serde` feature, which this line's makepad-widgets does not have). The renderer's code is what
the app pinned before the port. As before the port it is not a default feature:

    cargo build --features html_preview
    .sources/makepad/target/release/makepad run --allow-c rinx --features html_preview

It is the Article editor's "HTML/CSS preview (experimental)" page, and it opens only for an
article whose source is HTML (one imported from an `.html` file). From a room: composer plus
menu, Article editor, the article, Full preview, then the preview button. A published one is
under Published, Publication record, read full article.

Checked on 10 Nov 2026 with the cargo build and with the JIT run, both headless: the page
reports "HTML/CSS preview ready", and the two builds draw the same bitmap for the same article
(headings, bold text, a list, a bordered table, a link; 268,400 pixels compared, none differ).
The app's sanitizer removes `<style>` blocks before the renderer sees the document.

## Platforms the build was run on

10 Nov 2026, the cargo build, driven headless through the makepad remote instrument:

- macOS arm64: everything in this file.
- Linux x86_64 (Ubuntu, headless Wayland): the signed-in session test above, end to end. A
  bare Ubuntu host needs `libfontconfig1-dev` to build.
- Linux arm64, macOS x86_64 and Windows x86_64 (GitHub runners): the app starts, draws the
  sign-in screen, takes text input and a button press, reaches the single sign-on screen through
  HTTP discovery against a loopback stub, and quits with exit code 0. It was not signed in there.
- Windows needed a makepad fix, which the pin has: on a machine whose only Direct3D adapter is
  the software one (a VM, a CI runner) the device was refused and the app exited at startup.
  `release-verify.yml` smoke-tests the Windows installer on such a runner.

The JIT runner (`makepad run`) is checked on macOS arm64. On Linux x86_64 (Ubuntu, headless
Wayland) it now works as far as it was tried: `relax check --allow-c rinx --features
agent_chat,html_preview` reports no error, the app's unit tests under the JIT are 856 passed,
1 failed, 2 ignored (`main` at c0242243), and the app starts and draws the sign-in screen. The
test that fails,
`shared::web_browser::session_tests::browser_failure_is_scoped_to_its_tab_and_a_new_navigation_clears_it`,
expects the status text the app shows on other systems (a `cfg` in `src/shared/web_browser.rs`);
`cargo test` was not run on Linux to compare. The app was not signed in there, the preview was
not opened, and x86 SIMD is incomplete (see "Gaps against the fork build"). The JIT runner was
not tried on Windows.

## Fixed in makepad after the port

In the pin since 13 Nov 2026 (branch `hagency-desktop-main-20261113`: the fork's `main`, then
still named `hagency-jit`, which holds #146, #147 and #148, plus OctoSense-org/makepad#143,
not merged there yet). All from #148:

- JIT runner: a program's signal handler runs in the domain that set it. A signal comes to
  whatever thread takes it, and one that reached a thread outside the program (the main
  thread in the event loop) ran the handler on statics nothing had set up: "We shall be set
  up already" from signal-hook, and the process aborted. A window that started a child
  process (adding a local Agent) and a daemon that got SIGTERM both ended that way.
- JIT runner, live reload: the first live edit of a file with a derive rebuilds the macro
  world while the program runs. That rebuild hung ("patching" for good), and once it went
  through, its statics were written over the program's own, so a tokio program lost its
  runtime context ("there is no reactor running", bus errors). Both are fixed; a static is
  copied into its own unit's blocks only.
- Widgets: `PortalList` has `keep_invisible_rows: N`, which keeps the rows within N of the
  ones on screen alive. The chat timeline sets 30: a message row with its cards costs tens of
  milliseconds to build, and reading back and forth built each one again (frames of 40 to
  90 ms while scrolling, against 10 ms for rows redrawn in place).
- Widgets: a modal that its own content closes lets go of the wheel. Before, the modal's
  scroll block stayed and every scroll in the window was refused from then on.
- Widgets: a render builds an anonymous child anew where another declaration stood. Before,
  a row that moved into the place a divider had kept the divider's margin.

In the pin since 0.5.0-rc.6 (branch `hagency-desktop-0.5.0-rc.6`: the fork's `hagency-jit` of
that day plus OctoSense-org/makepad#143, #146 and #147, which were not merged there yet):

- A word committed by a composing input method (pinyin) was passed to the text field as a
  preview: it stayed underlined and the next word typed overwrote it (#146).
- The retained heap cap refused a native string up front and poisoned a mini app's heap (#143).
- The two JIT runner fixes for a signed-in run (#147, see "Not verified").

In the pin since OctoSense-org/makepad#137:

- RoomScreen is a view that also names a widget (`#[deref]` plus `#[find]`), and the widget
  derive listed only the named widget's children for such a type. About twenty lookups from
  `self` came back empty in the cargo build and in the JIT run alike; the composer's plus menu
  never opened. No app change was needed.
- The Direct3D device on a software adapter (above).
- What `html_preview` needed from the JIT compiler: a derive declared through a dependency's
  macro (stylo's `MallocSizeOf`), `smallvec::smallvec!` by path, enums with hundreds of variants
  (stylo's property enums), and 41 NEON intrinsics for the renderer's SIMD layer.
- On Linux a bundled static library (sqlite) is linked from the build script that made it, not
  from a system copy of the same name.

In the pin since OctoSense-org/makepad#138, #139 and #140, all in the JIT compiler and its std
(a cargo build does not use them):

- Every compile error with an error code that the runner's log listed on macOS arm64 is gone
  (371 lines, then none).
  They were bodies in dependencies that the JIT could not compile and would have trapped in if
  the app reached them: missing std items (formatting and `Debug` impls, `Wrapping`,
  `NonZero`, `Cursor`, `Pin`, `ControlFlow`, `OsString` and `Cow` collection impls, integer
  shifts by reference, 22 more NEON intrinsics for moxcms, ...) and ten compiler faults (a
  false `#[cfg]` on a macro's expression fragment, as in ruma's `required_client_scopes`; a
  nested `match` whose arms differ only by a deref coercion, as in stylo; operators on 128-bit
  integers through references; range bounds and tuple indexes; a `switch` with more than 255
  targets, which is what made the 300-variant enum test take 69 GB).
- `stringify!` of a macro's expression fragment no longer prints parentheses around it inside
  a fn the macro made (`"(1 + 2)"` for `1 + 2`): a run-time difference from the cargo build.
- Method lookup follows rustc more closely: a method of a trait that is not in scope no longer
  resolves through a bound on an associated or `impl Trait` type. Code that compiled under the
  JIT only because of that now gets E0599 from `relax check`, as from cargo, until it adds the
  `use`.
- Linux x86_64: the runner no longer stops in makepad's own crates. jetscii's SSE4.2 string
  compares exist now, and the other three faults no longer appear.
- #140, needed since `main` moved to matrix-rust-sdk 61905c3: a `cfg_select!` arm written
  without braces (`pred => expr,`) is parsed as one expression in any position. Before, the
  SDK's `send_queue/progress.rs` stopped the load ("expected `;` or `}` after expression"), so
  the app did not start under the JIT at all. And `Result::flatten`, which the SDK's SQLite
  crypto store calls, exists in the JIT's std (with `Result::unwrap_err_unchecked` and
  `map_or_default`).

In the pin since OctoSense-org/makepad#141, in the widgets (the cargo build and the JIT run
both use them):

- `TextInput::set_empty_text`, `set_is_password`, `set_is_read_only` and `set_is_numeric_only`
  ask for a redraw only when the value changes (see "Idle CPU and memory against the build
  before the port").

In the pin since OctoSense-org/makepad#142, in the JIT compiler (a cargo build does not use it):

- In an `async` body, a call result that a later call borrows stays alive until its statement
  ends, or until the scope of the local that holds it ends, as in rustc. Before, a result
  without a destructor was not kept across an `.await` its borrower lived through
  (`f(&make()).await`, `let t = make(); f(&t).await`, `for x in make().iter() { g().await }`),
  and the borrower read freed stack once it resumed. deadpool's `Pool::get` is written that way
  (`self.timeout_get(&self.timeouts()).await`): when the Matrix SDK's SQLite stores waited for
  a pooled connection, deadpool read a timeout that was never set, a tokio worker panicked in
  `Instant::checked_add` ("invalid timespec nanoseconds"), and the signed-in room list stayed
  empty (3 of the test account's 34 rooms arrived, the sidebar read "No joined or invited rooms
  found."). The fix adds 0.10% to the summed state size of the app's 10,027 futures
  (215,067,224 to 215,283,384 bytes).

## What the port changed in the app

Marked `JIT PORT` in the source.

- System browser rebuilt on upstream native layers (`src/shared/system_browser.rs`).
- Dock state serde without LiveId serde (`src/dock_serde.rs`); Cx helpers (`src/jit_compat.rs`).
- Window activation through `WindowRef::set_visible(true)`; theme sheet loading; trusted VM call.
- Splash sandbox: heap cap, host policy, instruction budget and time budget set as before;
  mini-app isolates end an evaluation at an uncaught error (`set_splash_bail_on_uncaught_error`).
- `octosense-module` builds against the JIT-line module contract (`ModuleWindows`,
  self-confirmed tools) with no change to `src/module.rs`.
- Apple fonts install over every base-theme build (`apple_fonts::install_over_theme_builds`).
  PingFang goes to makepad as one standalone face per weight, not as the collection file.
- Script tasks drain through `cx.handle_script_tasks()`.
- Shadowed `select` / `form`, tab bar and tooltip signatures, Html `Rc` doc, article-makepad
  text types, `scroll` child renamed `sheet_scroll`.
- `hagency` crate `#![recursion_limit = "1024"]`: relax spends more depth per nested future.

## Gaps against the fork build

- System browser: no navigation policy (`spawn` cannot pin a card to one document), no JS
  bridge, no WebView2 data directory. The fork had these on Windows only, so on macOS the two
  builds behave the same; a Windows build of this line would lose them.
- `Cx::show_notification` is a no-op. On the fork it did something on Android only.
- AES, PMULL and CRC intrinsics are scalar under the JIT: correct, slower than native. A cargo
  build is not affected.
- On Linux x86_64 the runner's log still lists compile errors for bodies it checks ahead of
  use (486 lines): 306 SSE, AVX and AVX2 intrinsics the JIT's std does not have, named by
  fearless_simd's x86 wrapper modules, moxcms's x86 colour conversions and safe_arch. A body
  that uses one traps if the app reaches it. The HTML/CSS preview's renderer draws through
  fearless_simd, and the preview was not opened under the JIT on Linux. On macOS arm64 the log
  lists none of these. They are JIT std gaps; a cargo build is not affected.
- One body the JIT does not compile on any system: `TypeNe::with_fn` in typewit 1.14.2. The log
  line is "macro `projected_type_cmp!` is not supported" (it has no error code, so the counts
  of 10 Nov did not include it). typewit defines that `macro_rules!` through another macro's
  expansion further down the module and brings it into scope with `use`; rustc resolves the
  earlier call through the `use`, and the JIT's parser expands in source order. The body traps
  if called. No run or test of the app reaches it.
- A panic on a JIT compile thread that is not diagnosed: "failed to normalize body for
  codegen: NoSolution". It names a tokio task harness function for one of the app's futures:
  `poll_future` on the future of `account_session::spawn` (10 Nov with the pin of makepad#140,
  and one of three signed-in runs on 11 Nov with the pin of makepad#142), and in one other run
  of 11 Nov `cancel_task` on the Matrix SDK's backwards pagination future when a room opened,
  then the drop glue of an event handler closure in `hagency::encrypted_approvals::Inbox::drop`
  at quit. The app kept running in each of those runs. In the `cancel_task` run the runner
  parked the tokio worker that reached the body ("panic parked on thread tokio-rt-worker ...
  for 600 s"), and the process did not exit on quit. Other runs of the same build did not log
  the panic. A cargo build is not affected.

## Not verified

- Linux and Windows beyond what "Platforms the build was run on" lists: no signed-in run on
  Windows, Linux arm64 or Intel macOS, and `html_preview` was built and run on macOS arm64 only.
- The JIT runner on Windows, and on Linux anything past the sign-in screen (see the same
  section).
- iOS and Android: not built (see the mobile packaging gap above).
- Release packaging (`release.yml`, `release-verify.yml`) on this line.
- Hagency services behind sign-in on the local test front: it serves only discovery and
  OAuth, so the app shows "Could not confirm permission status; retrying." Against a real
  Hagency server the Agent panel, the owner daemon and Agent runs were exercised under the
  JIT on macOS arm64 (see "Owner daemon under the JIT").
- TLS under the JIT against a real homeserver needs the pin of 0.5.0-rc.6 or later
  (OctoSense-org/makepad#147): before it a signed-in run parked on "foreign function
  `ring_core_..._x25519_sc_mask` is not available on this host" at the first HTTPS request, and
  could die later with "failed to normalize body for codegen". With it, signed-in windows on
  three profiles ran against an HTTPS homeserver on macOS arm64 (sync, rooms, threads, the Agent
  panel, a popped-out mini app). A warm run hung once at its third live edit; the pin of
  13 Nov 2026 fixes one cause of such a hang (see "Fixed in makepad after the port").
- LaunchAgent install from a JIT run, and the owner daemon under the JIT on anything but
  macOS arm64.
