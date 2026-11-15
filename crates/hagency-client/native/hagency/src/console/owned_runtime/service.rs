//! One explicit service intent per Agent. Room workers retain their own context,
//! authorization and ledger. Discovery never carries credentials or tool grants.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const ALL_ROOMS: &str = "*";
pub(super) struct ServiceEntry {
    pin: DevicePin,
    intent: RuntimeIntent,
    gate: Arc<Mutex<()>>,
    cancel: watch::Sender<bool>,
    task: RetainedTask,
    health: watch::Receiver<ServiceHealth>,
    fenced: Arc<AtomicBool>,
    restart: ServiceRestart,
}
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServiceHealth {
    phase: &'static str,
    last_error: Option<&'static str>,
    problems: Vec<serde_json::Value>,
}
struct RetryState {
    failures: u8,
    next: Instant,
    error: &'static str,
}
#[derive(Clone, Copy, Default)]
pub(in crate::console) struct ServiceRestart {
    failures: u8,
    next: Option<Instant>,
}
impl ServiceRestart {
    pub(in crate::console) fn due(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| now.saturating_duration_since(next) > Duration::from_secs(60)) {
            *self = Self::default();
        }
        if now < *self.next.get_or_insert(now + Duration::from_secs(2)) {
            return false;
        }
        self.failures = self.failures.saturating_add(1).min(6);
        self.next = Some(now + Duration::from_secs((2u64 << self.failures).min(60)));
        true
    }
}
fn schedule_retry(
    retries: &mut BTreeMap<String, RetryState>,
    binding: &str,
    error: &'static str,
    at: Instant,
) {
    let failures = retries
        .get(binding)
        .map_or(1, |retry| retry.failures.saturating_add(1));
    let seconds = 2u64.saturating_pow(u32::from(failures.min(6))).min(60);
    retries.insert(
        binding.into(),
        RetryState {
            failures,
            next: at + Duration::from_secs(seconds),
            error,
        },
    );
}

fn startup_check(error: &RuntimeError) -> &'static str {
    match error {
        RuntimeError::Ledger => "open_or_read_ledger",
        RuntimeError::ModelProfile => "match_saved_model_profile",
        RuntimeError::Executable => "verify_provider_executable",
        RuntimeError::IntentBusy => "lock_runtime_intents",
        RuntimeError::Authorization | RuntimeError::ExecutionDevice => "verify_device_authority",
        _ => "start_room",
    }
}
fn log_room_start_failure(agent: &str, binding: &str, check: &'static str, code: &'static str) {
    tracing::warn!(stage = "agent_room_start", agent_id = agent, binding_id = binding, check, code, "An Agent room did not start");
}

/// What an Agent service does after one pass of its loop.
///
/// Only a stop ends it: the owner's consent is gone, the runtime is closing or
/// another sign-in took this device. So does an Agent moved to another device.
/// Every other failure is tried again, a little later each time. After a sleep
/// or a network loss the owner's sign-in has to be renewed before this device
/// is authorized again, and until then each pass fails with an authorization
/// error that says nothing about the owner's consent. Ending there kept every
/// local Agent of a Mac down for 8 hours after its lid was closed (2026-11-16),
/// while the Agents still read as started. Each pass asks for fresh
/// authorization, so nothing runs on an older one.
#[derive(Debug, PartialEq)]
enum NextPass {
    After(Duration),
    End,
}
#[derive(Default)]
struct DiscoveryBackoff {
    failures: u8,
    healthy: u8,
    jitter: u64,
}
impl DiscoveryBackoff {
    fn for_service(agent: &str, device: &str) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        (agent, device).hash(&mut hash);
        Self { jitter: hash.finish(), ..Self::default() }
    }
    fn next_pass(&mut self, result: &Result<(), RuntimeError>) -> NextPass {
        match result {
            Ok(()) if self.failures != 0 => {
                self.healthy += 1;
                if self.healthy == 3 {
                    self.failures = 0;
                    self.healthy = 0;
                }
            }
            Ok(()) => {}
            Err(RuntimeError::Stopped | RuntimeError::ExecutionDevice) => return NextPass::End,
            Err(_) => {
                self.healthy = 0;
                self.failures = self.failures.saturating_add(1).min(6);
            }
        }
        let base = 1_000u64 << self.failures;
        let delay = match self.failures {
            0 => 2_000,
            // Keep services spread out even after a long outage.
            6 => 55_000 + self.jitter % 5_001,
            _ => base + self.jitter % (base / 8 + 1),
        };
        NextPass::After(Duration::from_millis(delay))
    }
    fn recovered(&self) -> bool {
        self.failures == 0
    }
}

/// How long a service that served waits before it looks again. While a Room
/// starts, stops, waits for a retry or the Rooms change, it looks again in 2
/// seconds, so a new or paused Room is seen at once. With nothing to do it
/// slows down step by step to one look every 10 seconds: each look reads the
/// Agent and its bindings from the server, and a device with a dozen quiet
/// Agents asked about every one of them every 2 seconds (2026-12-07), adding
/// to the server's load exactly when it was failing.
fn serving_delay(busy: bool, quiet: &mut u8) -> Duration {
    if busy {
        *quiet = 0;
        return Duration::from_secs(2);
    }
    *quiet = quiet.saturating_add(1);
    Duration::from_secs(match *quiet {
        0 | 1 => 2,
        2 => 4,
        3 => 8,
        _ => 10,
    })
}

/// The server's word on the Agent. "retired" is final: the Agent never runs
/// again on any device, so its service ends and its intent goes with it. A
/// retired Agent was asked about every 2 seconds for as long as the device ran,
/// and was started again after every restart (2026-12-07).
fn agent_retired(value: &serde_json::Value) -> bool {
    value["agent"]["state"].as_str() == Some("retired")
}
fn service_exit_is_fenced(reason: &str) -> bool {
    matches!(reason, "cancelled" | "service_turned_off" | "runtime_closing" | "agent_retired" | "device_identity_changed" | "agent_execution_device_required")
}
fn stopped_service_phase(entry: Option<&ServiceEntry>, pin: &DevicePin, intent: &RuntimeIntent) -> &'static str {
    if entry.is_some_and(|entry| entry.recoverable(pin, intent)) { "enabled_not_running" }
    else { "restart_required" }
}

impl ServiceEntry {
    fn awaiting_recovery(&self) -> bool {
        self.task.is_finished() && !*self.cancel.borrow() && !self.fenced.load(Ordering::Acquire)
    }
    fn recovery_matches(&self, pin: &DevicePin, intent: &RuntimeIntent) -> bool {
        &self.pin == pin && self.intent == *intent
            && !*self.cancel.borrow() && !self.fenced.load(Ordering::Acquire)
    }
    fn recoverable(&self, pin: &DevicePin, intent: &RuntimeIntent) -> bool {
        self.task.is_finished() && self.recovery_matches(pin, intent)
    }
    fn claim_restart(&mut self, pin: &DevicePin, intent: &RuntimeIntent, now: Instant) -> bool {
        self.recoverable(pin, intent) && self.restart.due(now)
    }
    pub(super) fn profile_matches(&self, pin: &DevicePin) -> bool {
        self.pin.origin == pin.origin
            && self.pin.issuer == pin.issuer
            && self.pin.subject == pin.subject
            && self.pin.owner == pin.owner
            && self.pin.user == pin.user
            && !self.task.is_finished()
    }
    pub(super) fn cancel_now(&self) {
        self.cancel.send_replace(true);
    }
}

