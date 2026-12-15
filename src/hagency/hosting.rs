//! Owner hosting on this computer (ADR-192).
//!
//! Each (server, owner) has one owner root per computer, and Desktop is the
//! one that registers its canonical path on first setup. On macOS only the
//! per-user owner daemon opens that root. The daemon runs from this binary
//! (`<exe> daemon …`, dispatched in `main` before the UI); Desktop sets it
//! up, starts and removes its service, and pauses it at quit when the owner
//! chose not to keep the resource pool running. Other platforms keep
//! executing in this process until they ship the daemon.
//!
//! Everything here reads files, runs helper processes or talks to the daemon
//! socket: call it from a worker thread, never from the UI thread. The page
//! state in [`view`] is the exception; it only reads memory.
use std::path::{Path, PathBuf};

pub use ::hagency::daemon::assignment::SetupReason;

/// The argument that selects this binary's daemon command line.
pub const SUBCOMMAND: &str = ::hagency::daemon::cli::SUBCOMMAND;

/// Where this computer keeps the owner-root registry and the daemon home.
#[derive(Clone, Debug)]
pub struct Locations {
    #[cfg(unix)]
    roots: ::hagency::owner_roots::OwnerRoots,
    #[cfg(unix)]
    daemon_home: PathBuf,
}

impl Locations {
    /// The OS user's registry (`~/.hagency-owner-resources`, or a test-support
    /// build's isolated installation) and the one daemon home of every host.
    pub fn system() -> Result<Self, String> {
        #[cfg(unix)]
        return Ok(Self {
            roots: ::hagency::owner_roots::OwnerRoots::system().map_err(|e| e.code().to_owned())?,
            daemon_home: ::hagency::service::default_daemon_dir().map_err(|_| "daemon_home_unavailable".to_owned())?,
        });
        #[cfg(not(unix))]
        Ok(Self {})
    }

    /// A registry and a daemon home inside one private test directory.
    #[cfg(test)]
    pub(crate) fn at(base: &Path) -> Self {
        #[cfg(unix)]
        return Self {
            roots: ::hagency::owner_roots::OwnerRoots::at(base.join("resources")).unwrap(),
            daemon_home: base.join("daemon"),
        };
        #[cfg(not(unix))]
        {
            let _ = base;
            Self {}
        }
    }

    #[cfg(unix)]
    pub fn daemon_home(&self) -> &Path {
        &self.daemon_home
    }
}

#[cfg(unix)]
fn root_code(error: ::hagency::owner_roots::RootError) -> String {
    error.code().to_owned()
}

/// Platforms without the per-user registry use one stable profile-local root.
#[cfg(any(not(unix), test))]
fn profile_owner_root(data_dir: &Path, origin: &str, owner: &str) -> Result<PathBuf, String> {
    let identity = serde_json::to_vec(&(origin, owner)).map_err(|_| "invalid_account_identity")?;
    Ok(data_dir.join("native-owner").join(blake3::hash(&identity).to_hex().as_str()))
}

/// Resolve the one registered owner root; new owners use the canonical path.
pub fn select_root(locations: &Locations, data_dir: &Path, origin: &str, owner: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        let _ = data_dir;
        locations.roots.resolve(origin, owner, None).map_err(root_code)
    }
    #[cfg(not(unix))]
    {
        let _ = locations;
        profile_owner_root(data_dir, origin, owner)
    }
}

/// Signing in does not claim an execution root on a daemon-hosted platform.
/// Setup registers the canonical root; existing registered identities stay pinned.
pub fn sign_in_root(locations: &Locations, data_dir: &Path, origin: &str, owner: &str) -> Result<PathBuf, String> {
    sign_in_root_with(locations, data_dir, origin, owner, cfg!(target_os = "macos"))
}
fn sign_in_root_with(locations: &Locations, data_dir: &Path, origin: &str, owner: &str, delegated: bool) -> Result<PathBuf, String> {
    #[cfg(unix)]
    if delegated {
        return locations.roots.management_root(origin, owner).map_err(root_code);
    }
    let _ = delegated;
    select_root(locations, data_dir, origin, owner)
}

/// Who executes the owner right now, decided from durable state only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Execution {
    /// In this process at the registered root. Never on macOS.
    InProcess,
    /// The per-user daemon in `home` hosts the owner's registered root.
    Daemon { home: PathBuf },
    /// macOS: hosting must be set up first. Nothing runs for this owner: no
    /// in-process owner and no pool workers.
    Setup(SetupReason),
}

pub fn execution(locations: &Locations, origin: &str, owner: &str) -> Result<Execution, String> {
    #[cfg(unix)]
    {
        use ::hagency::daemon::assignment::{Assignment, resolve_with};
        Ok(match resolve_with(&locations.roots, &locations.daemon_home, origin, owner).map_err(str::to_owned)? {
            Assignment::Local => Execution::InProcess,
            Assignment::Daemon { home, .. } => Execution::Daemon { home },
            Assignment::SetupRequired { reason } => Execution::Setup(reason),
        })
    }
    // No daemon and no registry ship here yet.
    #[cfg(not(unix))]
    {
        let _ = (locations, origin, owner);
        Ok(Execution::InProcess)
    }
}

// ----- the installed service ------------------------------------------------

/// The per-user owner-daemon service as installed on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Unknown,
    NotInstalled,
    /// The LaunchAgent runs this executable.
    ThisApp,
    /// The LaunchAgent runs another program, such as the helper of the former
    /// separate Hagency Hosting app. Installing again points it here.
    OtherProgram,
}