/// Non-authoritative UI/start preferences. These contain no enabled flag,
/// consent, credential, lease or path, and are never read by recovery.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::console) struct ServiceOptions {
    pub agent_id: String,
    pub device_id: String,
    pub effort: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedOptions {
    version: u8,
    profile_identity: String,
    options: Vec<ServiceOptions>,
}
fn read_options(path: &std::path::Path, identity: &str) -> Result<SavedOptions, RuntimeError> {
    use std::io::Read;
    let file = match hagency_store::private::open(path, false) {
        Ok(file) => file,
        Err(hagency_store::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SavedOptions {
                version: RUNTIME_STATE_VERSION,
                profile_identity: identity.into(),
                options: Vec::new(),
            });
        }
        Err(error) => return Err(runtime_store_error("open_agent_service_options", error)),
    };
    let mut bytes = Vec::new();
    file.take(262145)
        .read_to_end(&mut bytes)
        .map_err(|error| runtime_io_error("read_agent_service_options", &error))?;
    if bytes.len() > 262144 {
        return Err(RuntimeError::Profile);
    }
    let Some(value) = current_runtime_state(&bytes, identity)? else {
        return Ok(SavedOptions { version: RUNTIME_STATE_VERSION, profile_identity: identity.into(), options: Vec::new() });
    };
    let values: SavedOptions = serde_json::from_value(value).map_err(|_| RuntimeError::Profile)?;
    let mut unique = BTreeSet::new();
    if values.version != RUNTIME_STATE_VERSION
        || values.profile_identity != identity
        || values.options.len() > 1024
        || values.options.iter().any(|option| {
            option.agent_id.is_empty()
                || option.device_id.is_empty()
                || ![
                    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
                ]
                .contains(&option.effort.as_str())
                || !unique.insert((&option.agent_id, &option.device_id))
        })
    {
        return Err(RuntimeError::Profile);
    }
    Ok(values)
}
fn options_for_device(values: SavedOptions, agent: &str, device: &str) -> Option<ServiceOptions> {
    values
        .options
        .into_iter()
        .find(|option| option.agent_id == agent && option.device_id == device)
}
fn save_options(
    path: &std::path::Path,
    identity: &str,
    option: ServiceOptions,
) -> Result<(), RuntimeError> {
    let lock_path = path.with_file_name("agent-service-options.lock");
    let lock = open_runtime_lock(&lock_path, "open_agent_service_options_lock")?;
    lock_runtime_state(&lock,"lock_agent_service_options")?;
    let mut values = read_options(path, identity)?;
    values
        .options
        .retain(|value| value.agent_id != option.agent_id || value.device_id != option.device_id);
    values.options.push(option);
    let bytes = serde_json::to_vec(&values).map_err(|_| RuntimeError::Profile)?;
    if bytes.len() > 262144 || values.options.len() > 1024 {
        return Err(RuntimeError::Profile);
    }
    hagency_store::private::replace(path, &bytes)
        .map_err(|error| runtime_store_error("write_agent_service_options", error))
}

/// An owner request's failure, read by `said()` as every failure of this host
/// is: what it decides is a refusal, the rest is tried again.
pub(super) fn owner_error(error: super::super::server_login::OwnerError) -> RuntimeError {
    if server_storage_unavailable(error.status, &error.code) {
        RuntimeError::StorageUnavailable
    } else if said(&error) == crate::console::native::Said::Decided {
        RuntimeError::Authorization
    } else {
        RuntimeError::Transport
    }
}
fn said(error: &super::super::server_login::OwnerError) -> crate::console::native::Said {
    crate::console::native::NativeError {
        status: error.status,
        code: error.code.clone(),
    }
    .said()
}

/// A running service asking about its Agent. The server answers 404 when the
/// Agent is no longer this owner's personal Agent, and that is final: the
/// Agent does not run on this device any more. Its 401 (the device's
/// authorization lapsed, as it does in a sleep) and every other refusal can
/// pass, so the service tries those again. A 404 with no code of the server's
/// in it, from something on the way, decides nothing.
fn assignment_error(error: super::super::server_login::OwnerError) -> RuntimeError {
    if error.status == 404 && said(&error) == crate::console::native::Said::Decided {
        RuntimeError::ExecutionDevice
    } else {
        owner_error(error)
    }
}

fn remove_agent_intents(
    path: &std::path::Path,
    identity: &str,
    agent: &str,
) -> Result<(), RuntimeError> {
    let lock_path = path.with_file_name("runtime-intents.lock");
    let lock = open_runtime_lock(&lock_path, "open_runtime_intent_lock")?;
    lock_runtime_state(&lock,"lock_runtime_intents")?;
    let mut values = read_intents(path, identity)?;
    values.intents.retain(|intent| intent.agent_id != agent);
    hagency_store::private::replace(
        path,
        &serde_json::to_vec(&values).map_err(|_| RuntimeError::Profile)?,
    )
    .map_err(|error| runtime_store_error("remove_agent_intents", error))
}
fn service_enabled(
    path: &std::path::Path,
    identity: &str,
    intent: &RuntimeIntent,
) -> Result<bool, RuntimeError> {
    Ok(read_intents(path, identity)?
        .intents
        .iter()
        .any(|value| value == intent))
}
fn active_binding_ids(bindings: &[Binding], agent: &str) -> BTreeSet<String> {
    bindings
        .iter()
        .filter(|binding| binding.agent_id == agent && binding.state == "active")
        .map(|binding| binding.id.clone())
        .collect()
}

fn retain_attempted_rooms(attempted: &mut BTreeSet<String>, active: &BTreeSet<String>, present: &BTreeSet<String>) {
    attempted.retain(|binding| active.contains(binding) && present.contains(binding));
}

/// The profile must be this owner's own connection to the coding tool the
/// Agent uses: the same checks as a single Room start (`OwnedRuntime::start`).
/// Comparing with the owner's Codex account alone refused every Claude Code
/// and Octos Agent with "runtime_profile_unavailable".
async fn owner_connection(
    root: &std::path::Path,
    origin: &str,
    issuer: &str,
    subject: &str,
    owner: &str,
    config: &StartConfig,
) -> Result<(), RuntimeError> {
    use super::super::owner_provider::{external, selected_reference};
    runtime::validate(&config.profile, &config.credential_ref)
        .map_err(|_| RuntimeError::Profile)?;
    let expected = external::paths_for_reference(
        root,
        origin,
        issuer,
        subject,
        owner,
        &config.credential_ref,
    )
    .map_err(|_| RuntimeError::Profile)?;
    // A profile that is not this owner's connection is refused as such before
    // the program lookup, which would otherwise search for another runtime.
    if config.profile.codex_home != expected.codex_home
        || config.profile.home != expected.home
        || config.profile.shared_auth != expected.shared
        || config.credential_ref != expected.credential_ref
    {
        return Err(RuntimeError::Profile);
    }
    if config.profile.executable
        != external::execution_binary(runtime::kind(&config.credential_ref)).await
            .map_err(|error| RuntimeError::Execution(error.code))?
    {
        return Err(RuntimeError::Executable);
    }
    if runtime::managed_reference(&config.credential_ref).is_some() {
        external::verify_reference(&config.profile.codex_home, &config.credential_ref)
            .map_err(|_| RuntimeError::Profile)?;
    } else if selected_reference(&config.profile.codex_home, config.profile.shared_auth)
        .map_err(|_| RuntimeError::Profile)?
        != config.credential_ref
    {
        return Err(RuntimeError::Profile);
    }
    Ok(())
}

impl OwnedRuntime {
    pub(in crate::console) async fn claim_service_recovery(
        &self,
        console: &Console,
    ) -> Result<Option<(RuntimeIntent,u64)>, RuntimeError> {
        let _activity = self.tasks.enter().map_err(|_| RuntimeError::Stopped)?;
        if !self.services.lock().await.values().any(ServiceEntry::awaiting_recovery) {
            return Ok(None);
        }
        let device = console.authorized_device().await.map_err(device_error)?;
        let pin = DevicePin::from(&device);
        let mut services = self.services.lock().await;
        device.bearer().map_err(|_| RuntimeError::Authorization)?;
        for entry in services.values().filter(|entry| entry.pin != pin) {
            entry.fenced.store(true, Ordering::Release);
        }
        if !services.values().any(|entry| entry.recoverable(&pin, &entry.intent)) {
            return Ok(None);
        }
        let (path, profile_id) = intent_location(console, &device)?;
        for intent in intents_for_device(read_intents(&path, &profile_id)?, device.device_id()) {
            let Some(entry) = services.get_mut(&identity(&device, &intent.agent_id)) else { continue };
            if entry.claim_restart(&pin, &intent, Instant::now()) {
                return Ok(Some((intent,pin.generation)));
            }
        }
        Ok(None)
    }