/// What a LaunchAgent property list starts: the strings of its
/// `ProgramArguments`, unescaped. The first is the program.
#[cfg(any(target_os = "macos", test))]
fn plist_arguments(plist: &str) -> Option<Vec<String>> {
    let after = &plist[plist.find("<key>ProgramArguments</key>")?..];
    let mut array = &after[after.find("<array>")? + "<array>".len()..after.find("</array>")?];
    let mut arguments = Vec::new();
    while let Some(open) = array.find("<string>") {
        let start = open + "<string>".len();
        let end = start + array[start..].find("</string>")?;
        arguments.push(array[start..end].replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"));
        array = &array[end + "</string>".len()..];
    }
    (!arguments.is_empty()).then_some(arguments)
}

/// The program a LaunchAgent property list starts.
#[cfg(any(target_os = "macos", test))]
fn plist_program(plist: &str) -> Option<String> {
    plist_arguments(plist)?.into_iter().next()
}

/// Whether the service in `plist` is this app's own, registered before an
/// update gave its executable another name: it starts a program that stood
/// beside `exe` and is gone, as the owner daemon of `home`. launchd cannot
/// start such a service, so nothing hosts until it names `exe`.
#[cfg(any(target_os = "macos", test))]
fn names_former_executable(plist: &str, exe: &Path, home: &Path) -> bool {
    let Some(arguments) = plist_arguments(plist) else { return false };
    let Some((program, daemon)) = arguments.split_first() else { return false };
    let program = Path::new(program);
    daemon.iter().map(String::as_str).eq([SUBCOMMAND, "run", "--home"].into_iter().chain(home.to_str()))
        && program != exe
        && matches!(std::fs::symlink_metadata(program), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        && program.parent().and_then(|folder| folder.canonicalize().ok()).as_deref() == exe.parent()
}

#[cfg(any(target_os = "macos", test))]
fn service_at(plist: &Path, exe: &Path) -> Service {
    match std::fs::read_to_string(plist) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Service::NotInstalled,
        Err(_) => Service::Unknown,
        Ok(text) => match plist_program(&text) {
            None => Service::Unknown,
            Some(program) => {
                let program = Path::new(&program);
                if program == exe || program.canonicalize().is_ok_and(|p| p == exe) {
                    Service::ThisApp
                } else {
                    Service::OtherProgram
                }
            }
        },
    }
}

/// The installed owner-daemon LaunchAgent. Only macOS reports one.
pub fn installed_service() -> Service {
    #[cfg(target_os = "macos")]
    {
        let (Some(home), Ok(exe)) = (
            std::env::var_os("HOME").filter(|h| !h.is_empty()),
            std::env::current_exe().and_then(|p| p.canonicalize()),
        ) else {
            return Service::Unknown;
        };
        let plist = PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", ::hagency::service::DAEMON_LABEL));
        service_at(&plist, &exe)
    }
    #[cfg(not(target_os = "macos"))]
    Service::Unknown
}

// ----- helper processes -----------------------------------------------------

#[cfg(unix)]
mod helper {
    use std::{
        ffi::OsStr,
        io::Read,
        path::Path,
        process::{ChildStdin, Command, Stdio},
        sync::{Mutex, atomic::{AtomicBool, Ordering}, mpsc},
        time::{Duration, Instant},
    };

    /// Stops a running job. Closing the enrollment helper's stdin is its
    /// cancellation request (`--cancel-on-stdin-close`).
    #[derive(Default)]
    pub struct Cancellation {
        stopped: AtomicBool,
        stdin: Mutex<Option<ChildStdin>>,
    }

    impl Cancellation {
        pub fn cancel(&self) {
            self.stopped.store(true, Ordering::Release);
            self.stdin.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        pub fn cancelled(&self) -> bool {
            self.stopped.load(Ordering::Acquire)
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum Failure {
        /// The owner cancelled; the helper finished its cancellation.
        Cancelled,
        TimedOut,
        /// A recognized static code, or `setup_failed`.
        Code(&'static str),
        /// The helper could not be started.
        Unavailable,
    }

    /// This executable's daemon command line, carrying the isolated
    /// installation that a test-support build selected at startup.
    pub fn command(exe: &Path, args: &[&OsStr]) -> Command {
        let mut command = Command::new(exe);
        #[cfg(feature = "onboarding-test-support")]
        if let Some(root) = ::hagency::native_owner::resource_activation_fixture_root() {
            command.arg("--hagency-isolated-installation-root").arg(root);
        }
        command.arg(super::SUBCOMMAND).args(args);
        command
    }

    /// Only recognized codes cross into the UI. Raw helper output can contain
    /// account data and is neither displayed nor logged.
    pub fn failure_code(output: &str) -> &'static str {
        for code in owner_dashboard::i18n::SETUP_FAILURE_CODES {
            if output.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|word| word == *code) {
                return code;
            }
        }
        if output.contains("another owner daemon is using this home") {
            return "daemon_already_running";
        }
        "setup_failed"
    }

    fn capture(pipe: Option<impl Read + Send + 'static>, registration: Option<mpsc::SyncSender<()>>) -> mpsc::Receiver<String> {
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut captured = Vec::new();
            if let Some(mut pipe) = pipe {
                let mut buffer = [0u8; 1024];
                let marker = ::hagency::daemon::cli::ENROLLMENT_REGISTERING_LINE.as_bytes();
                let mut line = Vec::with_capacity(marker.len());
                let mut overflow = false;
                while let Ok(count) = pipe.read(&mut buffer) {
                    if count == 0 { break; }
                    let retain = count.min(16_384usize.saturating_sub(captured.len()));
                    captured.extend_from_slice(&buffer[..retain]);
                    for byte in &buffer[..count] {
                        if *byte == b'\n' {
                            if !overflow && line == marker {
                                if let Some(send) = &registration { let _ = send.try_send(()); }
                            }
                            line.clear(); overflow = false;
                        } else if line.len() < marker.len() {
                            line.push(*byte);
                        } else { overflow = true; }
                    }
                }
            }
            let _ = send.send(String::from_utf8_lossy(&captured).into_owned());
        });
        receive
    }

    /// Run one helper to completion and return its standard output. The
    /// enrollment helper owns accepted native custody: after cancellation or
    /// its timeout it receives EOF and is waited for, never killed. Other
    /// helpers are killed at their timeout or three seconds after cancellation.
    pub fn run(command: Command, timeout: Duration, cancel: &Cancellation, enrollment: bool, on_stop: impl Fn()) -> Result<String, Failure> {
        run_observed(command, timeout, cancel, enrollment, on_stop, || {})
    }

    pub fn run_observed(mut command: Command, timeout: Duration, cancel: &Cancellation, enrollment: bool, on_stop: impl Fn(), on_registration: impl Fn()) -> Result<String, Failure> {
        if cancel.cancelled() { return Err(Failure::Cancelled); }
        let mut child = command.stdin(if enrollment { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| Failure::Unavailable)?;
        let (phase_send, phase_receive) = mpsc::sync_channel(1);
        let stdout = capture(child.stdout.take(), enrollment.then_some(phase_send));
        let stderr = capture(child.stderr.take(), None);
        let mut registration_reported = false;
        if enrollment { *cancel.stdin.lock().unwrap_or_else(|e| e.into_inner()) = child.stdin.take(); }
        let start = Instant::now();
        let mut stopping: Option<Instant> = None;
        let result = loop {
            if !registration_reported && phase_receive.try_recv().is_ok() {
                registration_reported = true;
                if stopping.is_none() { on_registration(); }
            }
            if stopping.is_none() && (cancel.cancelled() || start.elapsed() >= timeout) {
                cancel.stdin.lock().unwrap_or_else(|e| e.into_inner()).take();
                stopping = Some(Instant::now());
                on_stop();
            }
            let stopped = || if cancel.cancelled() { Failure::Cancelled } else { Failure::TimedOut };
            match child.try_wait() {
                Ok(Some(status)) => break if stopping.is_some() {
                    Err(stopped())
                } else if status.success() {
                    Ok(stdout.recv_timeout(Duration::from_millis(500)).unwrap_or_default())
                } else {
                    Err(Failure::Code(failure_code(&stderr.recv_timeout(Duration::from_millis(500)).unwrap_or_default())))
                },
                Err(_) => {
                    if !enrollment { let _ = child.kill(); }
                    let _ = child.wait();
                    break Err(Failure::Unavailable);
                }
                Ok(None) if !enrollment && stopping.is_some_and(|at| at.elapsed() >= Duration::from_secs(3)) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(stopped());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        cancel.stdin.lock().unwrap_or_else(|e| e.into_inner()).take();
        result
    }

    /// The enrollment helper reports a native registration it could not
    /// finish, for example while another process holds the owner root. The
    /// service retries it when it opens the root.
    pub fn pending_registration(stdout: &str) -> Option<&'static str> {
        const MARK: &str = "native registration is pending (";
        let rest = &stdout[stdout.find(MARK)? + MARK.len()..];
        Some(match &rest[..rest.find(')')?] {
            "native_owner_root_busy" | "owner_resource_registry_busy" => "owner_handoff_waiting",
            "owner_root_busy_or_invalid" => "owner_root_busy",
            _ => "registration_pending",
        })
    }
}

// ----- jobs: setup, service start and removal -------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Account {
    pub origin: String,
    pub owner: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    /// Register the root, sign a stale enrollment out, enroll through the
    /// browser, install the service and wait for it to report hosting.
    Setup,
    /// Install and start the service of an enrolled owner, then confirm.
    StartService,
    /// Remove the service. The daemon home and enrollment are kept.
    Uninstall,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Preparing,
    SigningIn,
    Registering,
    Cancelling,
    Enabling,
    Confirming,
    Removing,
    /// Finished: the service reports this owner, or was removed.
    Done,
    /// Finished: the service was installed but has not reported hosting.
    Unconfirmed,
    /// Finished: the owner cancelled the browser sign-in.
    Cancelled,
    Failed(&'static str),
}

impl Progress {
    pub fn finished(&self) -> bool {
        matches!(self, Self::Done | Self::Unconfirmed | Self::Cancelled | Self::Failed(_))
    }
}

/// Codes from this module's own steps are static; anything else is generic.
#[cfg(unix)]
fn static_code(code: &str) -> &'static str {
    const KNOWN: &[&str] = &[
        "owner_root_not_registered", "owner_root_invalid", "owner_root_record_invalid",
        "owner_root_registry_unavailable", "owner_root_registry_unsupported", "owner_identity_invalid",
        "daemon_home_unavailable", "daemon_enrollment_storage_unavailable", "daemon_owner_root_invalid",
        "daemon_owner_root_unavailable", "invalid_account_identity",
    ];
    KNOWN.iter().copied().find(|known| *known == code).unwrap_or("setup_failed")
}

/// Which setup steps run, decided on the registered root: `(sign out the
/// stale enrollment, enroll)`. Registration alone can hand an enrolled root
/// that holds the account's executor to the daemon; then neither runs.
#[cfg(unix)]
fn setup_steps(before: &Execution, after: &Execution) -> Result<(bool, bool), &'static str> {
    match (before, after) {
        (_, Execution::Setup(SetupReason::OtherOwner)) => Err("daemon_other_owner_enrolled"),
        (Execution::Setup(_), Execution::Daemon { .. }) => Ok((false, false)),
        (_, Execution::Setup(SetupReason::StaleRoot)) => Ok((true, true)),
        _ => Ok((false, true)),
    }
}

/// Wait until no daemon serves `home` and its lock is free.
#[cfg(unix)]
fn released(home: &Path, timeout: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if daemon::hello(home, std::time::Duration::from_secs(2)).is_none()
            && !matches!(::hagency::daemon::DaemonHome::open(home), Err(::hagency::daemon::HomeError::AlreadyRunning))
        {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

/// Wait until the service reports this owner in a settled hosting state.
#[cfg(unix)]
fn confirm(home: &Path, owner: &str, timeout: std::time::Duration, cancel: &helper::Cancellation) -> Progress {
    use owner_dashboard::dto::HostingState;
    let start = std::time::Instant::now();
    while start.elapsed() < timeout && !cancel.cancelled() {
        if let Some((_, hello)) = daemon::hello(home, std::time::Duration::from_secs(5))
            && hello.owner_id.as_deref() == Some(owner)
            && matches!(hello.hosting, HostingState::Running | HostingState::Paused | HostingState::Stopped)
        {
            return Progress::Done;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Progress::Unconfirmed
}

#[cfg(unix)]
fn run_job(kind: JobKind, account: &Account, data_dir: &Path, cancel: &helper::Cancellation, report: &dyn Fn(Progress)) -> Progress {
    use helper::{Failure, command, run};
    use std::{ffi::OsStr, time::Duration};
    let failed = |failure: Failure| match failure {
        Failure::Cancelled => Progress::Cancelled,
        Failure::TimedOut => Progress::Failed("setup_timed_out"),
        Failure::Code(code) => Progress::Failed(code),
        Failure::Unavailable => Progress::Failed("helper_unavailable"),
    };
    let Ok(exe) = std::env::current_exe() else { return Progress::Failed("helper_unavailable") };
    let locations = match Locations::system() {
        Ok(locations) => locations,
        Err(code) => return Progress::Failed(static_code(&code)),
    };
    let home = locations.daemon_home().as_os_str();
    let (origin, owner) = (account.origin.as_str(), account.owner.as_str());
    let account_home = match ::hagency::daemon::accounts::home(locations.daemon_home(), origin, owner) {
        Ok(home) => home,
        Err(_) => return Progress::Failed("daemon_home_unavailable"),
    };
    if kind == JobKind::Uninstall {
        return match run(command(&exe, &[OsStr::new("uninstall")]), Duration::from_secs(30), cancel, false, || {}) {
            Ok(_) => Progress::Done,
            Err(Failure::Code("setup_failed")) => Progress::Failed("service_remove_failed"),
            Err(failure) => failed(failure),
        };
    }
    if kind == JobKind::Setup && (installed_service() == Service::OtherProgram
        || (account_home != locations.daemon_home() && daemon::requires_upgrade(&account_home)))
    {
        // Replace the old single-account executable before enrolling another
        // account. A running multi-account service keeps its existing workers.
        match run(command(&exe, &[OsStr::new("uninstall")]), Duration::from_secs(30), &helper::Cancellation::default(), false, || {}) {
            Ok(_) => {}
            Err(Failure::Code("setup_failed")) => return Progress::Failed("service_remove_failed"),
            Err(failure) => return failed(failure),
        }
        if !released(locations.daemon_home(), Duration::from_secs(20)) {
            return Progress::Failed("daemon_service_stop_pending");
        }
    }
    let mut registration_pending = None;
    if kind == JobKind::Setup {
        let before = match execution(&locations, origin, owner) {
            Ok(Execution::Setup(SetupReason::OtherOwner)) => return Progress::Failed("daemon_other_owner_enrolled"),
            Ok(before) => before,
            Err(code) => return Progress::Failed(static_code(&code)),
        };
        // Only Desktop registers the root; the daemon only looks it up.
        if let Err(code) = select_root(&locations, data_dir, origin, owner) {
            return Progress::Failed(static_code(&code));
        }
        let after = match execution(&locations, origin, owner) {
            Ok(after) => after,
            Err(code) => return Progress::Failed(static_code(&code)),
        };
        let (stale, enroll) = match setup_steps(&before, &after) {
            Ok(steps) => steps,
            Err(code) => return Progress::Failed(code),
        };
        if stale {
            // The enrollment names another root: revoke its executor first, so
            // enrolling the registered root never leaves a second executor.
            let sign_out = command(&exe, &[OsStr::new("sign-out"), OsStr::new("--home"), home, OsStr::new("--server"), OsStr::new(origin), OsStr::new("--owner"), OsStr::new(owner)]);
            if let Err(failure) = run(sign_out, Duration::from_secs(60), &helper::Cancellation::default(), false, || {}) {
                return failed(failure);
            }
        }
        if enroll {
            report(Progress::SigningIn);
            let enrollment = command(&exe, &[
                OsStr::new("enroll"), OsStr::new("--home"), home, OsStr::new("--server"), OsStr::new(origin),
                OsStr::new("--owner"), OsStr::new(owner), OsStr::new("--cancel-on-stdin-close"),
            ]);
            match helper::run_observed(enrollment, Duration::from_secs(300), cancel, true,
                || report(Progress::Cancelling), || {
                    report(Progress::Registering);
                    super::backend::Service::request_current_daemon_handoff(account);
                }) {
                Ok(stdout) => if let Some(code) = helper::pending_registration(&stdout) {
                    registration_pending = Some(code);
                    makepad_widgets::warning!("Hosting enrollment finished with a pending registration: {code}");
                },
                Err(failure) => return failed(failure),
            }
        }
    }
    report(Progress::Enabling);
    if installed_service() != Service::ThisApp || daemon::hello(locations.daemon_home(), Duration::from_secs(3)).is_none() {
        let install = command(&exe, &[OsStr::new("install"), OsStr::new("--home"), home]);
        match run(install, Duration::from_secs(30), &helper::Cancellation::default(), false, || {}) {
            Ok(_) => {}
            Err(Failure::Code("setup_failed")) => return Progress::Failed("service_start_failed"),
            Err(failure) => return failed(failure),
        }
    }
    report(Progress::Confirming);
    let result = confirm(&account_home, owner, Duration::from_secs(45), cancel);
    match (result, registration_pending) {
        (Progress::Unconfirmed, Some(code)) => Progress::Failed(code),
        (result, _) => result,
    }
}

// ----- the daemon socket: pause at quit, resume at start --------------------

#[cfg(unix)]
mod daemon {
    #[cfg(target_os = "macos")]
    use owner_dashboard::dto::HostingState;
    use owner_dashboard::transport::{
        API_VERSION, Command, DaemonConnection, DaemonEndpoint, Hello, READ_TIMEOUT, Request, new_request_id,
    };
    #[cfg(target_os = "macos")]
    use owner_dashboard::transport::{OutcomeState, TransportError};
    use std::{path::Path, time::Duration};

    fn hello_request() -> Request {
        Request { version: API_VERSION, request_id: new_request_id("odq"), owner_id: None, expected_revision: None, command: Command::Hello }
    }

    pub fn requires_upgrade(scoped_home: &Path) -> bool {
        let Ok(mut connection) = DaemonConnection::connect(&DaemonEndpoint::new(scoped_home)) else { return false };
        // Older daemons reject the accountScope field. A current daemon
        // explicitly reports an unknown account when the directory is new.
        connection.call(&hello_request(), Duration::from_secs(3)).ok()
            .and_then(|reply| reply.error).is_some_and(|error| error.code == "invalid_request")
    }

    pub fn hello(home: &Path, timeout: Duration) -> Option<(DaemonConnection, Hello)> {
        let mut connection = DaemonConnection::connect(&DaemonEndpoint::new(home)).ok()?;
        let hello = connection.call(&hello_request(), timeout.min(READ_TIMEOUT)).ok()?.hello().ok()?;
        Some((connection, hello))
    }

    #[cfg(target_os = "macos")]
    fn request(owner: &str, command: Command) -> Request {
        Request { version: API_VERSION, request_id: new_request_id("odq"), owner_id: Some(owner.into()), expected_revision: None, command }
    }

    /// Pause hosting of `owner` before Desktop exits. True when this call
    /// paused it (or may have), so the next start resumes it.
    #[cfg(target_os = "macos")]
    pub fn pause_for_quit(home: &Path, owner: &str, timeout: Duration) -> bool {
        let Some((mut connection, hello)) = hello(home, Duration::from_secs(3)) else { return false };
        if hello.owner_id.as_deref() != Some(owner) || !matches!(hello.hosting, HostingState::Running | HostingState::Starting) {
            return false;
        }
        match connection.call(&request(owner, Command::PauseHosting), timeout) {
            Ok(reply) => reply.outcome().is_ok_and(|outcome| outcome.state != OutcomeState::Unchanged),
            Err(TransportError::Uncertain) => true,
            Err(_) => false,
        }
    }

    /// Resume hosting that Desktop paused when it quit. `false` asks to retry
    /// later: the service is not reachable or busy yet.
    #[cfg(target_os = "macos")]
    pub fn resume_after_start(home: &Path, owner: &str) -> bool {
        let Some((mut connection, hello)) = hello(home, READ_TIMEOUT) else { return false };
        if hello.owner_id.as_deref() != Some(owner) {
            // Another owner, or none: nothing of this owner's is paused.
            return true;
        }
        match hello.hosting {
            // Hosting already runs; a stop is never undone here.
            HostingState::Running | HostingState::Stopped | HostingState::Unconfigured => return true,
            HostingState::Draining => return false,
            _ => {}
        }
        match connection.call(&request(owner, Command::ResumeHosting), Duration::from_secs(15)) {
            Ok(reply) => match reply.outcome() {
                Ok(_) => true,
                Err(error) => !matches!(error.code.as_str(), "busy" | "in_progress" | "outcome_unknown" | "daemon_stopping"),
            },
            Err(_) => false,
        }
    }
}

/// Pause hosting of `owner` before Desktop exits; see the daemon module.
/// Blocking, bounded by `timeout`. True when Desktop paused it.
pub fn pause_for_quit(origin: &str, owner: &str, timeout: std::time::Duration) -> bool {
    #[cfg(target_os = "macos")]
    if let Ok(base) = ::hagency::service::default_daemon_dir()
        && let Ok(home) = ::hagency::daemon::accounts::home(&base, origin, owner) {
        return daemon::pause_for_quit(&home, owner, timeout);
    }
    let _ = (origin, owner, timeout);
    false
}

/// Resume hosting that Desktop paused at its last quit. Blocking. False asks
/// the caller to retry later.
pub fn resume_after_start(origin: &str, owner: &str, legacy: bool) -> bool {
    #[cfg(target_os = "macos")]
    if let Ok(base) = ::hagency::service::default_daemon_dir()
        && let Ok(home) = ::hagency::daemon::accounts::home(&base, origin, owner) {
        if legacy && home != base { return true; }
        return daemon::resume_after_start(&home, owner);
    }
    let _ = (origin, owner, legacy);
    true
}

// ----- page state shared by every Hosting page ------------------------------

/// What the Hosting page shows for an account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// `None` until the first read for this account completes.
    pub execution: Option<Result<Execution, String>>,
    pub service: Option<Service>,
    /// The running job, or the last finished one, for this account.
    pub job: Option<(JobKind, Progress)>,
    /// Which pools' Claude Agents run in containers on this computer; `None`
    /// until read, and where this computer cannot run them.
    pub containers: Option<owner_dashboard::ContainerChoices>,
    /// Changes whenever anything above changes.
    pub generation: u64,
}

#[derive(Default)]
struct Shared {
    account: Option<Account>,
    view: View,
    reading: bool,
    read_at: Option<std::time::Instant>,
    /// A pool's container change is running (one at a time); it, not a
    /// read, decides.
    containers_running: bool,
    /// One job at a time, whichever account started it.
    #[cfg(unix)]
    running: bool,
    #[cfg(unix)]
    cancel: Option<std::sync::Arc<helper::Cancellation>>,
}

static SHARED: std::sync::LazyLock<std::sync::Mutex<Shared>> = std::sync::LazyLock::new(Default::default);

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Status reads while a page is visible.
const READ_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// The page state for `account`, scheduling a background status read when
/// the last one is older than two seconds. Reads only memory.
pub fn view(account: &Account) -> View {
    let mut state = shared();
    if state.account.as_ref() != Some(account) {
        // Another account: its setup can never complete for this one.
        #[cfg(unix)]
        if let Some(cancel) = state.cancel.take() {
            cancel.cancel();
        }
        state.account = Some(account.clone());
        let generation = state.view.generation + 1;
        state.view = View { generation, ..View::default() };
        state.read_at = None;
    }
    if !state.reading && state.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY) {
        state.reading = true;
        let account = account.clone();
        let spawned = std::thread::Builder::new().name("owner-hosting-status".into()).spawn(move || {
            let execution = Locations::system().and_then(|l| execution(&l, &account.origin, &account.owner));
            let service = installed_service();
            let read = read_containers(&account);
            let mut state = shared();
            state.reading = false;
            state.read_at = Some(std::time::Instant::now());
            let containers = merged_containers(state.view.containers.as_ref(), read, state.containers_running);
            if state.account.as_ref() == Some(&account)
                && (state.view.execution.as_ref() != Some(&execution)
                    || state.view.service != Some(service)
                    || state.view.containers != containers)
            {
                state.view.execution = Some(execution);
                state.view.service = Some(service);
                state.view.containers = containers;
                state.view.generation += 1;
                drop(state);
                makepad_widgets::SignalToUI::set_ui_signal();
            }
        });
        if spawned.is_err() {
            state.reading = false;
        }
    }
    state.view.clone()
}

/// Start a job for `account`. Refused while another job runs.
pub fn start(kind: JobKind, account: &Account) -> bool {
    #[cfg(unix)]
    {
        let mut state = shared();
        if state.running || state.account.as_ref() != Some(account) {
            return false;
        }
        let cancel = std::sync::Arc::new(helper::Cancellation::default());
        state.running = true;
        state.cancel = Some(cancel.clone());
        let first = match kind {
            JobKind::Setup => Progress::Preparing,
            JobKind::StartService => Progress::Enabling,
            JobKind::Uninstall => Progress::Removing,
        };
        state.view.job = Some((kind, first));
        state.view.generation += 1;
        drop(state);
        let account = account.clone();
        let data_dir = crate::app_data_dir().to_owned();
        let spawned = std::thread::Builder::new().name("owner-hosting-job".into()).spawn(move || {
            let publish = |progress: Progress| {
                let mut state = shared();
                if state.account.as_ref() == Some(&account) {
                    state.view.job = Some((kind, progress.clone()));
                    state.view.generation += 1;
                    // The next read shows the new enrollment or service.
                    if progress.finished() { state.read_at = None; }
                }
                drop(state);
                makepad_widgets::SignalToUI::set_ui_signal();
            };
            let outcome = run_job(kind, &account, &data_dir, &cancel, &publish);
            {
                let mut state = shared();
                state.running = false;
                if state.cancel.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(c, &cancel)) {
                    state.cancel = None;
                }
            }
            publish(outcome);
        });
        if spawned.is_err() {
            let mut state = shared();
            state.running = false;
            state.cancel = None;
            state.view.job = Some((kind, Progress::Failed("helper_unavailable")));
            state.view.generation += 1;
        }
        true
    }
    #[cfg(not(unix))]
    {
        let _ = (kind, account);
        false
    }
}

/// macOS, once at start: an update that gives this app's executable another
/// name leaves the hosting service registered to a program that is gone.
/// launchd cannot start it, so the owner's Agents stay offline. Register this
/// executable in its place, as the owner would in Hosting Options.
///
/// Only a service that this app registered itself and whose daemon no longer
/// runs is changed. Another app's service, and a daemon that still runs from
/// before the update, are left as they are; Hosting Options offers the
/// change. Blocking.
pub fn follow_renamed_executable() {
    #[cfg(target_os = "macos")]
    {
        use std::{ffi::OsStr, time::Duration};
        let (Some(user_home), Ok(exe), Ok(locations)) = (
            std::env::var_os("HOME").filter(|h| !h.is_empty()),
            std::env::current_exe().and_then(|p| p.canonicalize()),
            Locations::system(),
        ) else {
            return;
        };
        let home = locations.daemon_home();
        let plist = PathBuf::from(user_home)
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", ::hagency::service::DAEMON_LABEL));
        if !std::fs::read_to_string(&plist).is_ok_and(|text| names_former_executable(&text, &exe, home)) {
            return;
        }
        // One job at a time: the owner may be asking for the same in Hosting Options.
        {
            let mut state = shared();
            if state.running { return; }
            state.running = true;
        }
        // Registering stops the registered service first. A daemon that still
        // runs from before the update may be in the middle of an Agent's run.
        let idle = daemon::hello(home, Duration::from_secs(2)).is_none()
            && !matches!(::hagency::daemon::DaemonHome::open(home), Err(::hagency::daemon::HomeError::AlreadyRunning));
        let registered = idle.then(|| {
            let install = helper::command(&exe, &[OsStr::new("install"), OsStr::new("--home"), home.as_os_str()]);
            helper::run(install, Duration::from_secs(30), &helper::Cancellation::default(), false, || {})
        });
        {
            let mut state = shared();
            state.running = false;
            // The next read shows the service as it is now.
            state.read_at = None;
        }
        match registered {
            None => makepad_widgets::log!("The hosting service names this app's former executable, and its daemon still runs: left as it is."),
            Some(Ok(_)) => makepad_widgets::log!("The hosting service named this app's former executable: registered this one."),
            Some(Err(failure)) => makepad_widgets::warning!("The hosting service names this app's former executable and was not registered again: {failure:?}"),
        }
        makepad_widgets::SignalToUI::set_ui_signal();
    }
}

/// Run `pool`'s Claude Agents in containers (finding the runtime and
/// preparing the image, minutes the first time) or back in the sandbox. The
/// choice is kept in this computer's daemon home and applies from each of
/// the pool's Agents' next run. Refused while a change runs.
pub fn set_containers(pool: String, on: bool) -> bool {
    use owner_dashboard::{ContainerProblem, PoolContainers};
    #[cfg(unix)]
    {
        let mut guard = shared();
        let state = &mut *guard;
        if state.containers_running {
            return false;
        }
        let Some(account) = state.account.clone() else { return false };
        state.containers_running = true;
        let choices = state.view.containers.get_or_insert_with(Default::default);
        choices.pools.insert(pool.clone(), if on { PoolContainers::TurningOn } else { PoolContainers::Off });
        state.view.generation += 1;
        drop(guard);
        let changing = pool.clone();
        let worker_account = account.clone();
        let spawned = std::thread::Builder::new().name("owner-hosting-containers".into()).spawn(move || {
            let result = change_containers(&worker_account, &changing, on);
            finish_containers(&worker_account, changing, result);
        });
        if spawned.is_err() {
            finish_containers(&account, pool, PoolContainers::Failed(ContainerProblem::Other));
        }
        true
    }
    #[cfg(not(unix))]
    {
        let _ = (pool, on, ContainerProblem::Other, PoolContainers::Off);
        false
    }
}

#[cfg(unix)]
fn finish_containers(account: &Account, pool: String, result: owner_dashboard::PoolContainers) {
    let mut guard = shared();
    let state = &mut *guard;
    state.containers_running = false;
    if state.account.as_ref() != Some(account) { return; }
    state.view.containers.get_or_insert_with(Default::default).pools.insert(pool, result);
    state.view.generation += 1;
    drop(guard);
    makepad_widgets::SignalToUI::set_ui_signal();
}

#[cfg(unix)]
fn change_containers(account: &Account, pool: &str, on: bool) -> owner_dashboard::PoolContainers {
    use ::hagency::pool_containers::{self, Error, ProbeError};
    use owner_dashboard::{ContainerProblem, PoolContainers};
    let Some(daemon_home) = container_home(account) else {
        return PoolContainers::Failed(ContainerProblem::Other);
    };
    if !on {
        return match pool_containers::turn_off(&daemon_home, pool) {
            Ok(()) => PoolContainers::Off,
            // Whatever is saved.
            Err(_) => read_containers(account).map(|choices| choices.of(pool)).unwrap_or_default(),
        };
    }
    let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else {
        return PoolContainers::Failed(ContainerProblem::Other);
    };
    match pool_containers::turn_on(&daemon_home, std::path::Path::new(&home), pool) {
        Ok(_) => PoolContainers::On,
        Err(error) => {
            makepad_widgets::warning!("A pool's containers did not turn on: {error:?}");
            left_by_failure(&daemon_home, pool, match error {
                Error::Probe(ProbeError::NoClient) => ContainerProblem::NoRuntime,
                Error::Probe(ProbeError::EngineUnavailable) => ContainerProblem::EngineStopped,
                Error::Probe(ProbeError::BuildFailed) => ContainerProblem::BuildFailed,
                _ => ContainerProblem::Other,
            })
        }
    }
}

/// Where a turn-on that failed leaves `pool`. A pool that is already chosen
/// (when it was created, or turned on earlier) stays chosen: its Agents wait,
/// they do not fall back to the sandbox. Any other pool keeps the sandbox.
#[cfg(unix)]
fn left_by_failure(daemon_home: &Path, pool: &str, problem: owner_dashboard::ContainerProblem) -> owner_dashboard::PoolContainers {
    use owner_dashboard::PoolContainers;
    match ::hagency::pool_containers::load(daemon_home) {
        Ok(Some(setting)) if setting.pools.contains(pool) => PoolContainers::Waiting(problem),
        _ => PoolContainers::Failed(problem),
    }
}

/// Whether a pool of `account` can be created with containers chosen: on a
/// computer that can run them, once the account's hosting has a home here.
/// The Hosting page offers each pool's switch on the same computers.
pub fn containers_offered(account: &Account) -> bool {
    #[cfg(unix)]
    {
        container_home(account).is_some_and(|home| home.is_dir())
    }
    #[cfg(not(unix))]
    {
        let _ = account;
        false
    }
}

/// A pool is about to be created with containers chosen for it. Keeps the
/// choice with the creating command, so that it holds however the command's
/// result arrives. False when it cannot be kept: the pool is then not
/// created, since it would run in the sandbox.
pub fn expect_containers(account: &Account, command: &str) -> bool {
    #[cfg(unix)]
    {
        container_home(account).is_some_and(|home| ::hagency::pool_containers::expect(&home, command).is_ok())
    }
    #[cfg(not(unix))]
    {
        let _ = (account, command);
        false
    }
}

/// Whether `pool` is listed as its owner's choice of containers: its Agents
/// then run in one or do not start.
pub fn containers_chosen(account: &Account, pool: &str) -> bool {
    #[cfg(unix)]
    {
        container_home(account).is_some_and(|home| {
            matches!(::hagency::pool_containers::load(&home), Ok(Some(setting)) if setting.pools.contains(pool))
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (account, pool);
        false
    }
}

/// What came of a new pool's container choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatedContainers {
    /// Its creating command did not ask for containers.
    NotAsked,
    /// Chosen; finding the runtime and preparing the image has started.
    Preparing,
    /// Chosen, and this computer has no Docker-compatible app: its Agents
    /// wait for one.
    NoRuntime,
    /// The choice could not be saved, so the pool would run in the sandbox.
    Unsaved,
}

/// `command` created `pool`. Where the command asked for containers the pool
/// is chosen at once, before anything is prepared, and turning on starts in
/// the background; until that succeeds its Agents do not start.
pub fn pool_created(account: &Account, command: &str, pool: &str) -> CreatedContainers {
    #[cfg(unix)]
    {
        let Some(daemon_home) = container_home(account) else { return CreatedContainers::Unsaved };
        let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from);
        let created = list_created(&daemon_home, home.as_deref(), command, pool);
        if matches!(created, CreatedContainers::Preparing | CreatedContainers::NoRuntime) {
            // Without a runtime this ends at once, with the reason for the
            // Hosting page to show.
            prepare_created(account.clone(), pool.to_owned());
        }
        created
    }
    #[cfg(not(unix))]
    {
        // Named here so that a build without the daemon has a use for them.
        let _ = (account, command, pool, CreatedContainers::Preparing, CreatedContainers::NoRuntime, CreatedContainers::Unsaved);
        CreatedContainers::NotAsked
    }
}

/// Lists the pool `command` created, where the command asked for containers.
/// `home` is where a Docker-compatible client is looked for.
#[cfg(unix)]
fn list_created(daemon_home: &Path, home: Option<&Path>, command: &str, pool: &str) -> CreatedContainers {
    match ::hagency::pool_containers::created(daemon_home, command, pool) {
        Ok(false) => CreatedContainers::NotAsked,
        Err(error) => {
            makepad_widgets::warning!("A new pool's container choice was not saved: {error:?}");
            CreatedContainers::Unsaved
        }
        Ok(true) if home.is_some_and(::hagency::pool_containers::client_found) => CreatedContainers::Preparing,
        Ok(true) => CreatedContainers::NoRuntime,
    }
}

/// How long a new pool's turning on waits for a change that is running.
#[cfg(unix)]
const CREATED_WAIT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Turns a newly created, already chosen pool on in the background, after
/// any change that is running. Whatever comes of it the pool stays chosen;
/// the Hosting page shows where it stopped and offers to try again.
#[cfg(unix)]
fn prepare_created(account: Account, pool: String) {
    use owner_dashboard::PoolContainers;
    let _ = std::thread::Builder::new().name("owner-hosting-containers".into()).spawn(move || {
        let deadline = std::time::Instant::now() + CREATED_WAIT;
        loop {
            let mut guard = shared();
            let state = &mut *guard;
            if !state.containers_running {
                state.containers_running = true;
                if state.account.as_ref() == Some(&account) {
                    state.view.containers.get_or_insert_with(Default::default).pools.insert(pool.clone(), PoolContainers::TurningOn);
                    state.view.generation += 1;
                }
                break;
            }
            drop(guard);
            if std::time::Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        makepad_widgets::SignalToUI::set_ui_signal();
        let result = change_containers(&account, &pool, true);
        finish_containers(&account, pool, result);
    });
}

#[cfg(unix)]
fn container_home(account: &Account) -> Option<PathBuf> {
    let base = ::hagency::service::default_daemon_dir().ok()?;
    ::hagency::daemon::accounts::home(&base, &account.origin, &account.owner).ok()
}

/// The saved choices; reads one small file. `None` where this computer
/// cannot run containers.
fn read_containers(account: &Account) -> Option<owner_dashboard::ContainerChoices> {
    use owner_dashboard::{ContainerChoices, PoolContainers};
    #[cfg(unix)]
    {
        let daemon_home = container_home(account)?;
        Some(match ::hagency::pool_containers::load(&daemon_home) {
            Ok(None) => ContainerChoices::default(),
            Ok(Some(setting)) => {
                let state = if setting.cli.is_file() { PoolContainers::On } else { PoolContainers::Unavailable };
                ContainerChoices { pools: setting.pools.into_iter().map(|pool| (pool, state)).collect(), unreadable: false }
            }
            Err(_) => ContainerChoices { unreadable: true, ..Default::default() },
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (account, ContainerChoices::default(), PoolContainers::Off);
        None
    }
}

/// A running change decides, and a pool's failure stays shown until the
/// owner changes that pool's switch again. So does the reason a chosen pool
/// waits, for as long as the saved choice says only that it cannot run.
fn merged_containers(
    current: Option<&owner_dashboard::ContainerChoices>,
    read: Option<owner_dashboard::ContainerChoices>,
    running: bool,
) -> Option<owner_dashboard::ContainerChoices> {
    use owner_dashboard::PoolContainers;
    if running {
        return current.cloned();
    }
    let mut read = read?;
    for (pool, state) in current.map(|c| &c.pools).into_iter().flatten() {
        let kept = match state {
            PoolContainers::Failed(_) => read.of(pool) == PoolContainers::Off,
            PoolContainers::Waiting(_) => read.pools.get(pool) == Some(&PoolContainers::Unavailable),
            _ => false,
        };
        if kept {
            read.pools.insert(pool.clone(), *state);
        }
    }
    Some(read)
}

/// Cancel the running setup's browser sign-in.
pub fn cancel() {
    #[cfg(unix)]
    if let Some(cancel) = shared().cancel.clone() {
        cancel.cancel();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use ::hagency::daemon::enrollment::Enrollment;
    use ::hagency::native_owner::NativeOwner;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_running_container_change_decides_and_a_failure_waits_for_the_owner() {
        use owner_dashboard::{ContainerChoices, ContainerProblem, PoolContainers as P};
        let choices = |pools: &[(&str, P)]| ContainerChoices {
            pools: pools.iter().map(|(pool, state)| (pool.to_string(), *state)).collect(),
            unreadable: false,
        };
        let failed = P::Failed(ContainerProblem::EngineStopped);
        // Not offered on this computer: no switch.
        assert_eq!(merged_containers(None, None, false), None);
        assert_eq!(merged_containers(None, Some(choices(&[])), false), Some(choices(&[])));
        // A running change decides over a read.
        let turning = choices(&[("a", P::TurningOn)]);
        assert_eq!(merged_containers(Some(&turning), Some(choices(&[])), true), Some(turning.clone()));
        // A pool's failure waits for its owner; other pools follow the read.
        let current = choices(&[("a", failed), ("b", P::On)]);
        assert_eq!(merged_containers(Some(&current), Some(choices(&[])), false), Some(choices(&[("a", failed)])));
        // A choice saved since, by this app or another, replaces the failure.
        let on = choices(&[("a", P::On)]);
        assert_eq!(merged_containers(Some(&current), Some(on.clone()), false), Some(on.clone()));
        let gone = choices(&[("a", P::Unavailable)]);
        assert_eq!(merged_containers(Some(&on), Some(gone.clone()), false), Some(gone));
        // Choices that cannot be read stop every Claude pool, failed or not.
        let unreadable = ContainerChoices { unreadable: true, ..Default::default() };
        let merged = merged_containers(Some(&current), Some(unreadable), false).unwrap();
        assert_eq!((merged.of("a"), merged.of("c")), (P::Unavailable, P::Unavailable));
        // The reason a chosen pool waits stays shown while the saved choice
        // says only that nothing can run it, and goes when the choice does.
        let waiting = P::Waiting(ContainerProblem::NoRuntime);
        let current = choices(&[("a", waiting), ("b", waiting)]);
        let read = choices(&[("a", P::Unavailable), ("b", P::On)]);
        assert_eq!(merged_containers(Some(&current), Some(read), false), Some(choices(&[("a", waiting), ("b", P::On)])));
        assert_eq!(merged_containers(Some(&current), Some(choices(&[])), false), Some(choices(&[])));
    }

    #[test]
    fn a_pool_created_with_containers_chosen_is_listed_before_any_runtime_is_found() {
        use ::hagency::pool_containers::{self, Error, isolation};
        use owner_dashboard::{ContainerProblem, PoolContainers};
        let temp = Temp::new();
        let daemon_home = temp.0.join("daemon");
        private(&daemon_home);
        // A command that did not ask for containers lists nothing.
        assert_eq!(list_created(&daemon_home, None, "command-a", "resource_a"), CreatedContainers::NotAsked);
        assert!(pool_containers::load(&daemon_home).unwrap().is_none());
        assert_eq!(left_by_failure(&daemon_home, "resource_a", ContainerProblem::NoRuntime), PoolContainers::Failed(ContainerProblem::NoRuntime));
        // One that asked: its pool is chosen at once, with nothing to run it
        // yet, so its Agents start in a container or not at all.
        pool_containers::expect(&daemon_home, "command-a").unwrap();
        assert_eq!(list_created(&daemon_home, None, "command-a", "resource_a"), CreatedContainers::NoRuntime);
        assert!(matches!(isolation(&daemon_home, "resource_a"), Err(Error::NotReady)));
        assert!(isolation(&daemon_home, "resource_b").unwrap().is_none(), "other pools keep the sandbox");
        // A turn-on that fails leaves it chosen; another pool keeps the sandbox.
        assert_eq!(left_by_failure(&daemon_home, "resource_a", ContainerProblem::EngineStopped), PoolContainers::Waiting(ContainerProblem::EngineStopped));
        assert_eq!(left_by_failure(&daemon_home, "resource_b", ContainerProblem::EngineStopped), PoolContainers::Failed(ContainerProblem::EngineStopped));
        // The same result arriving again changes nothing.
        assert_eq!(list_created(&daemon_home, None, "command-a", "resource_a"), CreatedContainers::NotAsked);
        assert!(matches!(isolation(&daemon_home, "resource_a"), Err(Error::NotReady)));
        // Where a client is looked for and found, preparing is what comes next.
        pool_containers::expect(&daemon_home, "command-b").unwrap();
        let home = temp.0.join("home");
        let expected = if pool_containers::client_found(&home) { CreatedContainers::Preparing } else { CreatedContainers::NoRuntime };
        assert_eq!(list_created(&daemon_home, Some(&home), "command-b", "resource_b"), expected);
        assert!(matches!(isolation(&daemon_home, "resource_b"), Err(Error::NotReady)));
        // Turning the pools off is the owner's way back to the sandbox.
        pool_containers::turn_off(&daemon_home, "resource_a").unwrap();
        pool_containers::turn_off(&daemon_home, "resource_b").unwrap();
        assert!(isolation(&daemon_home, "resource_a").unwrap().is_none());
        assert!(pool_containers::load(&daemon_home).unwrap().is_none());
    }

    /// The switch end to end with a real engine, in the daemon home that
    /// `HAGENCY_OWNER_DAEMON_HOME` names (an empty folder, never the real
    /// one): turning a pool on finds the client and its engine, prepares the
    /// image and saves a choice its launches can run, while other pools keep
    /// the sandbox; turning the last pool off removes the choice. Then a pool
    /// created with containers chosen: it is listed before anything is
    /// prepared, turned on in the background, and its launches then run.
    #[test]
    #[ignore = "explicit Docker-compatible engine and an empty HAGENCY_OWNER_DAEMON_HOME"]
    fn the_container_switch_turns_on_and_off_with_a_real_engine() {
        use ::hagency::pool_containers::isolation;
        use owner_dashboard::PoolContainers;
        assert!(std::env::var_os("HAGENCY_OWNER_DAEMON_HOME").is_some_and(|h| !h.is_empty()));
        let daemon = ::hagency::service::default_daemon_dir().unwrap();
        assert_eq!(std::fs::read_dir(&daemon).unwrap().count(), 0, "an empty daemon home");
        let account = Account { origin: ORIGIN.into(), owner: OWNER.into() };
        shared().account = Some(account.clone());
        let daemon = container_home(&account).unwrap();
        private(&daemon);
        let settled = |pool: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1200);
            loop {
                let state = shared();
                if !state.containers_running {
                    return state.view.containers.as_ref().map(|c| c.of(pool));
                }
                drop(state);
                assert!(std::time::Instant::now() < deadline, "the change ended");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        };
        assert!(set_containers("resource_a".into(), true));
        // (the change runs the client at least twice: far longer than this call)
        assert!(!set_containers("resource_b".into(), true), "refused while a change runs");
        assert_eq!(settled("resource_a"), Some(PoolContainers::On));
        assert!(set_containers("resource_b".into(), true));
        assert_eq!(settled("resource_b"), Some(PoolContainers::On));
        let saved = read_containers(&account).unwrap();
        assert_eq!(
            (saved.of("resource_a"), saved.of("resource_b"), saved.of("resource_c")),
            (PoolContainers::On, PoolContainers::On, PoolContainers::Off),
        );
        assert!(isolation(&daemon, "resource_a").unwrap().is_some());
        assert!(isolation(&daemon, "resource_c").unwrap().is_none(), "other pools keep the sandbox");
        assert!(set_containers("resource_a".into(), false));
        assert_eq!(settled("resource_a"), Some(PoolContainers::Off));
        assert!(isolation(&daemon, "resource_a").unwrap().is_none());
        assert!(isolation(&daemon, "resource_b").unwrap().is_some(), "the other pool keeps its choice");
        assert!(set_containers("resource_b".into(), false));
        assert_eq!(settled("resource_b"), Some(PoolContainers::Off));
        assert_eq!(read_containers(&account), Some(Default::default()));
        assert!(isolation(&daemon, "resource_b").unwrap().is_none());
        // Created with containers chosen: no switch is pressed.
        assert!(containers_offered(&account));
        assert!(expect_containers(&account, "command-created"));
        assert_eq!(pool_created(&account, "command-created", "resource_d"), CreatedContainers::Preparing);
        assert!(read_containers(&account).unwrap().pools.contains_key("resource_d"), "chosen at once");
        assert!(containers_chosen(&account, "resource_d") && !containers_chosen(&account, "resource_a"));
        assert!(!matches!(isolation(&daemon, "resource_d"), Ok(None)), "a container or no start, never the sandbox");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1200);
        while !matches!(isolation(&daemon, "resource_d"), Ok(Some(_))) {
            assert!(std::time::Instant::now() < deadline, "the new pool was turned on");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(settled("resource_d"), Some(PoolContainers::On));
        assert_eq!(pool_created(&account, "command-created", "resource_d"), CreatedContainers::NotAsked, "one result, one change");
        assert!(isolation(&daemon, "resource_a").unwrap().is_none(), "other pools keep the sandbox");
        assert!(set_containers("resource_d".into(), false));
        assert_eq!(settled("resource_d"), Some(PoolContainers::Off));
        assert_eq!(read_containers(&account), Some(Default::default()));
    }

    const ORIGIN: &str = "https://hagency.example.test/";
    const OWNER: &str = "@owner:hagency.example.test";
    const OTHER: &str = "@other:hagency.example.test";

    /// A private temporary directory: tests never touch the user's own
    /// registry, daemon home or Desktop data.
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "hagency-hosting-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            private(&path);
            Self(path.canonicalize().unwrap())
        }
        fn locations(&self) -> Locations {
            let locations = Locations::at(&self.0);
            private(locations.daemon_home());
            locations
        }
        fn data_dir(&self) -> PathBuf {
            self.0.join("desktop-data")
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn private(path: &Path) {
        std::fs::create_dir_all(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// A root an older daemon enrolled under its home, optionally holding an
    /// executor resume record.
    fn enrolled_daemon_root(locations: &Locations, record: Option<bool>) -> PathBuf {
        let root = ::hagency::owner_host::initialize(&locations.daemon_home().join("owners").join("legacy")).unwrap();
        if let Some(active) = record {
            NativeOwner::write_test_resume_record(&root, ORIGIN, OWNER, "daemon-client", active);
        }
        Enrollment::enroll(locations.daemon_home(), ORIGIN, OWNER, None, &root).unwrap();
        root
    }

    fn canonical(locations: &Locations) -> PathBuf {
        locations.roots.base()
            .join(::hagency::owner_roots::OWNERS)
            .join(::hagency::owner_roots::key(ORIGIN, OWNER))
    }

    fn daemon(locations: &Locations) -> Execution {
        Execution::Daemon { home: locations.daemon_home().to_owned() }
    }

    fn obsolete_root(data: &Path, origin: &str, owner: &str) -> Result<PathBuf, String> {
        let identity=serde_json::to_vec(&(origin,owner)).unwrap();
        Ok(data.join("native-owner").join(blake3::hash(&identity).to_hex().as_str()))
    }

    #[test]
    fn profile_local_owner_root_keeps_its_derivation_and_creates_no_second_root() {
        let temp = Temp::new();
        let data = temp.data_dir();
        let expected = obsolete_root(&data, ORIGIN, OWNER).unwrap();
        private(&expected);
        std::fs::write(expected.join("identity-marker"), b"same identity").unwrap();
        assert_eq!(profile_owner_root(&data, ORIGIN, OWNER).unwrap(), expected);
        assert_eq!(std::fs::read(expected.join("identity-marker")).unwrap(), b"same identity");
        assert_eq!(std::fs::read_dir(data.join("native-owner")).unwrap().count(), 1);
    }

    #[test]
    fn unregistered_old_roots_are_not_adopted_implicitly() {
        let temp = Temp::new();
        let locations = temp.locations();
        let legacy = ::hagency::owner_host::initialize(&obsolete_root(&temp.data_dir(), ORIGIN, OWNER).unwrap()).unwrap();
        // An unregistered daemon root does not establish the account's identity.
        enrolled_daemon_root(&locations, Some(true));
        let root = select_root(&locations, &temp.data_dir(), ORIGIN, OWNER).unwrap();
        assert_ne!(root, legacy);
        assert!(legacy.exists());
        assert_eq!(root, canonical(&locations));
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), Some(root.clone()));
        // Another Desktop profile of the same account finds the same root.
        assert_eq!(select_root(&locations, &temp.0.join("other-profile"), ORIGIN, OWNER).unwrap(), root);
        assert!(!canonical(&locations).exists());
    }

    #[test]
    fn unregistered_daemon_roots_do_not_implicitly_claim_the_owner() {
        for active in [true, false] {
            let temp = Temp::new();
            let locations = temp.locations();
            let daemon_root = enrolled_daemon_root(&locations, Some(active));
            assert_ne!(select_root(&locations, &temp.data_dir(), ORIGIN, OWNER).unwrap(), daemon_root, "active={active}");
            assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), Some(canonical(&locations)));
        }
    }

    #[test]
    fn without_an_existing_root_the_canonical_root_is_registered_and_nothing_is_created() {
        let temp = Temp::new();
        let locations = temp.locations();
        // A daemon root without an executor record is not the account's root.
        enrolled_daemon_root(&locations, None);
        let root = select_root(&locations, &temp.data_dir(), ORIGIN, OWNER).unwrap();
        assert_eq!(root, canonical(&locations));
        assert!(!root.exists(), "registration names the root; the daemon creates it");
        // A Desktop root created later never replaces the registration.
        ::hagency::owner_host::initialize(&obsolete_root(&temp.data_dir(), ORIGIN, OWNER).unwrap()).unwrap();
        assert_eq!(select_root(&locations, &temp.data_dir(), ORIGIN, OWNER).unwrap(), root);
        // Another owner's enrollment is never this owner's root.
        let other = Temp::new();
        let locations = other.locations();
        let daemon_root = enrolled_daemon_root(&locations, Some(true));
        assert_ne!(select_root(&locations, &other.data_dir(), ORIGIN, OTHER).unwrap(), daemon_root);
    }

    #[test]
    fn macos_sign_in_uses_only_registered_identity_and_never_claims_an_old_root() {
        let temp = Temp::new();
        let locations = temp.locations();
        let canonical_path = canonical(&locations);
        // A profile without the account's root claims nothing at sign-in.
        assert_eq!(sign_in_root_with(&locations, &temp.data_dir(), ORIGIN, OWNER, true).unwrap(), canonical_path);
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), None);
        // Setup registers the canonical root; later sign-ins pin it.
        let registered = select_root(&locations, &temp.data_dir(), ORIGIN, OWNER).unwrap();
        assert_eq!(registered, canonical(&locations));
        assert_eq!(sign_in_root_with(&locations, &temp.data_dir(), ORIGIN, OWNER, true).unwrap(), registered);
        // An old root remains unclaimed until explicitly registered. Once
        // registered, sign-in preserves the existing daemon identity.
        let other = Temp::new();
        let locations = other.locations();
        let own = ::hagency::owner_host::initialize(&obsolete_root(&other.data_dir(), ORIGIN, OWNER).unwrap()).unwrap();
        Enrollment::enroll(locations.daemon_home(), ORIGIN, OWNER, None, &own).unwrap();
        assert_eq!(sign_in_root_with(&locations, &other.data_dir(), ORIGIN, OWNER, true).unwrap(), canonical(&locations));
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), None);
        locations.roots.resolve(ORIGIN, OWNER, Some(&own)).unwrap();
        assert_eq!(sign_in_root_with(&locations, &other.data_dir(), ORIGIN, OWNER, true).unwrap(), own);
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), Some(own));
        assert_eq!(execution(&locations, ORIGIN, OWNER).unwrap(), daemon(&locations));
        // Where Desktop executes in process, a sign-in needs a root at once.
        let third = Temp::new();
        let locations = third.locations();
        assert_eq!(sign_in_root_with(&locations, &third.data_dir(), ORIGIN, OWNER, false).unwrap(), canonical(&locations));
    }

    #[test]
    fn management_only_sign_in_preserves_private_canonical_parents() {
        const CHILD: &str = "HAGENCY_PRIVATE_CANONICAL_PARENTS_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            // A shell changes only the child process's umask, never the test
            // runner's process-wide mask while other tests may create files.
            let name = "hagency::hosting::tests::management_only_sign_in_preserves_private_canonical_parents";
            let result = std::process::Command::new("/bin/sh")
                .args(["-c", "umask 022; exec \"$@\"", "private-canonical-parents"])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture", "--test-threads=1"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(result.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}", String::from_utf8_lossy(&result.stderr));
            return;
        }
        let temp = Temp::new();
        let locations = temp.locations();
        assert!(!locations.roots.base().exists());
        assert!(sign_in_root_with(&locations, &temp.data_dir(), "invalid origin", OWNER, true).is_err());
        assert!(!locations.roots.base().exists());
        let root = sign_in_root_with(&locations, &temp.data_dir(), ORIGIN, OWNER, true).unwrap();
        assert_eq!(root, canonical(&locations));
        assert!(!root.exists());
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), None);
        assert!(!locations.roots.base().join(::hagency::owner_roots::RECORDS).exists());

        // Management can open its owner host before Setup opens the canonical
        // resource ledger. Its strict private-directory gate must still pass.
        ::hagency::owner_host::initialize(&root).unwrap();
        for directory in [locations.roots.base().to_owned(), root.parent().unwrap().to_owned(), root] {
            assert_eq!(std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777, 0o700,
                "{}", directory.display());
            hagency_platform::private_state::directory(&directory).unwrap();
        }
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), None);
        assert!(!locations.roots.base().join("domain.sqlite3").exists());
        assert_eq!(std::fs::read_dir(locations.daemon_home()).unwrap().count(), 0);
    }

    #[test]
    fn management_only_sign_in_refuses_writable_canonical_parents_without_repair() {
        for owners in [false, true] {
            let temp = Temp::new();
            let locations = temp.locations();
            let path = if owners {
                private(locations.roots.base());
                locations.roots.base().join(::hagency::owner_roots::OWNERS)
            } else { locations.roots.base().to_owned() };
            private(&path);
            let sentinel = path.join("foreign-data");
            std::fs::write(&sentinel, b"unchanged").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
            assert!(sign_in_root_with(&locations, &temp.data_dir(), ORIGIN, OWNER, true).is_err());
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o777);
            assert_eq!(std::fs::read(sentinel).unwrap(), b"unchanged");
            assert!(!canonical(&locations).exists());
            assert!(!locations.roots.base().join(::hagency::owner_roots::RECORDS).exists());
        }
    }

    #[test]
    fn management_only_sign_in_refuses_symlink_canonical_parents() {
        for owners in [false, true] {
            let temp = Temp::new();
            let locations = temp.locations();
            let target = temp.0.join("untouched");
            private(&target);
            std::fs::write(target.join("sentinel"), b"unchanged").unwrap();
            let link = if owners {
                private(locations.roots.base());
                locations.roots.base().join(::hagency::owner_roots::OWNERS)
            } else { locations.roots.base().to_owned() };
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert!(sign_in_root_with(&locations, &temp.data_dir(), ORIGIN, OWNER, true).is_err());
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            assert_eq!(std::fs::read(target.join("sentinel")).unwrap(), b"unchanged");
            assert_eq!(std::fs::read_dir(target).unwrap().count(), 1);
        }
    }

    #[test]
    fn management_only_sign_in_does_not_adopt_foreign_owner_state() {
        let temp = Temp::new();
        let locations = temp.locations();
        private(locations.roots.base());
        private(&locations.roots.base().join(::hagency::owner_roots::OWNERS));
        let root = canonical(&locations);
        private(&root);
        let sentinel = root.join("foreign-state");
        std::fs::write(&sentinel, b"unchanged").unwrap();
        assert_eq!(sign_in_root_with(&locations, &temp.data_dir(), ORIGIN, OWNER, true).unwrap(), root);
        assert!(::hagency::owner_host::initialize(&root).is_err());
        assert_eq!(std::fs::read(sentinel).unwrap(), b"unchanged");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        assert_eq!(locations.roots.lookup(ORIGIN, OWNER).unwrap(), None);
    }

    #[test]
    fn macos_requires_setup_and_never_runs_the_owner_in_this_process() {
        let temp = Temp::new();
        let locations = temp.locations();
        let setup = |reason| if cfg!(target_os = "macos") { Execution::Setup(reason) } else { Execution::InProcess };
        // Nothing enrolled, before and after registration.
        assert_eq!(execution(&locations, ORIGIN, OWNER).unwrap(), setup(SetupReason::NotEnrolled));
        ::hagency::owner_host::initialize(&obsolete_root(&temp.data_dir(), ORIGIN, OWNER).unwrap()).unwrap();
        let registered = select_root(&locations, &temp.data_dir(), ORIGIN, OWNER).unwrap();
        assert_eq!(execution(&locations, ORIGIN, OWNER).unwrap(), setup(SetupReason::NotEnrolled));
        // A daemon enrollment from before ADR-192 names another root: stale.
        enrolled_daemon_root(&locations, Some(true));
        assert_eq!(execution(&locations, ORIGIN, OWNER).unwrap(), setup(SetupReason::StaleRoot));
        // A second account can set up hosting alongside the first.
        assert_eq!(execution(&locations, ORIGIN, OTHER).unwrap(), setup(SetupReason::NotEnrolled));
        // Enrolling the registered root hands execution to the daemon.
        Enrollment::enroll(locations.daemon_home(), ORIGIN, OWNER, None, &registered).unwrap();
        assert_eq!(execution(&locations, ORIGIN, OWNER).unwrap(), daemon(&locations));
        assert_eq!(execution(&locations, ORIGIN.trim_end_matches('/'), OWNER).unwrap(), daemon(&locations));
    }

    #[test]
    fn setup_signs_out_only_a_stale_enrollment_and_skips_what_registration_settled() {
        let home = || Execution::Daemon { home: "/h".into() };
        let setup = Execution::Setup;
        assert_eq!(setup_steps(&setup(SetupReason::NotEnrolled), &setup(SetupReason::NotEnrolled)), Ok((false, true)));
        assert_eq!(setup_steps(&setup(SetupReason::StaleRoot), &setup(SetupReason::StaleRoot)), Ok((true, true)));
        // Registering the enrolled root resolved it: keep its executor.
        assert_eq!(setup_steps(&setup(SetupReason::StaleRoot), &home()), Ok((false, false)));
        // Already hosted: a renewed sign-in enrolls again without a sign-out.
        assert_eq!(setup_steps(&home(), &home()), Ok((false, true)));
        assert_eq!(setup_steps(&setup(SetupReason::NotEnrolled), &setup(SetupReason::OtherOwner)), Err("daemon_other_owner_enrolled"));
    }

    #[test]
    fn the_service_check_names_this_app_another_program_or_none() {
        let temp = Temp::new();
        let exe = temp.0.join("Hagency Desktop.app/Contents/MacOS/hagency");
        let plist = temp.0.join("io.hagency.owner-daemon.plist");
        assert_eq!(service_at(&plist, &exe), Service::NotInstalled);
        let write = |program: &Path| std::fs::write(&plist, ::hagency::service::daemon_launchd_plist(
            program, Path::new("/home/a/owner-daemon"), "/usr/bin", Path::new("/tmp/owner-daemon.log"))).unwrap();
        write(&exe);
        assert_eq!(service_at(&plist, &exe), Service::ThisApp);
        write(&exe.with_file_name("rinx"));
        assert_eq!(service_at(&plist, &exe), Service::OtherProgram);
        write(Path::new("/Applications/Hagency Hosting.app/Contents/Helpers/hagency"));
        assert_eq!(service_at(&plist, &exe), Service::OtherProgram);
        assert_eq!(plist_program("<key>ProgramArguments</key><array><string>/a &amp; b</string></array>").as_deref(), Some("/a & b"));
        std::fs::write(&plist, "not a property list").unwrap();
        assert_eq!(service_at(&plist, &exe), Service::Unknown);
    }

    #[test]
    fn a_service_left_at_this_apps_former_name_is_told_from_every_other() {
        let temp = Temp::new();
        let folder = temp.0.join("Hagency Desktop.app/Contents/MacOS");
        let other = temp.0.join("Hagency Hosting.app/Contents/Helpers");
        for folder in [&folder, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (exe, former) = (folder.join("hagency"), folder.join("rinx"));
        std::fs::write(&exe, "").unwrap();
        let home = Path::new("/home/a/owner-daemon");
        let plist = |program: &Path, home: &Path| ::hagency::service::daemon_launchd_plist(
            program, home, "/usr/bin", Path::new("/tmp/owner-daemon.log"));
        // Registered before an update renamed the executable: the program is gone.
        assert!(names_former_executable(&plist(&former, home), &exe, home));
        // Registered to this executable.
        assert!(!names_former_executable(&plist(&exe, home), &exe, home));
        // A build folder keeps the former executable, which still runs.
        std::fs::write(&former, "").unwrap();
        assert!(!names_former_executable(&plist(&former, home), &exe, home));
        std::fs::remove_file(&former).unwrap();
        // Another app's program, there or gone, and one in a folder that is gone.
        std::fs::write(other.join("hagency"), "").unwrap();
        assert!(!names_former_executable(&plist(&other.join("hagency"), home), &exe, home));
        assert!(!names_former_executable(&plist(&other.join("rinx"), home), &exe, home));
        assert!(!names_former_executable(&plist(&temp.0.join("Gone.app/Contents/MacOS/rinx"), home), &exe, home));
        // Another daemon home, and a command line that is not the daemon's.
        assert!(!names_former_executable(&plist(&former, Path::new("/home/b/owner-daemon")), &exe, home));
        let isolated = plist(&former, home).replace("<string>daemon</string>", "<string>--hagency-isolated-installation-root</string>\n    <string>/i</string>\n    <string>daemon</string>");
        assert_eq!(plist_arguments(&isolated).map(|a| a.len()), Some(7));
        assert!(!names_former_executable(&isolated, &exe, home));
        assert!(!names_former_executable("not a property list", &exe, home));
    }

    #[test]
    fn helper_failures_are_classified_without_exposing_raw_output() {
        use helper::{failure_code, pending_registration};
        assert_eq!(failure_code("Error: daemon_other_owner_enrolled account=private"), "daemon_other_owner_enrolled");
        assert_eq!(failure_code("Error: owner_root_not_registered"), "owner_root_not_registered");
        assert_eq!(failure_code("daemon_install_location_unsupported: /private/account/path"), "daemon_install_location_unsupported");
        assert_eq!(failure_code("Error: another owner daemon is using this home"), "daemon_already_running");
        assert_eq!(failure_code("token=private provider message"), "setup_failed");
        assert_eq!(pending_registration("Enrolled @o:s but native registration is pending (owner_root_busy_or_invalid). The"), Some("owner_root_busy"));
        assert_eq!(pending_registration("Enrolled @o:s but native registration is pending (owner_resource_registry_busy)."), Some("owner_handoff_waiting"));
        assert_eq!(pending_registration("Enrolled @o:s but native registration is pending (native_owner_root_busy)."), Some("owner_handoff_waiting"));
        assert_eq!(pending_registration("Enrolled @o:s but native registration is pending (server_unavailable)."), Some("registration_pending"));
        assert_eq!(pending_registration("Enrolled @o:s with the existing executor"), None);
        assert_eq!(static_code("owner_root_record_invalid"), "owner_root_record_invalid");
        assert_eq!(static_code("/private/path"), "setup_failed");
    }

    #[test]
    fn enrollment_progress_is_streamed_bounded_and_contains_no_helper_text() {
        use helper::{Cancellation, run_observed};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        let count = AtomicUsize::new(0);
        let directory = Temp::new();
        let acknowledgement = directory.0.join("registration-observed");
        let mut command = std::process::Command::new("python3");
        command.env("HAGENCY_PROGRESS_ACK", &acknowledgement).args(["-c", r#"
import os, sys, time
from pathlib import Path
sys.stdout.write('https://test/authorize?secret=private\nHAGENCY_ENROLLMENT_NATIVE_')
sys.stdout.flush()
time.sleep(0.02)
sys.stdout.write('REGISTRATION_V1\n')
sys.stdout.flush()
deadline = time.monotonic() + 5
while not Path(os.environ['HAGENCY_PROGRESS_ACK']).exists():
    if time.monotonic() > deadline: sys.exit(1)
    time.sleep(0.01)
"#]);
        let output = run_observed(command, Duration::from_secs(10), &Cancellation::default(), true, || {}, || {
            // The helper cannot exit successfully until this callback runs.
            std::fs::write(&acknowledgement, b"observed").unwrap();
            count.fetch_add(1, Ordering::AcqRel);
        }).unwrap();
        assert!(output.contains("secret=private"));
        assert_eq!(count.load(Ordering::Acquire), 1);
    }

    #[test]
    fn enrollment_cancellation_waits_for_the_helper_and_other_helpers_are_bounded() {
        use helper::{Cancellation, Failure, run};
        use std::time::{Duration, Instant};
        let shell = |script: &str| {
            let mut command = std::process::Command::new("/bin/sh");
            command.args(["-c", script]);
            command
        };
        // EOF reaches the enrollment helper; its own drain decides when it ends.
        let start = Instant::now();
        let error = run(shell("cat >/dev/null; sleep 1.2; exit 0"), Duration::from_millis(50), &Cancellation::default(), true, || {}).unwrap_err();
        assert_eq!(error, Failure::TimedOut);
        assert!(start.elapsed() >= Duration::from_millis(1200));
        let cancel = Cancellation::default();
        cancel.cancel();
        assert_eq!(run(shell("exit 0"), Duration::from_secs(5), &cancel, true, || {}), Err(Failure::Cancelled));
        assert_eq!(run(shell("echo ok"), Duration::from_secs(5), &Cancellation::default(), false, || {}).unwrap().trim(), "ok");
        assert_eq!(
            run(shell("echo 'Error: owner_root_invalid' >&2; exit 1"), Duration::from_secs(5), &Cancellation::default(), false, || {}),
            Err(Failure::Code("owner_root_invalid"))
        );
        let start = Instant::now();
        assert_eq!(run(shell("sleep 30"), Duration::from_millis(200), &Cancellation::default(), false, || {}), Err(Failure::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