    pub(in crate::console) async fn saved_service_options(
        &self,
        console: &Console,
        agent: &str,
    ) -> Result<Option<ServiceOptions>, RuntimeError> {
        let device = console.authorized_device().await.map_err(device_error)?;
        device.bearer().map_err(|_| RuntimeError::Authorization)?;
        let (path, identity) = intent_location(console, &device)?;
        Ok(options_for_device(
            read_options(
                &path.with_file_name("agent-service-options.json"),
                &identity,
            )?,
            agent,
            device.device_id(),
        ))
    }
    pub(in crate::console) async fn start_agent_service(
        &self,
        console: Console,
        mut config: StartConfig,
    ) -> Result<serde_json::Value, RuntimeError> {
        let _activity = self.tasks.enter().map_err(|_| RuntimeError::Stopped)?;
        let device = console.authorized_device().await.map_err(device_error)?;
        device.bearer().map_err(|_| RuntimeError::Authorization)?;
        let pin = DevicePin::from(&device);
        let key = identity(&device, &config.agent_id);
        let assigned = console
            .owner_api_pinned(
                &pin,
                OwnerOperation::Agent {
                    agent: config.agent_id.clone(),
                },
            )
            .await.map_err(assignment_error);
        if matches!(assigned, Err(RuntimeError::ExecutionDevice)) {
            self.fence_service_recovery(&key, &pin).await;
        }
        let assigned = assigned?;
        if assigned.owner != device.owner_mxid()
            || assigned.value["agent"]["ownerUserId"] != device.user_id()
        {
            return Err(RuntimeError::Authorization);
        }
        if agent_retired(&assigned.value) {
            self.fence_service_recovery(&key, &pin).await;
            // Recovery of an intent saved before the Agent was retired: drop
            // it so the next restart does not ask again.
            let (path, profile_id) = intent_location(&console, &device)?;
            let _ = remove_agent_intents(&path, &profile_id, &config.agent_id);
            return Err(RuntimeError::Execution("agent_retired"));
        }
        if let Err(error) = verify_execution_device(&assigned.value, &config.agent_id, device.device_id()) {
            self.fence_service_recovery(&key, &pin).await;
            return Err(error);
        }
        config.binding_id = ALL_ROOMS.into();
        // Agent-wide starts do not inherit private Room file access. Shared
        // workspace access is separately selected and applies only to
        // runtimes using Hagency's scoped, owner-approved host file tools.
        if config.host_files || (config.shared_workspace && !matches!(runtime::kind(&config.credential_ref), runtime::Kind::Codex | runtime::Kind::Octos)) {
            return Err(RuntimeError::Profile);
        }
        let root = console
            .0
            .server_login
            .state_directory()
            .ok_or(RuntimeError::Profile)?;
        owner_connection(
            &root,
            device.origin(),
            device.issuer(),
            device.subject(),
            device.owner_mxid(),
            &config,
        ).await?;
        config.shared_workspace_pin = if config.shared_workspace { Some(shared_workspace_pin(&config.profile.cwd)?) } else { None };
        let (path, profile_id) = intent_location(&console, &device)?;

        let mut services = self.services.lock().await;
        self.tasks.check_open().map_err(|_| RuntimeError::Stopped)?;
        device.bearer().map_err(|_| RuntimeError::Authorization)?;
        verify_recovery_intent(&console, &device, &config)?;
        if services
            .get(&key)
            .is_some_and(|entry| !entry.task.is_finished() && !*entry.cancel.borrow())
        {
            return Err(RuntimeError::AlreadyActive);
        }
        let intent = RuntimeIntent {
            agent_id: config.agent_id.clone(),
            binding_id: ALL_ROOMS.into(),
            device_id: device.device_id().into(),
            consent_id: config
                .recovery_consent_id
                .clone()
                .unwrap_or(new_consent_id()?),

            effort: config.profile.effort.clone(),
            host_files: false,
            shared_workspace: config.shared_workspace,
            shared_workspace_pin: config.shared_workspace_pin.clone(),
        };
        let restart = if let (Some(_), Some(entry)) = (&config.recovery_consent_id, services.get(&key)) {
            if !entry.recovery_matches(&pin, &intent) {
                return Err(RuntimeError::Stopped);
            }
            entry.restart
        } else {
            ServiceRestart::default()
        };
        if config.recovery_consent_id.is_none() {
            save_options(
                &path.with_file_name("agent-service-options.json"),
                &profile_id,
                ServiceOptions {
                    agent_id: config.agent_id.clone(),
                    device_id: device.device_id().into(),

                    effort: config.profile.effort.clone(),
                },
            )?;
        }
        change_intent_checked(
            &path,
            &profile_id,
            &config.agent_id,
            ALL_ROOMS,
            Some(intent.clone()),
            config.recovery_consent_id.as_deref(),
        )?;
        config.recovery_device_id = None;
        config.recovery_device_generation = None;
        config.recovery_consent_id = None;
        let (cancel, mut receiver) = watch::channel(false);
        let (health, health_receiver) = watch::channel(ServiceHealth {
            phase: "starting",
            ..Default::default()
        });
        let gate = Arc::new(Mutex::new(()));
        let task_gate = gate.clone();
        let manager = self.clone();
        let host = console.clone();
        let task_pin = pin.clone();
        let agent_id = config.agent_id.clone();
        let saved_intent = intent.clone();
        let fenced = Arc::new(AtomicBool::new(false));
        let task_fence = fenced.clone();
        let task = tokio::spawn(async move {
            let mut attempted = BTreeSet::new();
            let mut retries: BTreeMap<String, RetryState> = BTreeMap::new();
            let mut takeover_consumed = false;
            let mut backoff = DiscoveryBackoff::for_service(&intent.agent_id, &intent.device_id);
            let mut quiet_passes = 0u8;
            let mut known_rooms: BTreeSet<String> = BTreeSet::new();
            let mut last_failure: Option<&'static str> = None;
            // Why a pass returned a stop, for the line logged when the service ends.
            let mut stop_reason = "stopped";
            let observed = receiver.clone();
            let reason = loop {
                let result = tokio::select! { biased;
                    _ = canceled(&mut receiver) => break "cancelled",
                    result = async {
                        let _gate = task_gate.lock().await;
                        if *observed.borrow() { stop_reason = "cancelled"; return Err(RuntimeError::Stopped); }
                        if !service_enabled(&path, &profile_id, &intent)? { stop_reason = "service_turned_off"; return Err(RuntimeError::Stopped); }
                        let current = host.authorized_device().await.map_err(device_error)?;
                        current.bearer().map_err(|_| RuntimeError::Authorization)?;
                        // Another sign-in on this device: the service belonged
                        // to the one before it, so it ends.
                        if DevicePin::from(&current) != task_pin { stop_reason = "device_identity_changed"; return Err(RuntimeError::Stopped); }
                        let assigned = host.owner_api_pinned(&task_pin, OwnerOperation::Agent { agent: intent.agent_id.clone() })
                            .await.map_err(assignment_error)?;
                        if agent_retired(&assigned.value) {
                            task_fence.store(true, Ordering::Release);
                            if remove_agent_intents(&path, &profile_id, &intent.agent_id).is_err() {
                                tracing::warn!(stage = "agent_service", agent = %intent.agent_id, "The intent of a retired Agent could not be removed; a restart refuses it");
                            }
                            stop_reason = "agent_retired";
                            return Err(RuntimeError::Stopped);
                        }
                        verify_execution_device(&assigned.value, &intent.agent_id, &intent.device_id)?;
                        let reply = host.owner_api_pinned(&task_pin, OwnerOperation::Bindings { agent: intent.agent_id.clone() })
                            .await.map_err(assignment_error)?;
                        let bindings: Vec<Binding> = serde_json::from_value(reply.value["bindings"].clone()).map_err(|_| RuntimeError::Profile)?;
                        let active = active_binding_ids(&bindings, &intent.agent_id);
                        // Work in progress keeps the next look at 2 seconds
                        // (`serving_delay`): Rooms that changed, a Room starting
                        // or stopping, a retry coming due.
                        let mut busy = active != known_rooms;
                        known_rooms = active.clone();
                        let mut online = BTreeSet::new();
                        // A paused/removed Room must terminate its worker. No local
                        // room intent is allowed to resurrect it on recovery.
                        let snapshot = manager.status(&host, &intent.agent_id).await?;
                        let mut present = BTreeSet::new();
                        for child in snapshot.as_ref().into_iter().flat_map(|status| &status.bindings) {
                            let Some(binding) = child.binding_id.as_ref() else {continue;};
                            present.insert(binding.clone());
                            if !active.contains(binding) {
                                manager.stop(&host, &intent.agent_id, binding).await?;
                                busy = true;
                            } else if child.phase == "stopped" && attempted.remove(binding) {
                                schedule_retry(&mut retries,binding,child.last_error.unwrap_or("room_worker_stopped"),Instant::now());
                            } else if matches!(child.phase, "online_chat_only" | "online") {
                                retries.remove(binding);
                                online.insert(binding.clone());
                            } else if child.phase.starts_with("executing_") {
                                online.insert(binding.clone());
                            }
                        }
                        // A replacement host can omit Rooms from the exited host's entry.
                        retain_attempted_rooms(&mut attempted, &active, &present);
                        retries.retain(|binding,_| active.contains(binding));
                        let soon = Instant::now() + Duration::from_secs(10);
                        busy |= active.iter().any(|binding| !online.contains(binding) && !retries.get(binding).is_some_and(|retry| retry.next > soon));
                        for binding in active {
                            if attempted.contains(&binding) || retries.get(&binding).is_some_and(|retry| retry.next > Instant::now()) { continue; }
                            let mut child = config.clone(); child.binding_id = binding.clone();
                            // Takeover applies only to the initial Agent lease,
                            // and cannot be repeated because a Room was added.
                            if takeover_consumed { child.takeover = Takeover::Never; }
                            // Every start, retries included, runs the coding tool as it
                            // is found now: an update may have moved the file this
                            // service started with, and `start` refuses any other.
                            if let Err(error) = current_program(&mut child.profile, &child.credential_ref).await {
                                let code = failure_code(&Err(error)).unwrap_or("runtime_start_failed");
                                log_room_start_failure(&intent.agent_id,&binding,"resolve_provider_executable",code);
                                schedule_retry(&mut retries,&binding,code,Instant::now());
                                continue;
                            }
                            busy = true;
                            match manager.start(host.clone(), "", child).await {
                                Ok(_) => { attempted.insert(binding); takeover_consumed = true; }
                                Err(RuntimeError::AlreadyActive) => {
                                    // A closing lease/process lock is not an
                                    // already running Room; retry discovery.
                                    if manager.status(&host, &intent.agent_id).await?.is_some_and(|status|
                                        status.phase != "stopped" && status.bindings.iter().any(|child|
                                            child.binding_id.as_deref() == Some(&binding) && child.phase != "stopped")) {
                                        attempted.insert(binding); takeover_consumed = true;
                                    } else {
                                        schedule_retry(&mut retries,&binding,"agent_process_closing",Instant::now());
                                    }
                                }
                                // An Agent process that is still closing (its
                                // lease just lapsed) refuses new rooms with a
                                // stop; only the runtime closing ends the service.
                                Err(RuntimeError::Stopped) if manager.tasks.check_open().is_ok() => {
                                    schedule_retry(&mut retries,&binding,"agent_process_closing",Instant::now());
                                }
                                Err(RuntimeError::Stopped) => { stop_reason = "runtime_closing"; return Err(RuntimeError::Stopped); }
                                // The pass decides: an authorization error is
                                // tried again, another device ends it.
                                Err(error @ (RuntimeError::Authorization | RuntimeError::ExecutionDevice)) => {
                                    let check = startup_check(&error);
                                    let result = Err(error);
                                    log_room_start_failure(&intent.agent_id,&binding,check,failure_code(&result).unwrap_or("runtime_start_failed"));
                                    return result.map(|_| false);
                                }
                                Err(error) => {
                                    let check = startup_check(&error);
                                    let code = failure_code(&Err(error)).unwrap_or("runtime_start_failed");
                                    log_room_start_failure(&intent.agent_id,&binding,check,code);
                                    schedule_retry(&mut retries,&binding,code,Instant::now());
                                }
                            }
                        }
                        health.send_replace(ServiceHealth {phase:if retries.is_empty(){"serving"}else{"retrying"},last_error:None,
                            problems:retries.iter().map(|(binding,retry)|serde_json::json!({"bindingId":binding,"error":retry.error,"retryInSeconds":retry.next.saturating_duration_since(Instant::now()).as_secs()})).collect()});
                        // A retry further away than the slowest look does not
                        // need a look every 2 seconds until then.
                        busy |= retries.values().any(|retry| retry.next <= soon);
                        Ok(busy)
                    } => result
                };
                let busy = matches!(result, Ok(true));
                let result = result.map(|_| ());
                let code = failure_code(&result);
                if result.is_err() {
                    health.send_replace(ServiceHealth {
                        phase: "disconnected",
                        last_error: code,
                        problems: Vec::new(),
                    });
                }
                let delay = match backoff.next_pass(&result) {
                    NextPass::End => break code.unwrap_or(stop_reason),
                    NextPass::After(delay) if result.is_ok() => delay.max(serving_delay(busy, &mut quiet_passes)),
                    NextPass::After(delay) => {
                        quiet_passes = 0;
                        delay
                    }
                };
                // One line when a pass starts failing or fails differently,
                // one when the service is serving again.
                match (code, last_failure) {
                    (Some(code), previous) if previous != Some(code) => tracing::warn!(
                        stage = "agent_service",
                        agent = %intent.agent_id,
                        code,
                        retry_in_s = delay.as_secs(),
                        "Agent service pass failed; it will be retried"
                    ),
                    (None, Some(previous)) if backoff.recovered() => tracing::info!(
                        stage = "agent_service",
                        agent = %intent.agent_id,
                        previous,
                        "Agent service recovered"
                    ),
                    _ => {}
                }
                if code.is_some() || backoff.recovered() {
                    last_failure = code;
                }
                tokio::select! { biased; _ = canceled(&mut receiver) => break "cancelled", _ = tokio::time::sleep(delay) => {} }
            };
            // The owner's own stop or a closing runtime is routine; any other
            // end means this device no longer serves the Agent.
            if service_exit_is_fenced(reason) {
                task_fence.store(true, Ordering::Release);
            }
            if matches!(reason, "cancelled" | "service_turned_off" | "runtime_closing" | "agent_retired") {
                tracing::info!(stage = "agent_service", agent = %intent.agent_id, reason, "Agent service ended");
            } else {
                tracing::warn!(stage = "agent_service", agent = %intent.agent_id, reason, "Agent service ended");
            }
            let mut final_health = health.borrow().clone();
            final_health.phase = "stopped";
            if matches!(reason, "device_identity_changed" | "agent_execution_device_required" | "agent_retired") {
                final_health.last_error = Some(reason);
            }
            health.send_replace(final_health);
            // Account/device revocation also drains children; the journal stays
            // pinned for a later authenticated startup, never a bearer replay.
            let _ = manager
                .cancel_agent_entry(&host, &task_pin, &intent.agent_id)
                .await;
        });
        let task = self.tasks.track(task);
        services.insert(
            key,
            ServiceEntry {
                pin,
                intent: saved_intent,
                gate,
                cancel,
                task,
                health: health_receiver,
                fenced,
                restart,
            },
        );
        drop(services);
        self.agent_service_status(&console, &agent_id).await
    }
    async fn fence_service_recovery(&self, key: &str, pin: &DevicePin) {
        if let Some(entry) = self.services.lock().await.get(key).filter(|entry| &entry.pin == pin) {
            entry.fenced.store(true, Ordering::Release);
        }
    }
    pub(in crate::console) async fn agent_service_status(
        &self,
        console: &Console,
        agent: &str,
    ) -> Result<serde_json::Value, RuntimeError> {
        let device = console.authorized_device().await.map_err(device_error)?;
        device.bearer().map_err(|_| RuntimeError::Authorization)?;
        let pin = DevicePin::from(&device);
        let (path, profile_id) = intent_location(console, &device)?;
        let intent = read_intents(&path, &profile_id)?
            .intents
            .into_iter()
            .find(|intent| {
                intent.agent_id == agent
                    && intent.binding_id == ALL_ROOMS
                    && intent.device_id == device.device_id()
            });
        let options_result = self.saved_service_options(console, agent).await;
        let options_warning = options_result
            .as_ref()
            .err()
            .map(|_| "service_preferences_unavailable");
        let options = options_result.ok().flatten();
        let reply = console
            .owner_api_pinned(
                &pin,
                OwnerOperation::Bindings {
                    agent: agent.into(),
                },
            )
            .await;
        let runtime = self.status(console, agent).await?;
        let services = self.services.lock().await;
        let entry = services.get(&identity(&device, agent));
        let watcher_running =
            entry.is_some_and(|entry| entry.pin == pin && !entry.task.is_finished() && !*entry.cancel.borrow());
        let mut health = entry
            .map(|entry| entry.health.borrow().clone())
            .unwrap_or_default();
        if let Some(intent) = &intent && !watcher_running {
            health.phase = stopped_service_phase(entry, &pin, intent);
            health.last_error.get_or_insert("agent_service_not_running");
        }
        let rooms = match reply {
            Ok(reply) => reply.value["bindings"].clone(),
            Err(error) => {
                let error = owner_error(error);
                if !matches!(health.phase, "enabled_not_running" | "restart_required") || !error.unanswered() {
                    return Err(error);
                }
                serde_json::Value::Null
            }
        };
        let running = runtime.as_ref().is_some_and(|status| {
            status.phase != "stopped"
                && status.bindings.iter().any(|child| {
                    matches!(child.phase, "online_chat_only" | "online") || child.phase.starts_with("executing_")
                })
        });
        let native_tools = runtime.as_ref().is_some_and(|status| status.native_tools);
        Ok(serde_json::json!({"runtime":runtime,"service":{
            "enabled":intent.is_some(),"running":running,"watcherRunning":watcher_running,"warning":options_warning,"phase":health.phase,"lastError":health.last_error,"problems":health.problems,"deviceId":device.device_id(),
            "effort":options.as_ref().map(|value| &value.effort).or_else(||intent.as_ref().map(|value| &value.effort)),
            "rooms":rooms},"nativeTools":native_tools,"strictTokenCap":false}))
    }
    pub(in crate::console) async fn stop_agent_service(
        &self,
        console: &Console,
        agent: &str,
    ) -> Result<Option<&'static str>, RuntimeError> {
        let device = console.authorized_device().await.map_err(device_error)?;
        device.bearer().map_err(|_| RuntimeError::Authorization)?;
        let pin = DevicePin::from(&device);
        let mut services = self.services.lock().await;
        let key = identity(&device, agent);
        if services.get(&key).is_some_and(|entry| entry.pin != pin) {
            return Err(RuntimeError::Authorization);
        }
        let entry = services.remove(&key);
        if let Some(entry) = &entry {
            entry.cancel.send_replace(true);
        }
        let _gate = match &entry {
            Some(entry) => Some(entry.gate.lock().await),
            None => None,
        };
        let (path, profile_id) = intent_location(console, &device)?;
        let preferences = async {
            let options_path = path.with_file_name("agent-service-options.json");
            if options_for_device(
                read_options(&options_path, &profile_id)?,
                agent,
                device.device_id(),
            )
            .is_none()
            {
                let intents = read_intents(&path, &profile_id)?.intents;
                let bindings = console
                    .owner_api_pinned(
                        &pin,
                        OwnerOperation::Bindings {
                            agent: agent.into(),
                        },
                    )
                    .await
                    .ok()
                    .and_then(|reply| {
                        serde_json::from_value::<Vec<Binding>>(reply.value["bindings"].clone()).ok()
                    })
                    .unwrap_or_default();
                let direct = bindings
                    .iter()
                    .find(|binding| {
                        binding.agent_id == agent && binding.scope_kind == "owner_direct"
                    })
                    .map(|binding| binding.id.as_str());
                let candidates: Vec<_> = intents
                    .iter()
                    .filter(|intent| {
                        intent.agent_id == agent && intent.device_id == device.device_id()
                    })
                    .collect();
                let selected = candidates
                    .iter()
                    .copied()
                    .find(|intent| intent.binding_id == ALL_ROOMS)
                    .or_else(|| {
                        candidates
                            .iter()
                            .copied()
                            .find(|intent| Some(intent.binding_id.as_str()) == direct)
                    })
                    .or_else(|| candidates.first().copied());
                if let Some(intent) = selected {
                    save_options(
                        &options_path,
                        &profile_id,
                        ServiceOptions {
                            agent_id: agent.into(),
                            device_id: device.device_id().into(),

                            effort: intent.effort.clone(),
                        },
                    )?;
                }
            }
            Ok::<(), RuntimeError>(())
        }
        .await;
        // Preferences are non-authoritative: corruption or a failed optional
        // write must never prevent Stop from revoking consent/draining workers.
        let consent_result = remove_agent_intents(&path, &profile_id, agent);
        let stop_result = self.cancel_agent_entry(console, &pin, agent).await;
        drop(_gate);
        if let Some(entry) = entry {
            let _ = entry.task.join().await;
            // A failed journal write must not turn an explicit Stop into
            // permission for this daemon to recover the old consent.
            if consent_result.is_err() {
                services.insert(key, entry);
            }
        }
        drop(services);
        consent_result?;
        stop_result?;
        Ok(preferences
            .err()
            .map(|_| "service_preferences_not_preserved"))
    }
    async fn cancel_agent_entry(
        &self,
        console: &Console,
        pin: &DevicePin,
        agent: &str,
    ) -> Result<(), RuntimeError> {
        let device = console.authorized_device().await.map_err(device_error)?;
        if &DevicePin::from(&device) != pin {
            return Err(RuntimeError::Authorization);
        }
        let entries = self.entries.lock().await;
        if entries
            .get(&identity(&device, agent))
            .is_some_and(|entry| &entry.device != pin)
        {
            return Err(RuntimeError::Authorization);
        }
        let key = identity(&device, agent);
        let task = entries.get(&key).map(|entry| {
            entry.cancel.send_replace(true);
            entry.task.clone()
        });
        drop(entries);
        if let Some(task) = task {
            let result = task.join().await;
            let mut entries = self.entries.lock().await;
            if entries
                .get(&key)
                .is_some_and(|entry| entry.task.same(&task))
            {
                entries.remove(&key);
            }
            if result.is_err() {
                return Err(RuntimeError::Stopped);
            }
        }
        Ok(())
    }
    pub(super) async fn drain_services(&self, pin: Option<&DevicePin>) {
        let pending: Vec<_> = self
            .services
            .lock()
            .await
            .iter()
            .filter(|(_, entry)| pin.is_none_or(|pin| pin == &entry.pin))
            .map(|(key, entry)| {
                entry.cancel.send_replace(true);
                (key.clone(), entry.task.clone())
            })
            .collect();
        for (key, task) in pending {
            let _ = task.join().await;
            let mut services = self.services.lock().await;
            if pin.is_none() && services
                .get(&key)
                .is_some_and(|entry| entry.task.same(&task))
            {
                services.remove(&key);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn room_start_diagnostic_includes_agent_binding_check_and_stable_code() {
        #[derive(Clone, Default)]
        struct Log(Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Log {
            fn write(&mut self, bytes:&[u8])->std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self)->std::io::Result<()> {Ok(())}
        }
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move ||writer.clone()).finish();
        let error = runtime_ledger_error("open_agent_runtime_ledger",hagency_agent_local::Error::ForeignDatabase);
        let check = startup_check(&error);
        let code = failure_code(&Err(error)).unwrap();
        tracing::subscriber::with_default(subscriber,||log_room_start_failure("agent-a","binding-a",check,code));
        let output = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        for field in ["stage=\"agent_room_start\"","agent_id=\"agent-a\"","binding_id=\"binding-a\"",
            "check=\"open_or_read_ledger\"","code=\"agent_runtime_ledger_unavailable\""] {
            assert!(output.contains(field), "{output}");
        }
    }
    const CHILD: &str =
        "console::owned_runtime::service::tests::agent_wide_start_accepts_the_owners_claude_connection_child";
    const CHILD_ROOT: &str = "HAGENCY_SERVICE_CONNECTION_TEST_ROOT";
    // Claude's folder and binary come from the environment. Run in a child
    // test process: the suite's own environment and any installed Claude
    // sign-in stay untouched.
    #[test]
    fn agent_wide_start_accepts_the_owners_claude_connection() {
        let temp = hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let home = root.join("home");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir(root.join("work")).unwrap();
        std::fs::write(root.join("claude"), b"").unwrap();
        // Claude Code's launcher points at the installed version, as its own
        // installer and Homebrew set it up.
        #[cfg(unix)]
        let launcher = {
            std::os::unix::fs::symlink(root.join("claude"), root.join("claude-launcher")).unwrap();
            root.join("claude-launcher")
        };
        #[cfg(not(unix))]
        let launcher = root.join("claude");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", CHILD, "--ignored", "--nocapture"])
            .env("HOME", &home)
            .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
            .env("HAGENCY_CLAUDE_BINARY", launcher)
            .env(CHILD_ROOT, &root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    }
    #[test]
    #[ignore = "isolated child of agent_wide_start_accepts_the_owners_claude_connection"]
    fn agent_wide_start_accepts_the_owners_claude_connection_child() {
        use super::super::super::owner_provider::external;
        const ORIGIN: &str = "https://server.example/";
        const ISSUER: &str = "https://server.example/auth/";
        const OWNER: &str = "@alice:example";
        let root = PathBuf::from(std::env::var_os(CHILD_ROOT).unwrap());
        let state = root.join("state");
        let folder = root.join("home/.claude");
        let config = StartConfig {
            agent_id: "agent-a".into(),
            binding_id: ALL_ROOMS.into(),
            profile: Profile {
                executable: root.join("claude"),
                home: root.join("home"),
                codex_home: folder.clone(),
                cwd: root.join("work"),
                model: "haiku".into(),
                effort: "low".into(),
                shared_auth: true,
                web_search: false,
                environment: Default::default(),
            },
            credential_ref: runtime::local_reference(runtime::Kind::Claude, &folder, None),
            takeover: Takeover::Never,
            host_files: false,
            shared_workspace: false,
            shared_workspace_pin: None,
            owner_direct: false,
            recovery_device_id: None,
            recovery_device_generation: None,
            recovery_consent_id: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let check = |config: &StartConfig| {
            runtime.block_on(owner_connection(&state, ORIGIN, ISSUER, "subject", OWNER, config))
        };
        // Auto-discovered by default when the local Claude CLI and folder exist.
        check(&config).unwrap();
        // Explicitly disconnected: refused for this owner without affecting others.
        external::record_disconnection(&state, ORIGIN, ISSUER, "subject", OWNER, runtime::Kind::Claude)
            .unwrap();
        assert!(matches!(check(&config), Err(RuntimeError::Profile)));
        runtime.block_on(owner_connection(&state, ORIGIN, ISSUER, "other", OWNER, &config)).unwrap();
        // Reconnected via "use my local account": allowed again.
        external::record_connection(&state, ORIGIN, ISSUER, "subject", OWNER, runtime::Kind::Claude)
            .unwrap();
        check(&config).unwrap();
        // A profile that names another folder or another binary is not it.
        let mut other = config.clone();
        other.profile.codex_home = root.join("work");
        assert!(matches!(check(&other), Err(RuntimeError::Profile)));
        let mut other = config.clone();
        std::fs::write(root.join("other"), b"").unwrap();
        other.profile.executable = root.join("other");
        assert!(matches!(check(&other), Err(RuntimeError::Executable)));
        // Nor is a Codex reference on Claude's folders.
        let mut other = config.clone();
        other.credential_ref = "codex".into();
        assert!(matches!(check(&other), Err(RuntimeError::Profile)));
        // An update points the launcher at a new version. The program saved
        // when the service started is refused from then on; each retry looks
        // the program up again and starts with the new version.
        #[cfg(unix)]
        {
            std::fs::write(root.join("claude-2"), b"").unwrap();
            std::fs::remove_file(root.join("claude-launcher")).unwrap();
            std::os::unix::fs::symlink(root.join("claude-2"), root.join("claude-launcher")).unwrap();
            assert!(matches!(check(&config), Err(RuntimeError::Executable)));
            let mut retry = config.clone();
            assert_eq!(
                runtime.block_on(current_program(&mut retry.profile, &retry.credential_ref)).unwrap(),
                Some(root.join("claude"))
            );
            assert_eq!(retry.profile.executable, root.join("claude-2"));
            check(&retry).unwrap();
            assert_eq!(runtime.block_on(current_program(&mut retry.profile, &retry.credential_ref)).unwrap(), None);
            // An uninstalled program is retried under its own code.
            std::fs::remove_file(root.join("claude-launcher")).unwrap();
            assert!(matches!(
                runtime.block_on(current_program(&mut retry.profile, &retry.credential_ref)),
                Err(RuntimeError::Execution("claude_binary_unavailable"))
            ));
        }
    }
    #[test]
    fn obsolete_service_preferences_reset_before_current_options_are_saved() {
        let root = hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = root.path().join("agent-service-options.json");
        let old = serde_json::json!({"version":2,"profileIdentity":"owner","options":[{
            "agentId":"old","deviceId":"old-device","effort":"low","reservation":10
        }]});
        hagency_store::private::replace(&path, &serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(read_options(&path, "wrong-owner").is_err());
        assert!(read_options(&path, "owner").unwrap().options.is_empty());
        save_options(&path, "owner", ServiceOptions {
            agent_id: "current".into(), device_id: "device".into(), effort: "high".into(),
        }).unwrap();
        let current = read_options(&path, "owner").unwrap();
        assert_eq!(current.version, RUNTIME_STATE_VERSION);
        assert_eq!(current.options.len(), 1);
        assert_eq!(current.options[0].agent_id, "current");
        assert!(!std::fs::read_to_string(path).unwrap().contains("reservation"));
    }
    #[test]
    fn preferences_are_owner_and_device_scoped_without_execution_consent() {
        let root = hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = root.path().join("agent-service-options.json");
        save_options(
            &path,
            "owner-a",
            ServiceOptions {
                agent_id: "a".into(),
                device_id: "here".into(),

                effort: "high".into(),
            },
        )
        .unwrap();
        assert!(read_options(&path, "owner-b").is_err());
        assert!(
            options_for_device(read_options(&path, "owner-a").unwrap(), "a", "there").is_none()
        );
        assert_eq!(
            options_for_device(read_options(&path, "owner-a").unwrap(), "a", "here")
                .unwrap()
                .effort,
            "high"
        );
        assert!(
            read_intents(&path.with_file_name("runtime-intents.json"), "owner-a")
                .unwrap()
                .intents
                .is_empty()
        );
    }
    #[test]
    fn transient_worker_retries_back_off_without_becoming_permanent() {
        let at = Instant::now();
        let mut retries = BTreeMap::new();
        for _ in 0..20 {
            schedule_retry(&mut retries, "room", "agent_lease_busy", at);
        }
        let retry = retries.get("room").unwrap();
        assert_eq!(retry.next.duration_since(at), Duration::from_secs(60));
        assert_eq!(retry.error, "agent_lease_busy");
        assert!(retry.next <= at + Duration::from_secs(60));
    }
    /// After a sleep the owner's sign-in is renewed again before the device is
    /// authorized, and until then every pass fails with an authorization
    /// error. The service keeps trying, slower each time, and serves again as
    /// soon as a pass succeeds; it used to end at the first such pass.
    #[test]
    fn agent_service_keeps_trying_through_lost_authorization_and_serves_again() {
        let mut backoff = DiscoveryBackoff::default();
        let delays: Vec<_> = (0..8)
            .map(|_| backoff.next_pass(&Err(RuntimeError::Authorization)))
            .collect();
        let seconds = |s| NextPass::After(Duration::from_secs(s));
        assert_eq!(
            delays,
            [2, 4, 8, 16, 32, 55, 55, 55].map(seconds),
            "an authorization error is tried again, never the end"
        );
        assert_eq!(backoff.next_pass(&Ok(())), seconds(55));
        assert_eq!(backoff.next_pass(&Ok(())), seconds(55));
        assert_eq!(backoff.next_pass(&Ok(())), seconds(2));
        assert!(backoff.recovered());
        assert_eq!(
            backoff.next_pass(&Err(RuntimeError::Authorization)),
            seconds(2)
        );
        for transient in [
            RuntimeError::Transport,
            RuntimeError::Profile,
            RuntimeError::LeaseBusy,
            RuntimeError::Provider,
            RuntimeError::Request,
            RuntimeError::Execution("runtime_start_failed"),
        ] {
            let mut backoff = DiscoveryBackoff::default();
            assert_eq!(backoff.next_pass(&Err(transient)), seconds(2));
        }
    }
    #[test]
    fn alternating_storage_outages_keep_the_discovery_backoff() {
        let mut backoff = DiscoveryBackoff { jitter: 123, ..DiscoveryBackoff::default() };
        for expected in [2_123, 4_123, 8_123, 16_123, 32_123, 55_123, 55_123] {
            let delay = NextPass::After(Duration::from_millis(expected));
            assert_eq!(backoff.next_pass(&Err(RuntimeError::StorageUnavailable)), delay);
            assert_eq!(backoff.next_pass(&Ok(())), delay);
            assert!(!backoff.recovered());
        }
    }
    #[test]
    fn discovery_backoff_jitter_spreads_services_within_the_retry_cap() {
        let mut first = DiscoveryBackoff::for_service("a", "device");
        let mut second = DiscoveryBackoff::for_service("b", "device");
        let failure = Err(RuntimeError::StorageUnavailable);
        for _ in 0..6 {
            first.next_pass(&failure);
            second.next_pass(&failure);
        }
        let NextPass::After(a) = first.next_pass(&failure) else { panic!("must retry") };
        let NextPass::After(b) = second.next_pass(&failure) else { panic!("must retry") };
        let range = Duration::from_secs(55)..=Duration::from_secs(60);
        assert!(range.contains(&a) && range.contains(&b));
        assert_ne!(a, b);
    }
    /// A stop (consent gone, runtime closing, another sign-in) and an Agent
    /// moved to another device end the service at once.
    #[test]
    fn agent_service_ends_only_on_a_stop_or_another_device() {
        for end in [RuntimeError::Stopped, RuntimeError::ExecutionDevice] {
            let mut backoff = DiscoveryBackoff { failures: 3, ..DiscoveryBackoff::default() };
            assert_eq!(backoff.next_pass(&Err(end)), NextPass::End);
        }
    }
    /// A service with nothing to do looks less often, up to every 10 seconds;
    /// any work in progress brings it back to every 2 seconds at once.
    #[test]
    fn a_quiet_service_slows_down_and_work_brings_it_back() {
        let mut quiet = 0;
        let quiet_delays: Vec<_> = (0..6)
            .map(|_| serving_delay(false, &mut quiet).as_secs())
            .collect();
        assert_eq!(quiet_delays, [2, 4, 8, 10, 10, 10]);
        assert_eq!(serving_delay(true, &mut quiet), Duration::from_secs(2));
        assert_eq!(quiet, 0, "work in progress starts the slow-down again");
        assert_eq!(serving_delay(false, &mut quiet), Duration::from_secs(2));
        quiet = u8::MAX;
        assert_eq!(serving_delay(false, &mut quiet), Duration::from_secs(10));
    }
    /// Only "retired" is final; a paused, retiring or active Agent, or an answer
    /// without a state, keeps its service.
    #[test]
    fn only_a_retired_agent_ends_its_service() {
        let agent = |state: serde_json::Value| serde_json::json!({ "agent": { "id": "a", "state": state } });
        assert!(agent_retired(&agent("retired".into())));
        for state in ["active", "suspended", "retiring", "provisioning", ""] {
            assert!(!agent_retired(&agent(state.into())), "{state}");
        }
        assert!(!agent_retired(&agent(serde_json::Value::Null)));
        assert!(!agent_retired(&serde_json::json!({})));
    }
    /// The server's 404 for the Agent is final (no longer this owner's
    /// personal Agent); its 401 after a sleep and other refusals are not.
    #[test]
    fn agent_lookup_ends_on_not_found_and_retries_lapsed_authorization() {
        use crate::console::server_login::OwnerError;
        let coded = |status, code: &str| {
            assignment_error(OwnerError {
                status,
                code: code.into(),
            })
        };
        let answer = |status| coded(status, "a_code_of_the_server");
        assert!(matches!(answer(404), RuntimeError::ExecutionDevice));
        for status in [400, 401, 403, 409] {
            assert!(matches!(answer(status), RuntimeError::Authorization));
        }
        for status in [500, 502, 503] {
            assert!(matches!(answer(status), RuntimeError::Transport));
        }
        // An answer with no code of the server's in it decides nothing,
        // whatever its status, as `said()` reads it: not even a 404.
        for status in [401, 403, 404, 409] {
            assert!(matches!(coded(status, "server_request_failed"), RuntimeError::Transport));
        }
        let mut backoff = DiscoveryBackoff::default();
        assert_eq!(backoff.next_pass(&Err(answer(404))), NextPass::End);
        assert_eq!(
            backoff.next_pass(&Err(answer(401))),
            NextPass::After(Duration::from_secs(2))
        );
    }
    #[test]
    fn storage_503_keeps_the_server_code_and_retries_service_discovery() {
        let error = |code: &str| assignment_error(crate::console::server_login::OwnerError {
            status: 503,
            code: code.into(),
        });
        let outage = Err(error(STORAGE_UNAVAILABLE));
        assert_eq!(failure_code(&outage), Some(STORAGE_UNAVAILABLE));
        assert_eq!(failure_code(&Err(error("server_unavailable"))), Some("device_transport_unavailable"));
        let mut backoff = DiscoveryBackoff::default();
        assert_eq!(backoff.next_pass(&outage), NextPass::After(Duration::from_secs(2)));
        for _ in 0..3 {
            assert_eq!(backoff.next_pass(&Ok(())), NextPass::After(Duration::from_secs(2)));
        }
        assert!(backoff.recovered());
    }
    async fn exited_service() -> ServiceEntry {
        let pin = DevicePin {
            origin: "https://server.example/".into(), issuer: "issuer".into(),
            subject: "subject".into(), owner: "@owner:example".into(),
            user: "owner".into(), id: "device".into(), generation: 1,
        };
        let intent = RuntimeIntent {
            agent_id: "agent".into(), binding_id: ALL_ROOMS.into(), device_id: pin.id.clone(),
            consent_id: "f".repeat(64), effort: "low".into(), host_files: false,
            shared_workspace: false, shared_workspace_pin: None,
        };
        let (cancel, _) = watch::channel(false);
        let (_, health) = watch::channel(ServiceHealth::default());
        let task = TaskCustody::default().track(tokio::spawn(async {}));
        task.join().await.unwrap();
        // The custody's own observer joins the task too and may still hold its
        // lock, which `is_finished` reads as running; let it finish first.
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        ServiceEntry {
            pin, intent, gate: Arc::new(Mutex::new(())), cancel, task, health,
            fenced: Arc::default(), restart: ServiceRestart::default(),
        }
    }
    #[test]
    fn service_status_distinguishes_automatic_recovery_from_a_fenced_exit() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let entry = runtime.block_on(exited_service());
        assert_eq!(stopped_service_phase(Some(&entry), &entry.pin, &entry.intent), "enabled_not_running");
        let mut changed = entry.pin.clone();
        changed.generation += 1;
        assert_eq!(stopped_service_phase(Some(&entry), &changed, &entry.intent), "restart_required");
        entry.fenced.store(true, Ordering::Release);
        assert_eq!(stopped_service_phase(Some(&entry), &entry.pin, &entry.intent), "restart_required");
        assert_eq!(stopped_service_phase(None, &entry.pin, &entry.intent), "restart_required");
    }
    #[test]
    fn service_reconciliation_retries_an_unexpected_exit_with_a_bounded_delay() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut entry = runtime.block_on(exited_service());
        let (pin, intent) = (entry.pin.clone(), entry.intent.clone());
        let mut now = Instant::now();
        assert!(!entry.claim_restart(&pin, &intent, now));
        for seconds in [2, 4, 8, 16, 32, 60, 60, 60] {
            now += Duration::from_secs(seconds);
            assert!(!entry.claim_restart(&pin, &intent, now - Duration::from_millis(1)));
            assert!(entry.claim_restart(&pin, &intent, now));
            assert!(!entry.claim_restart(&pin, &intent, now));
        }
    }
    #[test]
    fn service_reconciliation_refuses_stopped_retired_and_replaced_watches() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut entry = runtime.block_on(exited_service());
        let (pin, intent) = (entry.pin.clone(), entry.intent.clone());
        let now = Instant::now();
        entry.restart.next = Some(now);
        let mut replaced = intent.clone();
        replaced.consent_id = "0".repeat(64);
        assert!(!entry.claim_restart(&pin, &replaced, now));
        let mut next_device = pin.clone();
        next_device.generation += 1;
        assert!(!entry.claim_restart(&next_device, &intent, now));
        entry.cancel_now();
        // The persisted intent can still be present when Stop hits ENOSPC.
        assert!(!entry.claim_restart(&pin, &intent, now));
        let mut retired = runtime.block_on(exited_service());
        retired.restart.next = Some(now);
        retired.fenced.store(service_exit_is_fenced("agent_retired"), Ordering::Release);
        assert!(!retired.claim_restart(&pin, &intent, now));
    }
    #[test]
    fn service_reconciliation_backs_off_on_disk_full_without_losing_its_code() {
        let io = std::io::Error::from(std::io::ErrorKind::StorageFull);
        let error = runtime_store_error("write_runtime_intents", hagency_store::Error::Io(io));
        assert_eq!(failure_code(&Err(error)), Some("agent_local_io_unavailable"));
        let sqlite = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(13), None);
        let failure = Err(runtime_ledger_error("agent_ledger", hagency_agent_local::Error::Sql(sqlite)));
        assert_eq!(failure_code(&failure), Some("agent_local_io_unavailable"));
        let now = Instant::now();
        let mut restart = ServiceRestart::default();
        assert!(!restart.due(now));
        assert!(restart.due(now + Duration::from_secs(2)));
        assert!(restart.due(now + Duration::from_secs(6)));
    }
    #[test]
    fn service_reconciliation_exposes_a_room_worker_that_exited_without_status() {
        let (status, observed) = watch::channel(RuntimeStatus::new("agent", "online_chat_only", None));
        drop(BindingExit(status.clone()));
        assert_eq!(observed.borrow().phase, "stopped");
        assert_eq!(observed.borrow().last_error, Some("agent_worker_exited"));
        status.send_replace(RuntimeStatus::new("agent", "stopped", Some("agent_local_io_unavailable")));
        drop(BindingExit(status));
        assert_eq!(observed.borrow().last_error, Some("agent_local_io_unavailable"));
    }
    #[test]
    fn discovery_excludes_paused_and_foreign_rooms_and_discovers_new_rooms() {
        let binding = |id: &str, agent: &str, state: &str| Binding {
            id: id.into(),
            agent_id: agent.into(),
            room_id: format!("!{id}:example.test"),
            state: state.into(),
            scope_kind: String::new(),
        };
        let mut rooms = vec![
            binding("private", "a", "active"),
            binding("paused", "a", "suspended"),
            binding("foreign", "b", "active"),
        ];
        assert_eq!(
            active_binding_ids(&rooms, "a"),
            BTreeSet::from(["private".into()])
        );
        rooms.push(binding("new", "a", "active"));
        assert_eq!(
            active_binding_ids(&rooms, "a"),
            BTreeSet::from(["private".into(), "new".into()])
        );
    }
    #[test]
    fn attempted_rooms_missing_from_a_replacement_host_are_eligible_again() {
        let mut attempted = BTreeSet::from(["lost".into(),"online".into(),"paused".into()]);
        let active = BTreeSet::from(["lost".into(),"online".into(),"new".into()]);
        let present = BTreeSet::from(["online".into(),"paused".into()]);
        retain_attempted_rooms(&mut attempted,&active,&present);
        assert_eq!(attempted,BTreeSet::from(["online".into()]));
        retain_attempted_rooms(&mut attempted,&active,&BTreeSet::new());
        assert!(attempted.is_empty());
    }
    #[test]
    fn stop_removes_all_room_recovery_and_invalidates_watcher_consent() {
        let root = hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = root.path().join("runtime-intents.json");
        let intended = |agent: &str, binding: &str| RuntimeIntent {
            agent_id: agent.into(),
            binding_id: binding.into(),
            device_id: "device".into(),
            consent_id: "a".repeat(64),

            effort: "low".into(),
            host_files: false,
            shared_workspace: false,
            shared_workspace_pin: None,
        };
        let global = intended("a", ALL_ROOMS);
        for intent in [
            global.clone(),
            intended("a", "room"),
            intended("b", "other"),
        ] {
            change_intent(
                &path,
                "owner",
                &intent.agent_id,
                &intent.binding_id,
                Some(intent.clone()),
            )
            .unwrap();
        }
        assert!(service_enabled(&path, "owner", &global).unwrap());
        remove_agent_intents(&path, "owner", "a").unwrap();
        assert!(!service_enabled(&path, "owner", &global).unwrap());
        assert_eq!(read_intents(&path, "owner").unwrap().intents.len(), 1);
        assert!(
            change_intent_checked(
                &path,
                "owner",
                "a",
                ALL_ROOMS,
                Some(global.clone()),
                Some(&global.consent_id)
            )
            .is_err()
        );
    }
    #[test]
    fn global_recovery_supersedes_room_snapshots_only_on_its_device() {
        let intended = |binding: &str, device: &str| RuntimeIntent {
            agent_id: "a".into(),
            binding_id: binding.into(),
            device_id: device.into(),
            consent_id: "a".repeat(64),

            effort: "low".into(),
            host_files: false,
            shared_workspace: false,
            shared_workspace_pin: None,
        };
        let values = RuntimeIntents {
            version: RUNTIME_STATE_VERSION,
            profile_identity: "owner".into(),
            intents: vec![
                intended(ALL_ROOMS, "here"),
                intended("room", "here"),
                intended("other", "there"),
            ],
        };
        let found = intents_for_device(values, "here");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].binding_id, ALL_ROOMS);
    }
}

#[cfg(test)]
mod configuration_busy_tests {
    use super::*;
    #[tokio::test]
    async fn model_conflict_is_agent_scoped_while_provider_conflict_is_owner_scoped() {
        let (device, _) = super::super::super::server_login::fixture_device(
            "http://127.0.0.1/",
            "subject",
            "@owner:test",
        );
        let manager = OwnedRuntime::default();
        let (cancel, mut receiver) = watch::channel(false);
        let task = tokio::spawn(async move {
            let _ = receiver.changed().await;
        });
        let (_sender, health) = watch::channel(ServiceHealth::default());
        manager.services.lock().await.insert(
            identity(&device, "agent_y"),
            ServiceEntry {
                pin: DevicePin::from(&device),
                intent: RuntimeIntent {
                    agent_id: "agent_y".into(),
                    binding_id: ALL_ROOMS.into(),
                    device_id: device.device_id().into(),
                    consent_id: "a".repeat(64),
                    effort: "low".into(),
                    host_files: false,
                    shared_workspace: false,
                    shared_workspace_pin: None,
                },
                gate: Arc::new(Mutex::new(())),
                cancel,
                task: manager.tasks.track(task),
                health,
                fenced: Arc::default(),
                restart: ServiceRestart::default(),
            },
        );
        assert!(
            !manager.agent_busy(&device, "agent_x").await,
            "an active sibling Agent must not block this Agent's saved model"
        );
        assert!(
            manager.agent_busy(&device, "agent_y").await,
            "target Agent's captured profile must be fenced"
        );
        assert!(
            manager.profile_busy(&device).await,
            "owner provider association remains blocked by any active Agent"
        );
        manager.stop_all().await;
        assert!(!manager.agent_busy(&device, "agent_y").await);
        assert!(!manager.profile_busy(&device).await);
    }
}
