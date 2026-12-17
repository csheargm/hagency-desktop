//! Native management reuses the current SDK OAuth identity. The SDK alone owns
//! OAuth login, refresh and logout; the owner engine never starts another login.
use super::model::{BindingAction, Command, LocalAction, ProviderAction};
use ::hagency::native_owner::{MatrixAccessToken, MatrixTokenSource, NativeError, NativeOwner};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, Weak},
};

fn matching_binding_recovery(command: &Command, saved: &Value) -> Option<Command> {
    let Command::BindAgent { agent_id, input } = command else {return None;};
    let mut matches = saved["commands"].as_array()?.iter().filter(|record|
        record["operation"] == "agent.bind" && record["agentId"] == *agent_id
        && record["input"]["projectId"] == input["projectId"]
        && record["input"]["roomId"] == input["roomId"]
        && matches!(record["state"].as_str(), Some("unknown" | "pending")));
    let id = matches.next()?["id"].as_str()?.to_owned();
    if matches.next().is_some() {return None;}
    Some(Command::ResumeAgentCommand { id })
}

/// A reserved puppet name selects the binding protocol, never authority. The
/// owner's server roster must still identify the exact Agent before any write.
pub(crate) fn is_agent_invitation(user: &matrix_sdk::ruma::UserId) -> bool {
    user.localpart().starts_with("_hagency_agt_")
}

/// The owner's own Agent whose account is `user`, from a roster of the Agents
/// the owner may place in rooms (`RoomAgents`, or a Room's Agent context).
fn invited_agent<'a>(roster: &'a Value, user: &str) -> Result<&'a Value, String> {
    let agents = roster["agents"].as_array().ok_or("invalid_server_response")?;
    let agent = agents.iter().find(|a| a["puppetMxid"] == user).ok_or("agent_owner_binding_required")?;
    if !matches!(agent["state"].as_str(), Some("active" | "creating" | "suspended")) {
        return Err("agent_retired".into());
    }
    Ok(agent)
}
fn invited_agent_command(context: &Value, room: &str, user: &str) -> Result<Command, String> {
    if context["roomId"] != room {return Err("invalid_server_response".into());}
    let project = context["projectId"].as_str().filter(|id| !id.is_empty()).ok_or("invalid_server_response")?;
    let agent = invited_agent(context, user)?;
    let id = agent["id"].as_str().filter(|id| !id.is_empty()).ok_or("invalid_server_response")?;
    Ok(Command::BindAgent {agent_id:id.into(), input:serde_json::json!({
        "projectId":project,"roomId":room,"idempotencyKey":uuid::Uuid::new_v4().to_string()
    })})
}

/// The pool Agents of an owner that are in a room. `placeable` lists the Agents the owner may
/// place in rooms, the personal ones among them; a pool Agent keeps no binding of the
/// personal kind, so it is in the room when its account is one of the `joined` members.
fn pool_agents_in_room(personal: &Value, placeable: &Value, joined: &std::collections::HashSet<String>) -> Vec<Value> {
    let personal: std::collections::HashSet<&str> =
        personal.as_array().into_iter().flatten().filter_map(|agent| agent["id"].as_str()).collect();
    placeable.as_array().into_iter().flatten()
        .filter(|agent| agent["id"].as_str().is_some_and(|id| !id.is_empty() && !personal.contains(id)))
        .filter(|agent| agent["puppetMxid"].as_str().is_some_and(|puppet| joined.contains(puppet)))
        .map(|agent| serde_json::json!({"agentId":agent["id"],"displayName":agent["displayName"],"pool":true}))
        .collect()
}

fn invited_agent_joined(value: &Value, agent: &str, room: &str) -> Result<bool, String> {
    let binding = &value["creation"]["binding"];
    if binding["roomId"] != room || binding["agentId"] != agent {
        return Err("invalid_server_response".into());
    }
    match value["commandState"].as_str() {
        Some("active") if binding["state"] == "active" => Ok(true),
        Some("pending") => Ok(false),
        Some("suspended") => Err("agent_binding_suspended".into()),
        _ => Err("invalid_server_response".into()),
    }
}

/// A UI waiting deadline may detach only these reads. The request itself must
/// keep running: even a first read bootstraps owner authorization and a device.
/// Never extend this list to actions that create, resume, save or run anything.
pub(super) fn management_read(command: &Command) -> bool {
    matches!(command,
        Command::Projects | Command::ProjectRooms {..} | Command::SpaceCandidates {..}
        | Command::RoomRoster {..} | Command::Agents | Command::RoomAgents | Command::Bindings {..}
        | Command::Devices | Command::LocalApprovals | Command::AgentDetails {..} | Command::AgentConfigurationStatus {..}
        | Command::AgentOwnerDirectStatus {..} | Command::ScopeServiceState {..}
        | Command::LoginStatus | Command::AgentCommands | Command::Creations | Command::Creation {..}
        | Command::Binding {action: BindingAction::Status, ..}
        | Command::Provider {action: ProviderAction::Status | ProviderAction::Models}
        | Command::RuntimeProvider {action: ProviderAction::Status | ProviderAction::Models, ..}
        | Command::Local {action: LocalAction::AgentModel | LocalAction::AgentPolicy
            | LocalAction::Policy | LocalAction::Runtime
            | LocalAction::AgentServiceStatus | LocalAction::Approvals | LocalAction::IssueWatch, input: None, ..}
    )
}

/// The Matrix SDK owns OAuth rotation and persistence. This helper never reads
/// a refresh token, and checks the caller's identity boundary on both sides.
pub(crate) async fn refresh_sdk_oauth(
    client: &matrix_sdk::Client,
    live_check: impl Fn() -> Result<(), NativeError> + Send + Sync,
) -> Result<(), NativeError> {
    live_check()?;
    tokio::time::timeout(std::time::Duration::from_secs(8), client.oauth().refresh_access_token())
        .await
        .map_err(|_| source_error("matrix_authorization_unavailable"))?
        .map_err(|error| {
            let code = crate::session_auth::refresh_failure_code(&error);
            makepad_widgets::warning!("Matrix OAuth refresh failed: {code}");
            source_error(code)
        })?;
    makepad_widgets::log!("Matrix OAuth refresh completed");
    live_check()?;
    Ok(())
}

/// Only engine-defined static codes may enter startup diagnostics. Neither a
/// provider response nor arbitrary source error text is logged.
fn recovery_error_code(code: &str) -> &'static str {
    match code {
        "runtime_profile_unavailable" => "runtime_profile_unavailable",
        "runtime_stopped" => "runtime_stopped",
        "agent_runtime_already_active" => "agent_runtime_already_active",
        "agent_execution_device_required" => "agent_execution_device_required",
        "ledger_recovery_required" => "ledger_recovery_required",
        "owner_authorization_required" => "owner_authorization_required",
        "owner_scope_required" => "owner_scope_required",
        "sign_in_required" => "sign_in_required",
        "invalid_arguments" => "invalid_arguments",
        "invalid_server_response" => "invalid_server_response",
        "invalid_runtime_start" => "invalid_runtime_start",
        "codex_strict_quota_unavailable" => "codex_strict_quota_unavailable",
        "provider_profile_mismatch" => "provider_profile_mismatch",
        "provider_authorization_lost" => "provider_authorization_lost",
        "provider_unavailable" => "provider_unavailable",
        "local_state_unavailable" => "local_state_unavailable",
        "device_transport_unavailable" => "device_transport_unavailable",
        "storage_unavailable" => "storage_unavailable",
        "agent_local_io_unavailable" => "agent_local_io_unavailable",
        "agent_runtime_ledger_unavailable" => "agent_runtime_ledger_unavailable",
        "agent_runtime_model_profile_changed" => "agent_runtime_model_profile_changed",
        "agent_runtime_executable_changed" => "agent_runtime_executable_changed",
        "agent_runtime_intent_busy" => "agent_runtime_intent_busy",
        "matrix_account_changed" => "matrix_account_changed",
        "matrix_authorization_unavailable" => "matrix_authorization_unavailable",
        "authorization_time_window_unavailable" => "authorization_time_window_unavailable",
        "matrix_authorization_required" => "matrix_authorization_required",
        "matrix_oauth_sign_in_required" => "matrix_oauth_sign_in_required",
        "runtime_recovery_state_unavailable" => "runtime_recovery_state_unavailable",
        "server_unavailable" => "server_unavailable",
        _ => "runtime_recovery_unrecognized_error",
    }
}
fn log_runtime_recovery(result: Result<Value, NativeError>) {
    match result {
        Ok(value) => {
            if let Some(items)=value["recoveries"].as_array() {
                makepad_widgets::log!("Agent startup recovery: {} eligible bindings",items.len());
                for (index,item) in items.iter().enumerate() {
                    if item["restored"]==false {
                        let code=recovery_error_code(item["error"].as_str().unwrap_or(""));
                        makepad_widgets::warning!("Agent startup recovery item {index} failed: {code}");
                    } else {
                        makepad_widgets::log!("Agent startup recovery item {index}: start accepted; readiness not yet confirmed");
                    }
                }
            }
        }
        Err(error) => {
            let code=recovery_error_code(&error.code);
            makepad_widgets::warning!("Agent startup recovery unavailable: {code}");
        }
    }
}

type WhoamiOutcome = Result<(String, String), (u16, String)>;
struct WhoamiInflight {
    id: u64,
    client_revision: u64,
    token_snapshot: Option<String>,
    rx: tokio::sync::watch::Receiver<Option<WhoamiOutcome>>,
}

struct SdkTokens(Weak<Inner>);
fn source_error(code: &str) -> NativeError {
    NativeError {
        status: if code == "matrix_authorization_unavailable" {503} else {401},
        code: code.into(),
    }
}
/// The code for a failed Matrix proof, and whether to send it again. Only a request
/// that never got an HTTP response is sent again: the SDK client already retries
/// server errors (5xx) inside the request, but not network failures.
fn matrix_probe_failure(error: &matrix_sdk::HttpError) -> (&'static str, bool) {
    if crate::session_auth::http_requires_login(error) {
        return ("matrix_authorization_required", false);
    }
    match error {
        matrix_sdk::HttpError::Cached(error) => matrix_probe_failure(error),
        matrix_sdk::HttpError::Reqwest(error)
            if !error.is_builder() && error.status().is_none() =>
        {
            ("matrix_authorization_unavailable", true)
        }
        _ => ("matrix_authorization_unavailable", false),
    }
}
/// Only a Matrix token failure ends the session. Any other refusal, including a
/// 401/403 without a token error, keeps the login.
fn matrix_proof_ends_session(error: &NativeError) -> bool {
    error.code == "matrix_authorization_required"
}

/// Runs one Matrix proof by `deadline`, at most three times. Each attempt may use
/// all the time that is left: the SDK refreshes an expired OAuth token inside the
/// same request, and cancelling it there can lose a refresh token the server has
/// already rotated, which then reads as a sign-in failure.
async fn retry_matrix_probe<T, E, F: std::future::Future<Output = Result<T, E>>>(
    deadline: tokio::time::Instant,
    check: impl Fn() -> Result<(), NativeError>,
    mut probe: impl FnMut() -> F,
    classify: impl Fn(&E) -> (&'static str, bool),
) -> Result<T, NativeError> {
    use tokio::time::{Duration, Instant, sleep, timeout_at};
    let mut pauses = [300, 800].into_iter().map(Duration::from_millis);
    loop {
        check()?;
        if Instant::now() >= deadline {
            break;
        }
        let result = timeout_at(deadline, probe()).await;
        check()?;
        let Ok(result) = result else { break };
        match result {
            Ok(value) => return Ok(value),
            Err(error) => {
                let (code, retry) = classify(&error);
                if !retry {
                    return Err(source_error(code));
                }
            }
        }
        let Some(pause) = pauses.next() else { break };
        if Instant::now() + pause >= deadline {
            break;
        }
        sleep(pause).await;
    }
    Err(source_error("matrix_authorization_unavailable"))
}

fn matrix_proof_deadline() -> tokio::time::Instant {
    tokio::time::Instant::now() + std::time::Duration::from_secs(8)
}
impl MatrixTokenSource for SdkTokens {
    fn permits_explicit_reenrollment(&self) -> bool {
        self.0.upgrade().is_some_and(|inner| {
            inner.explicit_reenrollment.load(std::sync::atomic::Ordering::Acquire)
                && Service(inner).check().is_ok()
        })
    }
    fn consume_explicit_reenrollment(&self) -> bool {
        self.0.upgrade().is_some_and(|inner| {
            let service = Service(inner);
            service.check().is_ok()
                && service.0.explicit_reenrollment.swap(false, std::sync::atomic::Ordering::AcqRel)
                && service.check().is_ok()
        })
    }
    fn access_token(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<MatrixAccessToken, NativeError>> + Send + '_>,
    > {
        Box::pin(async move {
            let service = Service(
                self.0
                    .upgrade()
                    .ok_or_else(|| source_error("matrix_account_changed"))?,
            );
            service.check().map_err(|e| source_error(&e))?;
            let client = crate::sliding_sync::get_client()
                .ok_or_else(|| source_error("matrix_sign_in_required"))?;
            let oauth = client.oauth();
            if oauth.client_id().is_none() {
                return Err(source_error("matrix_oauth_sign_in_required"));
            }
            let (leader_tx, leader_id) = loop {
                service.check().map_err(|e|source_error(&e))?;
                let token_snapshot = client.access_token();
                let mut rx = {
                    let mut slot = service
                        .0
                        .token_whoami_inflight
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(active) = slot.as_ref()
                        && active.client_revision == service.0.client_revision
                        && active.token_snapshot == token_snapshot
                    {
                        active.rx.clone()
                    } else {
                        let id = service
                            .0
                            .token_whoami_seq
                            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                            + 1;
                        let (tx, rx) = tokio::sync::watch::channel(None);
                        *slot = Some(WhoamiInflight {
                            id,
                            client_revision: service.0.client_revision,
                            token_snapshot: token_snapshot.clone(),
                            rx,
                        });
                        break (tx, id);
                    }
                };
                loop {
                    if let Some(outcome) = rx.borrow().clone() {
                        service.check().map_err(|e| source_error(&e))?;
                        return match outcome {
                            Ok((access_token, client_id)) => {
                                let live_client = crate::sliding_sync::get_client()
                                    .ok_or_else(|| source_error("matrix_sign_in_required"))?;
                                if live_client.access_token().as_deref() != Some(access_token.as_str()) {
                                    return Err(source_error("matrix_account_changed"));
                                }
                                Ok(MatrixAccessToken {
                                    access_token,
                                    client_id,
                                })
                            }
                            Err((status, code)) => Err(NativeError { status, code }),
                        };
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
                // The next waiter joins or leads one new proof after cancellation.
            };
            struct WhoamiGuard<'a> {
                service: &'a Service,
                id: u64,
                done: bool,
            }
            impl Drop for WhoamiGuard<'_> {
                fn drop(&mut self) {
                    if !self.done {
                        let mut slot = self
                            .service
                            .0
                            .token_whoami_inflight
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if slot.as_ref().is_some_and(|active| active.id == self.id) {
                            *slot = None;
                        }
                    }
                }
            }
            let mut guard = WhoamiGuard {
                service: &service,
                id: leader_id,
                done: false,
            };
            // This actual SDK request refreshes expired OAuth credentials. Do not
            // call the owner service here: its session lock may be awaiting us.
            let outcome: WhoamiOutcome = async {
                use matrix_sdk::authentication::oauth::error::OAuthDiscoveryError;
                // Metadata and whoami each keep their own budget, as before the retry.
                let check = || service.check().map_err(|e|source_error(&e));
                let metadata = retry_matrix_probe(matrix_proof_deadline(),check,||oauth.cached_server_metadata(),|error| match error {
                    OAuthDiscoveryError::Http(error) => matrix_probe_failure(error),
                    _ => ("matrix_authorization_unavailable",false),
                }).await?;
                if metadata.issuer.as_str() != format!("{}auth/", service.0.origin) {
                    return Err(source_error("unsupported_hagency_issuer"));
                }
                let identity = retry_matrix_probe(matrix_proof_deadline(),check,||client.whoami(),matrix_probe_failure).await?;
                service.check().map_err(|e| source_error(&e))?;
                if identity.user_id.as_str() != service.0.owner
                    || identity.device_id.as_deref() != client.device_id()
                {
                    return Err(source_error("matrix_account_mismatch"));
                }
                let access_token = client
                    .access_token()
                    .ok_or_else(|| source_error("matrix_authorization_required"))?;
                let client_id = oauth
                    .client_id()
                    .ok_or_else(|| source_error("matrix_oauth_sign_in_required"))?
                    .as_str()
                    .into();
                Ok((access_token, client_id))
            }
            .await
            .map_err(|e| (e.status, e.code));
            guard.done = true;
            {
                let mut slot = service
                    .0
                    .token_whoami_inflight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if slot.as_ref().is_some_and(|active| active.id == leader_id) {
                    *slot = None;
                }
            }
            if outcome.is_ok()
                && let Ok(mut checked) = service.0.matrix_checked.try_lock()
            {
                *checked = Some(std::time::Instant::now());
            }
            let _ = leader_tx.send(Some(outcome.clone()));
            match outcome {
                Ok((access_token, client_id)) => Ok(MatrixAccessToken {
                    access_token,
                    client_id,
                }),
                Err((status, code)) => Err(NativeError { status, code }),
            }
        })
    }
    fn refresh_access_token(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<MatrixAccessToken, NativeError>> + Send + '_>> {
        Box::pin(async move {
            let service = Service(self.0.upgrade().ok_or_else(|| source_error("matrix_account_changed"))?);
            service.check().map_err(|e| source_error(&e))?;
            let client = crate::sliding_sync::get_client().ok_or_else(|| source_error("matrix_sign_in_required"))?;
            if client.oauth().client_id().is_none() {
                return Err(source_error("matrix_oauth_sign_in_required"));
            }
            *service
                .0
                .token_whoami_inflight
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            refresh_sdk_oauth(&client, || service.check().map_err(|e| source_error(&e))).await?;
            *service
                .0
                .token_whoami_inflight
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            // Fresh SDK whoami and issuer/device checks prove the rotated token.
            // A late account transition cannot authorize its old snapshot.
            self.access_token().await
        })
    }

}

static CURRENT: LazyLock<Mutex<Option<Service>>> = LazyLock::new(|| Mutex::new(None));
static PROCESS_CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
mod lifecycle;
mod polling;
mod daemon_bridge;
pub use daemon_bridge::LocalAgentHost;
mod signin;
mod adoption;
mod allocation_worker;
#[cfg(feature = "shared-execution")]
mod shared_worker;
#[cfg(feature = "shared-successors")]
pub(crate) mod shared_successors;
#[cfg(feature = "shared-intake")]
mod shared_intake;
#[cfg(feature="shared-budget-execution")]
mod shared_budget;

struct Inner {
    admission_poll: polling::PollSlot<Option<(std::time::Instant, bool)>>,
    approvals_poll: polling::PollSlot<()>,
    encrypted_approvals: Option<::hagency::encrypted_approvals::Inbox>,
    shared_approvals_unconfigured: std::sync::atomic::AtomicBool,
    origin: String,
    owner: String,
    epoch: u64,
    client_revision: u64,
    // A completed OAuth sign-in permits one native registration. Restoring an
    // active native session also discards it; it cannot authorize a later revoke.
    explicit_reenrollment: std::sync::atomic::AtomicBool,
    /// The registry and daemon home that decide who executes this owner.
    locations: crate::hagency::hosting::Locations,
    /// The account's one owner root on this computer (ADR-192). An error is
    /// reported by the operations that need the root, not by Matrix-only ones.
    state: Result<PathBuf, String>,
    native: tokio::sync::Mutex<Option<NativeOwner>>,
    remote: Mutex<Option<Arc<::hagency::daemon::bridge::ControllerClient>>>,
    // Separate from the async initialization/cleanup lock: account transitions
    // must revoke queued ledger work before awaiting SDK or native shutdown.
    native_retirement: Mutex<Option<NativeOwner>>,
    current_initialization: Mutex<Option<::hagency::native_owner::CurrentProfileSelection>>,
    setup_pending: std::sync::atomic::AtomicBool,
    activation: tokio::sync::Mutex<adoption::ActivationTask>,
    allocations: allocation_worker::Worker,
    #[cfg(feature = "shared-execution")]
    shared: shared_worker::Worker,
    retired: std::sync::atomic::AtomicBool,
    logout_requested: std::sync::atomic::AtomicBool,
    matrix_checked: tokio::sync::Mutex<Option<std::time::Instant>>,
    token_whoami_inflight: Mutex<Option<WhoamiInflight>>,
    token_whoami_seq: std::sync::atomic::AtomicU64,
}
#[derive(Clone)]
pub struct Service(Arc<Inner>);
impl Service {
    /// The account's one owner root on this computer (ADR-192): see
    /// [`crate::hagency::hosting::sign_in_root`].
    fn state_for(locations: &crate::hagency::hosting::Locations, origin: &str, owner: &str) -> Result<PathBuf, String> {
        crate::hagency::hosting::sign_in_root(locations, crate::app_data_dir(), origin, owner)
    }
    /// The owner root, for operations that open or revoke it in this process.
    fn root(&self) -> Result<&std::path::Path, String> {
        self.0.state.as_deref().map_err(Clone::clone)
    }
    pub fn for_current() -> Result<Self, String> {
        if PROCESS_CLOSING.load(std::sync::atomic::Ordering::Acquire)
            || crate::logout::logout_state_machine::is_logout_in_progress()
            || crate::sliding_sync::token_expired()
            || crate::account_session::is_closing()
        {
            return Err("matrix_account_changing".into());
        }
        let epoch = crate::account_session::epoch();
        let client_revision = crate::sliding_sync::client_revision();
        let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
        let owner = client
            .user_id()
            .ok_or("matrix_sign_in_required")?
            .to_string();
        let origin = client.homeserver().to_string();
        if epoch != crate::account_session::epoch() || crate::sliding_sync::account_changing() {
            return Err("matrix_account_changing".into());
        }
        let mut current = CURRENT.lock().map_err(|_| "native_owner_unavailable")?;
        if epoch != crate::account_session::epoch()
            || PROCESS_CLOSING.load(std::sync::atomic::Ordering::Acquire)
            || client_revision != crate::sliding_sync::client_revision()
            || crate::sliding_sync::account_changing()
            || crate::sliding_sync::token_expired()
            || crate::logout::logout_state_machine::is_logout_in_progress()
            || crate::account_session::is_closing()
        {
            return Err("matrix_account_changing".into());
        }
        if let Some(service) = current.as_ref()
            && service.0.origin == origin
            && service.0.owner == owner
            && service.0.epoch == epoch
            && service.0.client_revision == client_revision
            && !service.0.retired.load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(service.clone());
        }
        if let Some(old) = current.take() {
            old.retire();
            crate::sliding_sync::backend_runtime().spawn(async move {
                if old.suspend().await.is_err() {
                    makepad_widgets::warning!("Previous native owner drain requires recovery");
                }
            });
        }
        let locations = crate::hagency::hosting::Locations::system()?;
        let state = Self::state_for(&locations, &origin, &owner);
        if let Err(code) = &state {
            makepad_widgets::warning!("Owner root unavailable: {code}");
        }
        let service = Self(Arc::new(Inner {
            admission_poll: Default::default(),
            approvals_poll: Default::default(),
            encrypted_approvals: Some(::hagency::encrypted_approvals::Inbox::attach(&client)),
            shared_approvals_unconfigured: Default::default(),
            origin,
            owner,
            epoch,
            client_revision,
            explicit_reenrollment: std::sync::atomic::AtomicBool::new(
                signin::consume(&client, epoch, client_revision),
            ),
            locations,
            state,
            native: tokio::sync::Mutex::new(None),
            remote: Mutex::new(None),
            native_retirement: Mutex::new(None),
            current_initialization: Mutex::new(None),
            setup_pending: std::sync::atomic::AtomicBool::new(false),
            activation: Default::default(),
            allocations: Default::default(),
            #[cfg(feature = "shared-execution")]
            shared: Default::default(),
            retired: std::sync::atomic::AtomicBool::new(false),
            logout_requested: std::sync::atomic::AtomicBool::new(false),
            matrix_checked: tokio::sync::Mutex::new(None),
            token_whoami_inflight: Mutex::new(None),
            token_whoami_seq: std::sync::atomic::AtomicU64::new(0),
        }));
        *current = Some(service.clone());
        service.watch_daemon_assignment();
        let startup = service.clone();
        crate::sliding_sync::backend_runtime().spawn(async move {
            let _ = startup.execute(Command::LoginStatus).await;
        });
        Ok(service)
    }
    /// Request pin includes SDK replacement even for the same Matrix account.
    /// The engine independently pins issuer/subject in every ledger/provider path.
    pub fn identity(&self) -> String {
        serde_json::to_string(&(self.0.epoch, self.0.client_revision, &self.0.origin, &self.0.owner)).unwrap_or_default()
    }
    fn check(&self) -> Result<(), String> {
        if PROCESS_CLOSING.load(std::sync::atomic::Ordering::Acquire)
            || self.0.retired.load(std::sync::atomic::Ordering::Acquire)
            || self.0.epoch != crate::account_session::epoch()
            || self.0.client_revision != crate::sliding_sync::client_revision()
            || crate::sliding_sync::account_changing()
            || crate::sliding_sync::token_expired()
            || crate::logout::logout_state_machine::is_logout_in_progress()
            || crate::account_session::is_closing()
        {
            return Err("matrix_account_changed".into());
        }
        let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
        if self.0.client_revision != crate::sliding_sync::client_revision()
            || client.homeserver().as_str() != self.0.origin
            || client
                .user_id()
                .is_none_or(|id| id.as_str() != self.0.owner)
        {
            return Err("matrix_account_changed".into());
        }
        Ok(())
    }
    async fn verify_matrix(&self, fresh: bool) -> Result<(), String> {
        self.check()?;
        let mut checked = self.0.matrix_checked.lock().await;
        self.check()?;
        if !fresh && checked.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(30)) {
            return Ok(());
        }
        let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
        let response = retry_matrix_probe(matrix_proof_deadline(), ||self.check().map_err(|e|source_error(&e)),
            ||client.whoami(),matrix_probe_failure).await;
        self.check()?;
        match response {
            Ok(identity) if identity.user_id.as_str() == self.0.owner => {
                *checked = Some(std::time::Instant::now());
                Ok(())
            }
            Ok(_) => {
                drop(checked);
                self.shutdown().await;
                Err("matrix_account_mismatch".into())
            }
            Err(error) => {
                *checked = None;
                if matrix_proof_ends_session(&error) {
                    drop(checked);
                    self.shutdown().await;
                }
                Err(error.code)
            }
        }
    }
    /// Reads the selected Space/Room through this exact SDK account. Never
    /// joins a Room or grants access based on parent Space membership.
    pub async fn room_members(&self, room_id: String, space: bool) -> Result<Value, String> {
        self.verify_matrix(false).await?;
        let id = matrix_sdk::ruma::OwnedRoomId::try_from(room_id.as_str())
            .map_err(|_| "invalid_room_id")?;
        let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
        // Pin the captured SDK client itself: account switching may happen
        // between verification and acquisition of the global client.
        if client.homeserver().as_str() != self.0.origin
            || client.user_id().is_none_or(|id| id.as_str() != self.0.owner)
        {
            return Err("matrix_account_changed".into());
        }
        self.check()?;
        let room = client.get_room(&id).ok_or("room_join_required")?;
        if room.state() != matrix_sdk::RoomState::Joined {
            return Err("room_join_required".into());
        }
        if room.is_space() != space {
            return Err("room_kind_mismatch".into());
        }
        let members = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            room.members(matrix_sdk::RoomMemberships::JOIN | matrix_sdk::RoomMemberships::INVITE),
        )
        .await
        .map_err(|_| "members_unavailable")?
        .map_err(|_| "members_unavailable")?;
        self.check()?;
        if room.state() != matrix_sdk::RoomState::Joined {
            return Err("room_join_required".into());
        }
        let can_invite = members.iter().any(|m| {
            m.user_id().as_str() == self.0.owner
                && m.membership() == &matrix_sdk::ruma::events::room::member::MembershipState::Join
                && m.can_invite()
        });
        let mut members = members.iter().map(|m| {
            let power = match m.power_level() {
                matrix_sdk::ruma::events::room::power_levels::UserPowerLevel::Int(v) => v.to_string(),
                _ => "Creator".into(),
            };
            serde_json::json!({"userId":m.user_id().as_str(),"name":m.display_name().unwrap_or(m.user_id().as_str()),
                "membership":m.membership().as_str(),"role":format!("{:?}",m.suggested_role_for_power_level()),"power":power})
        }).collect::<Vec<_>>();
        members.sort_by_key(|m| {
            (
                m["name"].as_str().unwrap_or("").to_lowercase(),
                m["userId"].as_str().unwrap_or("").to_owned(),
            )
        });
        self.check()?;
        Ok(
            serde_json::json!({"roomId":room_id,"space":space,"canInvite":can_invite,"members":members}),
        )
    }
    /// Resolve only an existing, visible Project/Room association. This never
    /// adopts a Matrix Room and never substitutes an SDK invite for a binding.
    pub async fn agents_for_registered_room(&self, room_id: &str) -> Result<Value, String> {
        self.check()?;
        let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
        let room = client.get_room(matrix_sdk::ruma::RoomId::parse(room_id).map_err(|_| "invalid_room_id")?.as_ref()).ok_or("room_join_required")?;
        if room.state() != matrix_sdk::RoomState::Joined { return Err("room_join_required".into()); }
        let result = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            let roster = self.execute(Command::RoomAgents).await?;
            let projects = self.execute(Command::Projects).await?;
            let projects = projects["projects"].as_array().ok_or("room_discovery_unavailable")?;
            if projects.len() > 128 { return Err("room_discovery_incomplete".into()); }
            for project in projects {
                let Some(id) = project["id"].as_str() else {continue;};
                let rooms = self.execute(Command::ProjectRooms {project_id:id.into()}).await?;
                if rooms["rooms"].as_array().is_some_and(|rooms| rooms.iter().any(|room| room["roomId"] == room_id && room["active"] == true)) {
                    self.check()?;
                    return Ok(serde_json::json!({"roomId":room_id,"projectId":id,"agents":roster["agents"]}));
                }
            }
            Err("room_project_registration_required".into())
        }).await.map_err(|_| "room_discovery_unavailable")?;
        self.check()?;
        result
    }
    /// Read this owner's Agents in the Room without adopting or starting any: the personal
    /// ones bound to it with their service, and the pool Agents that are members of it.
    pub async fn room_agent_services(&self, room_id: &str) -> Result<Value, String> {
        self.check()?;
        let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
        let room = client.get_room(matrix_sdk::ruma::RoomId::parse(room_id).map_err(|_| "invalid_room_id")?.as_ref()).ok_or("room_join_required")?;
        if room.state() != matrix_sdk::RoomState::Joined {return Err("room_join_required".into());}
        let result = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            let roster = self.execute(Command::Agents).await?;
            let devices = self.execute(Command::Devices).await?;
            let agents = roster["agents"].as_array().ok_or("room_discovery_unavailable")?;
            if agents.len() > 128 {return Err("room_discovery_incomplete".into());}
            let mut services = Vec::new();
            for agent in agents {
                if agent["state"] != "active" {continue;}
                let Some(id) = agent["id"].as_str() else {continue;};
                let bindings = self.execute(Command::Bindings {agent_id:id.into()}).await?;
                let Some(binding) = bindings["bindings"].as_array().and_then(|rows| rows.iter().find(|b|b["roomId"] == room_id && matches!(b["state"].as_str(),Some("active"|"pending"|"suspended")))) else {continue;};
                let Some(binding_id) = binding["id"].as_str() else {continue;};
                let here = agent["executionDeviceId"].as_str().is_some_and(|device| devices["currentDeviceId"].as_str() == Some(device));
                let runtime = if here {
                    self.execute(Command::Local {agent_id:id.into(),action:LocalAction::AgentServiceStatus,input:None,binding_id:None,requester:None}).await
                } else {Ok(Value::Null)};
                services.push(serde_json::json!({"agentId":id,"bindingId":binding_id,"bindingState":binding["state"],"ownerServicePaused":binding["ownerServicePaused"],"service":runtime.as_ref().ok().and_then(|v|v.get("service")),"displayName":agent["displayName"],"thisDevice":here,"runtime":runtime.as_ref().ok().and_then(|v|v.get("runtime")),"statusAvailable":runtime.is_ok()}));
            }
            let placeable = self.execute(Command::RoomAgents).await?;
            let joined = room.members_no_sync(matrix_sdk::RoomMemberships::JOIN).await.map_err(|_| "room_discovery_unavailable")?
                .iter().map(|member| member.user_id().to_string()).collect();
            services.extend(pool_agents_in_room(&roster["agents"], &placeable["agents"], &joined));
            Ok(serde_json::json!({"roomId":room_id,"services":services}))
        }).await.map_err(|_|"room_discovery_unavailable")?;
        self.check()?;
        result
    }
    pub async fn execute(&self, command: Command) -> Result<Value, String> {
        self.check()?;
        if matches!(command, Command::BeginLogin) {
            return Err("matrix_oauth_sign_in_required".into());
        }
        // Logout may always stop this pinned owner even when Matrix is offline.
        if !matches!(command, Command::Logout) {
            self.verify_matrix(false).await?;
        }
        let result = if let Some(remote) = self.remote_client().await? {
            if matches!(command, Command::Logout) { remote.sign_out().await.map(|_| Value::Null) }
            else if matches!(command, Command::AgentCommands) {
                let policy_saves = remote.pending_agent_policy_saves();
                match remote.execute(command).await {
                    Ok(mut value) => {
                        if let (Some(commands), Ok(mut pending)) = (value["commands"].as_array_mut(), policy_saves) {
                            commands.append(&mut pending);
                        }
                        Ok(value)
                    }
                    Err(_) if policy_saves.as_ref().is_ok_and(|pending| !pending.is_empty()) => {
                        policy_saves.map(|commands|serde_json::json!({"commands":commands,"policyRecoveryOnly":true}))
                    }
                    Err(error) => Err(error),
                }
            } else {
                let save_policy = matches!(&command, Command::Local {action:LocalAction::SaveAgentPolicy,..})
                    || matches!(&command,Command::AgentConfiguration {command,..}
                        if matches!(command.as_ref(),Command::Local {action:LocalAction::SaveAgentPolicy,..}));
                remote.execute(command).await.map_err(|error| {
                    if save_policy && matches!(error.code.as_str(),"daemon_command_pending"|"daemon_command_recovery_required"|"daemon_command_receipt_expired"|"configuration_outcome_unknown") {
                        NativeError {status:error.status,code:"agent_policy_recovery_required".into()}
                    } else {error}
                })
            }
        } else {
            self.native_owner().await?.execute(command).await
        }.map_err(|e| e.code);
        if let Err(e) = self.check() {
            if self.suspend().await.is_err() {
                return Err("native_owner_drain_required".into());
            }
            return Err(e);
        }
        result
    }
    /// A picker retry recovers the exact saved intent, including after reopening
    /// the panel. Pending joins are checked for a bounded period; mutation
    /// futures are never cancelled by the UI's waiting deadline.
    pub async fn bind_agent_to_room(&self, mut command: Command) -> Result<Value, String> {
        let original = command.clone();
        let mut result = self.execute(command.clone()).await;
        if result.as_ref().err().is_some_and(|e| e == "agent_command_recovery_required") {
            let saved = self.execute(Command::AgentCommands).await?;
            command = matching_binding_recovery(&original, &saved)
                .ok_or("agent_command_recovery_required")?;
            result = self.execute(command.clone()).await;
        }
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        while result.as_ref().is_ok_and(|value| value["commandState"] == "pending")
            && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            self.check()?;
            result = self.execute(command.clone()).await;
        }
        result
    }
    /// Human-invitation entry points use the same durable Agent binding as the
    /// dedicated picker. A Matrix puppet invite alone cannot authorize service.
    pub(crate) async fn invite_agent_to_room(&self, room: &str, user: &str) -> Result<bool, String> {
        // Only the owner's own Agent: checked before the Room is registered for
        // it, so inviting someone else's `_hagency_agt_*` account changes nothing.
        invited_agent(&self.execute(Command::RoomAgents).await?, user)?;
        let context = crate::home::room_registration::agents_for_room(self, room).await?;
        let command = invited_agent_command(&context, room, user)?;
        let Command::BindAgent {agent_id, ..} = &command else {unreachable!()};
        let agent = agent_id.clone();
        let value = self.bind_agent_to_room(command).await?;
        self.check()?;
        invited_agent_joined(&value, &agent, room)
    }
    async fn native_owner(&self) -> Result<NativeOwner, String> {
        // On macOS only the owner daemon executes (ADR-192). An account the
        // daemon does not host (another account is hosted, or hosting is not
        // set up) still opens its own root here for management requests such
        // as permission and Agent requests, but restores no runtime and starts
        // no pool worker. Once the daemon hosts it, `remote_client` retires
        // this owner before attaching.
        let (native, management_only) = {
            let mut native = self.0.native.lock().await;
            // Recheck after waiting: a completed daemon handoff must not be
            // followed by a caller reopening the old in-process owner.
            let management_only = self.local_management_only()?;
            self.check()?;
            self.drain_setup_owner(&mut native).await?;
            if native.is_none() {
                self.cleanup_unpublished_native_owner().await?;
                self.check()?;
                let selected = self.load_current_initialization().await?;
                let opened = if let Some(selection) = &selected {
                    selection.open_with_matrix_guarded(
                        self.root()?, &self.0.origin, &self.0.owner,
                        Arc::new(SdkTokens(Arc::downgrade(&self.0))),
                        |owner| self.register_native_owner(owner).map_err(|code| source_error(&code)),
                    ).await
                } else {
                    self.open_current_owner().await
                };
                let owner = match opened {
                    Ok(owner) => owner,
                    Err(error) => {
                        self.cleanup_unpublished_native_owner().await?;
                        let code = recovery_error_code(&error.code);
                        makepad_widgets::warning!("Native owner initialization failed: {code}");
                        return Err(error.code);
                    }
                };
                if let Err(error) = self.check() {
                    self.close_native_owner(&owner).await?;
                    return Err(error);
                }
                // Saved explicit consent is not authority: restoration invokes
                // every fresh device/binding/provider/history startup gate.
                // A failure leaves intent for review, never a blind takeover.
                if !management_only {
                    log_runtime_recovery(owner.restore_runtime_intents().await);
                }
                if let Err(error) = self.check() {
                    self.close_native_owner(&owner).await?;
                    return Err(error);
                }
                #[cfg(feature = "onboarding-test-support")]
                if selected.is_none() && std::env::args_os().any(|arg|arg=="--hagency-seed-empty-personal-fixture") {
                    if let Err(error)=owner.seed_empty_personal_activation_fixture().await {
                        self.close_native_owner(&owner).await?;return Err(error.code);
                    }
                }
                if !management_only {
                    let weak = Arc::downgrade(&self.0);
                    let supervised = owner.clone();
                    crate::account_session::spawn(async move {
                        supervised.watch_runtime_recovery(Arc::new(move ||weak.upgrade().is_some_and(|inner| {
                            let service = Service(inner);
                            service.check().is_ok() && service.local_management_only().ok()==Some(false)
                        }))).await;
                    });
                }
                *native = Some(owner);
            }
            (native.as_ref().unwrap().clone(), management_only)
        };
        if !management_only {
            self.start_allocation_worker(&native).await;
            #[cfg(feature = "shared-execution")]
            self.start_shared_worker(&native).await;
        }
        Ok(native)
    }
    async fn open_current_owner(&self) -> Result<NativeOwner, NativeError> {
        let root = self.root().map_err(|code| NativeError { status: 409, code })?;
        NativeOwner::open_with_matrix_guarded(
            root, &self.0.origin, &self.0.owner,
            Arc::new(SdkTokens(Arc::downgrade(&self.0))),
            |owner| self.register_native_owner(owner).map_err(|code| source_error(&code)),
        ).await
    }
    /// The admission requests that wait for this account's decision, for the app-wide reminder:
    /// the server's page of them, or null when this account is not its server's administrator.
    pub async fn admission_requests(&self) -> Result<Value, String> {
        use ::hagency::native_owner::{ManagementCommand, ManagementPackage, ManagementPermission};
        let mut poll = self.0.admission_poll.request().await;
        let manager = poll.manager(self, || ManagementPackage {
            digest: blake3::hash(b"hagency-native-admission-reminder-v1").to_hex().to_string(),
            instance: 1,
            account_epoch: 1,
            permissions: vec![ManagementPermission::ReadConnections, ManagementPermission::ReadInbox],
        }).await?;
        let can_admit = match *poll.state {
            Some((checked, allowed)) if checked.elapsed() < super::pending_admissions::CAPABILITY_TTL => allowed,
            _ => {
                let session = manager.central(ManagementCommand::Session {}).await;
                self.check()?;
                let allowed = session.map_err(|e| e.code)?["canAdmitResources"] == true;
                *poll.state = Some((std::time::Instant::now(), allowed));
                allowed
            }
        };
        let result = if can_admit {
            manager.central(ManagementCommand::Inbox {
                after: None,
                needs_my_action: true,
                include_projects: false,
                include_allocations: false,
            }).await.map_err(|e| e.code)
        } else {
            Ok(Value::Null)
        };
        self.check()?;
        let result = result?;
        poll.complete(&manager)?;
        Ok(result)
    }
    /// The tool requests of this owner's local Agents that wait for an answer,
    /// for the app-wide reminder. Only an owner that already runs is asked
    /// (the daemon that hosts this account, or this app's own owner): the
    /// reminder never starts one. `None` when nothing runs here.
    pub async fn local_approvals(&self) -> Result<Option<Value>, String> {
        self.check()?;
        use crate::hagency::hosting::Execution;
        let running = match self.execution()? {
            Execution::Daemon { .. } => true,
            // Busy opening or closing: asked again on the next round.
            Execution::InProcess => match self.0.native.try_lock() {
                Ok(native) => native.is_some(),
                Err(_) => return Err("native_owner_busy".into()),
            },
            Execution::Setup(_) => false,
        };
        if !running {
            return Ok(None);
        }
        self.execute(Command::LocalApprovals).await.map(Some)
    }
    pub async fn shared_permissions(&self, command: ::hagency::native_owner::ManagementCommand) -> Result<Value,String> {
        self.shared_permissions_detailed(command).await.map_err(|error|error.code)
    }
    pub(crate) async fn shared_permissions_with(&self, manager:Arc<::hagency::daemon::bridge::ManagementClient>, command: ::hagency::native_owner::ManagementCommand) -> Result<Value,String> {
        self.shared_permissions_with_detailed(manager,command).await.map_err(|error|error.code)
    }
    pub(crate) fn shared_approvals_unconfigured(&self) -> bool {
        self.0
            .shared_approvals_unconfigured
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Share a server configuration failure across room and app-wide polling for
    /// this session. An explicit status refresh can observe configuration changes.
    pub(crate) async fn read_shared_approvals(
        &self,
        room_id: Option<String>,
        execution_thread: Option<String>,
        room_allowance_after: Option<String>,
        manual: bool,
    ) -> Result<Value, super::permission_failure::PermissionFailure> {
        use super::permission_failure::MANAGEMENT_NOT_CONFIGURED;
        self.check()?;
        if !manual && self.shared_approvals_unconfigured() {
            return Err(MANAGEMENT_NOT_CONFIGURED.into());
        }
        let result = self
            .shared_permissions_detailed(
                ::hagency::native_owner::ManagementCommand::SharedApprovals {
                    room_id,
                    execution_thread,
                    room_allowance_after,
                },
            )
            .await?;
        if manual && result["approvals"].is_array() {
            self.0
                .shared_approvals_unconfigured
                .store(false, std::sync::atomic::Ordering::Release);
        }
        Ok(result)
    }

    /// Tells the server that the user's message `event_id` of `room_id` was
    /// sent again to `agents` as `copy_event_id` (`sent_again_links`).
    pub(crate) async fn record_sent_again(
        &self,
        room_id: String,
        event_id: String,
        copy_event_id: String,
        agents: Vec<String>,
    ) -> Result<Value, super::permission_failure::PermissionFailure> {
        self.shared_permissions_detailed(::hagency::native_owner::ManagementCommand::SharedSentAgain {
            room_id,
            event_id,
            copy_event_id,
            agents,
        })
        .await
    }

    pub(crate) async fn shared_permissions_detailed(&self, command: ::hagency::native_owner::ManagementCommand) -> Result<Value,super::permission_failure::PermissionFailure> {
        use ::hagency::native_owner::{ManagementCommand,ManagementPackage,ManagementPermission};
        if !matches!(&command,ManagementCommand::SharedApprovals{..}|ManagementCommand::SharedApprovalDecide{..}|ManagementCommand::SharedSentAgain{..}) {return Err("invalid_permission_command".into());}
        let package = || ManagementPackage {
            digest: blake3::hash(b"hagency-native-chat-permissions-v1").to_hex().to_string(),
            instance: 1,
            account_epoch: 1,
            permissions: vec![ManagementPermission::ReadAgentWork, ManagementPermission::DecideAgentRequests],
        };
        let result = async {
            if matches!(command, ManagementCommand::SharedApprovals { .. }) {
                let mut poll = self.0.approvals_poll.request().await;
                let manager = poll.manager(self, package).await?;
                let value = self.shared_permissions_with_detailed(manager.clone(), command).await;
                self.check()?;
                let value = value?;
                poll.complete(&manager)?;
                Ok(value)
            } else {
                // A decision has independent cancellation and never waits for a background read.
                struct Retire(Arc<::hagency::daemon::bridge::ManagementClient>);
                impl Drop for Retire { fn drop(&mut self) { self.0.retire(); } }
                let manager = Retire(self.management(package()).await?);
                self.shared_permissions_with_detailed(manager.0.clone(), command).await
            }
        }.await;
        if result.as_ref().is_err_and(|error| error.code == super::permission_failure::MANAGEMENT_NOT_CONFIGURED) {
            self.0
                .shared_approvals_unconfigured
                .store(true, std::sync::atomic::Ordering::Release);
        }
        result
    }
    async fn shared_permissions_with_detailed(&self,manager:Arc<::hagency::daemon::bridge::ManagementClient>,command: ::hagency::native_owner::ManagementCommand)->Result<Value,super::permission_failure::PermissionFailure> {
        use ::hagency::native_owner::ManagementCommand;
        self.check()?;
        if !matches!(&command,ManagementCommand::SharedApprovals{..}|ManagementCommand::SharedApprovalDecide{..}|ManagementCommand::SharedSentAgain{..}) {return Err("invalid_permission_command".into());}
        if let ManagementCommand::SharedApprovalDecide{id,digest,decision}=&command {
            let row=match manager.central(ManagementCommand::SharedApprovalGet{id:id.clone()}).await {
                Ok(row)=>row,
                // Older servers have only plaintext approvals.
                Err(e) if e.status==404=>{let result=manager.central(command).await.map_err(super::permission_failure::PermissionFailure::from)?;self.check()?;return Ok(result);},
                Err(e)=>return Err(e.into()),
            };
            self.check()?;
            if row["approval"]["id"]!=*id || row["digest"]!=*digest {return Err("permission_request_changed".into());}
            if row["approval"]["request"].get("encrypted").is_some() {
                if row["canDecide"]!=true || self.0.encrypted_approvals.as_ref().ok_or("encrypted_approval_unavailable")?.details(&row).map_err(str::to_owned)?.is_none(){return Err("encrypted_approval_details_pending".into());}
                let client=crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
                // Keep the SDK crypto future out of every mini-app host request's
                // inline state, including requests that never send a decision.
                tokio::time::timeout(std::time::Duration::from_secs(15),Box::pin(::hagency::encrypted_approvals::send_decision(&client,&row,decision))).await.map_err(|_|"encrypted_approval_delivery_pending")?.map_err(str::to_owned)?;
                self.check()?;
            }
        }
        let mut result=manager.central(command).await.map_err(super::permission_failure::PermissionFailure::from)?;self.check()?;
        if let Some(rows)=result.get_mut("approvals").and_then(Value::as_array_mut) {
            for row in rows {
                if row["approval"]["request"].get("encrypted").is_none(){continue;}
                let details=self.0.encrypted_approvals.as_ref().ok_or("encrypted_approval_unavailable")?.details(row).map_err(str::to_owned)?;
                row["encryptedPending"]=Value::Bool(details.is_none());
                if let Some(details)=details {row["approval"]["request"]=details;}else{row["canDecide"]=Value::Bool(false);}
            }
        }
        Ok(result)
    }
    pub async fn management(&self, package: ::hagency::native_owner::ManagementPackage) -> Result<Arc<::hagency::daemon::bridge::ManagementClient>, String> {
        self.management_scoped(package,None).await
    }
    pub async fn management_until(&self,package: ::hagency::native_owner::ManagementPackage,until:std::time::Instant)->Result<Arc<::hagency::daemon::bridge::ManagementClient>,String>{self.management_scoped(package,Some(until)).await}
    async fn management_scoped(&self,mut package: ::hagency::native_owner::ManagementPackage,until:Option<std::time::Instant>)->Result<Arc<::hagency::daemon::bridge::ManagementClient>,String>{
        self.check()?;
        self.verify_matrix(false).await?;
        package.account_epoch = self.0.epoch.checked_add(1).ok_or("matrix_account_changed")?;
        let management = if let Some(remote) = self.remote_client().await? {
            match until {Some(until)=>remote.management_until(package,until).await,None=>remote.management(package).await}.map_err(|e|e.code)?
        } else {
            let native=self.native_owner().await?.management(package).await.map_err(|e|e.code)?;
            if let Some(until)=until {native.restrict_to_deadline(until).map_err(|e|e.code)?;}
            ::hagency::daemon::bridge::ManagementClient::local(native)
        };
        if let Err(error) = self.check() {
            management.retire();
            return Err(error);
        }
        Ok(management)
    }
    // Caller holds the async native initialization lock with its slot empty.
    async fn cleanup_unpublished_native_owner(&self) -> Result<(), String> {
        let registered = self.0.native_retirement.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Some(owner) = registered {
            // Keep the registered handle until cleanup completes: cancellation
            // during shutdown must leave it available to the next retry.
            self.close_native_owner(&owner).await?;
            self.0.native_retirement.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        }
        Ok(())
    }
    fn register_native_owner(&self, owner: &NativeOwner) -> Result<(), String> {
        // Invoked before Matrix authorization starts background workers. A
        // late initializer becomes visible to retire(), or fences itself.
        let mut handle = self.0.native_retirement.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.0.retired.load(std::sync::atomic::Ordering::Acquire) {
            owner.retire();
            if self.0.logout_requested.load(std::sync::atomic::Ordering::Acquire) {
                owner.retire_and_revoke_resumption().map_err(|e| e.code)?;
            }
            return Err("matrix_account_changed".into());
        }
        *handle = Some(owner.clone());
        Ok(())
    }
    fn retire_poll_clients(&self) {
        self.0.admission_poll.retire();
        self.0.approvals_poll.retire();
    }
    fn retire(&self) {
        if let Some(remote) = self.0.remote.lock().unwrap_or_else(|p| p.into_inner()).as_ref() { remote.retire(); }
        self.0
            .retired
            .store(true, std::sync::atomic::Ordering::Release);
        self.retire_poll_clients();
        self.0.allocations.retire();
        #[cfg(feature = "shared-execution")]
        self.0.shared.retire();
        let handle = self.0.native_retirement.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(native) = handle.as_ref() {
            native.retire();
        }
    }
    /// Revoke the current native owner before any account-transition await.
    /// Already queued SQLite work observes the same irreversible native fence.
    pub fn retire_current() {
        let service = CURRENT.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Some(service) = service {
            service.retire();
        }
    }
}

#[cfg(test)]
pub(crate) mod retirement_tests;

#[cfg(test)]
mod tests {
    use super::*;
    fn matrix_probe_api_error(
        status: u16,
        kind: matrix_sdk::ruma::api::error::ErrorKind,
    ) -> matrix_sdk::HttpError {
        use matrix_sdk::ruma::api::error::{ErrorBody, StandardErrorBody};
        matrix_probe_response_error(
            status,
            ErrorBody::Standard(StandardErrorBody::new(kind, "fixture".into())),
        )
    }
    /// A request to a port that was just released gets no HTTP response at all.
    async fn matrix_probe_transport_error() -> matrix_sdk::HttpError {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let error = matrix_sdk::reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://127.0.0.1:{port}/"))
            .send()
            .await
            .unwrap_err();
        assert!(!error.is_builder() && error.status().is_none(), "{error}");
        matrix_sdk::HttpError::Reqwest(error)
    }
    fn matrix_probe_response_error(
        status: u16,
        body: matrix_sdk::ruma::api::error::ErrorBody,
    ) -> matrix_sdk::HttpError {
        use matrix_sdk::ruma::api::{
            client::uiaa::UiaaResponse,
            error::{Error, FromHttpResponseError},
        };
        matrix_sdk::HttpError::Api(Box::new(FromHttpResponseError::Server(
            UiaaResponse::MatrixError(Error::new(
                matrix_sdk::reqwest::StatusCode::from_u16(status).unwrap(),
                body,
            )),
        )))
    }
    #[tokio::test]
    async fn management_whoami_retries_only_requests_that_got_no_response() {
        let mut attempts = 0;
        let value = retry_matrix_probe(
            matrix_proof_deadline(),
            || Ok(()),
            || {
                attempts += 1;
                let first = attempts == 1;
                async move {
                    if first {
                        Err(matrix_probe_transport_error().await)
                    } else {
                        Ok("owner")
                    }
                }
            },
            matrix_probe_failure,
        )
        .await
        .unwrap();
        assert_eq!((value, attempts), ("owner", 2));

        let mut attempts = 0;
        let offline = retry_matrix_probe(
            matrix_proof_deadline(),
            || Ok(()),
            || {
                attempts += 1;
                async { Err::<(), _>(matrix_probe_transport_error().await) }
            },
            matrix_probe_failure,
        )
        .await;
        assert_eq!(
            (offline.unwrap_err().code.as_str(), attempts),
            ("matrix_authorization_unavailable", 3)
        );

        use matrix_sdk::ruma::api::error::{ErrorKind, UnknownTokenErrorData};
        // The SDK retries 5xx itself; a 401/403 is an answer, never asked again.
        for (status, kind, code) in [
            (503, ErrorKind::Unknown, "matrix_authorization_unavailable"),
            (
                403,
                ErrorKind::Forbidden,
                "matrix_authorization_unavailable",
            ),
            (401, ErrorKind::Unknown, "matrix_authorization_unavailable"),
            (
                401,
                ErrorKind::UnknownToken(UnknownTokenErrorData::new()),
                "matrix_authorization_required",
            ),
            (
                401,
                ErrorKind::MissingToken,
                "matrix_authorization_required",
            ),
        ] {
            let mut attempts = 0;
            let result = retry_matrix_probe(
                matrix_proof_deadline(),
                || Ok(()),
                || {
                    attempts += 1;
                    std::future::ready(Err::<(), _>(matrix_probe_api_error(status, kind.clone())))
                },
                matrix_probe_failure,
            )
            .await;
            assert_eq!(
                (result.unwrap_err().code.as_str(), attempts),
                (code, 1),
                "{status} {kind:?}"
            );
        }
    }
    /// `verify_matrix` shuts the session down exactly when `matrix_proof_ends_session`.
    #[tokio::test]
    async fn a_forbidden_proof_keeps_the_session_and_an_unknown_token_ends_it() {
        use matrix_sdk::ruma::api::error::{ErrorKind, UnknownTokenErrorData};
        for (status, kind, ends) in [
            (403, ErrorKind::Forbidden, false),
            (
                401,
                ErrorKind::UnknownToken(UnknownTokenErrorData::new()),
                true,
            ),
        ] {
            let error = retry_matrix_probe(
                matrix_proof_deadline(),
                || Ok(()),
                || std::future::ready(Err::<(), _>(matrix_probe_api_error(status, kind.clone()))),
                matrix_probe_failure,
            )
            .await
            .unwrap_err();
            assert_eq!(matrix_proof_ends_session(&error), ends, "{status} {kind:?}");
        }
        let offline = retry_matrix_probe(
            tokio::time::Instant::now(),
            || Ok(()),
            || std::future::ready(Ok::<_, matrix_sdk::HttpError>(())),
            matrix_probe_failure,
        )
        .await
        .unwrap_err();
        assert!(!matrix_proof_ends_session(&offline));
    }
    #[test]
    fn management_rejection_preserves_login_without_a_matrix_token_failure() {
        use matrix_sdk::ruma::api::error::{ErrorBody,ErrorKind,StandardErrorBody};
        assert_eq!(matrix_probe_failure(&matrix_probe_api_error(403,ErrorKind::Forbidden)),("matrix_authorization_unavailable",false));
        for status in [401,403] {
            let html = ErrorBody::NotJson {bytes:"<html>Denied</html>".into(),
                deserialization_error:Arc::new(serde_json::from_str::<Value>("<html>Denied</html>").unwrap_err())};
            assert_eq!(matrix_probe_failure(&matrix_probe_response_error(status,html)),("matrix_authorization_unavailable",false));
        }
        let missing = ErrorBody::Standard(StandardErrorBody::new(ErrorKind::MissingToken,"fixture".into()));
        assert_eq!(matrix_probe_failure(&matrix_probe_response_error(401,missing)),("matrix_authorization_required",false));
    }
    #[tokio::test]
    async fn management_proof_cannot_outlive_its_deadline_or_account() {
        let mut attempts = 0;
        let expired = retry_matrix_probe(tokio::time::Instant::now(),||Ok(()),|| {
            attempts += 1;
            std::future::ready(Ok::<_,matrix_sdk::HttpError>(()))
        },matrix_probe_failure).await;
        assert_eq!((expired.unwrap_err().code.as_str(),attempts),("matrix_authorization_unavailable",0));
        let current = std::sync::atomic::AtomicBool::new(true);
        let switched = retry_matrix_probe(matrix_proof_deadline(),|| {
            if current.load(std::sync::atomic::Ordering::Acquire) {Ok(())} else {Err(source_error("matrix_account_changed"))}
        },|| {
            attempts += 1;
            current.store(false,std::sync::atomic::Ordering::Release);
            std::future::ready(Ok::<_,matrix_sdk::HttpError>(()))
        },matrix_probe_failure).await;
        assert_eq!((switched.unwrap_err().code.as_str(),attempts),("matrix_account_changed",1));
    }
    #[test]
    fn startup_recovery_diagnostic_never_logs_provider_or_source_text() {
        assert_eq!(recovery_error_code("runtime_profile_unavailable"),"runtime_profile_unavailable");
        assert_eq!(recovery_error_code("owner_authorization_required"),"owner_authorization_required");
        assert_eq!(recovery_error_code("/Users/example/.codex/auth.json bearer secret"),"runtime_recovery_unrecognized_error");
        assert_eq!(recovery_error_code("provider_error: access_token=secret"),"runtime_recovery_unrecognized_error");
    }
    #[test]
    fn waiting_deadline_accepts_reads_but_never_detaches_actions_or_recovery() {
        for command in [Command::AgentDetails {agent_id:"a".into()}, Command::Agents, Command::Projects, Command::AgentCommands,
            Command::Creations, Command::Creation {id: "original".into()},
            Command::Provider {action: ProviderAction::Models},
            Command::Binding {agent_id:"a".into(),binding_id:"b".into(),action:BindingAction::Status},
            Command::Local {agent_id:"a".into(),action:LocalAction::Runtime,input:None,binding_id:None,requester:None},
            Command::Local {agent_id:"a".into(),action:LocalAction::IssueWatch,input:None,binding_id:None,requester:None}] {
            assert!(management_read(&command), "{command:?}");
        }
        for command in [Command::AssignAgentToCurrentDevice {agent_id:"a".into(),expected_generation:4}, Command::CreateAgent {input:serde_json::json!({})},
            Command::BindAgent {agent_id:"a".into(),input:serde_json::json!({})},
            Command::CreateMatrix {input:serde_json::json!({})},
            Command::ResumeCreation {id:"original".into(),room_id:None},
            Command::ResumeAgentCommand {id:"original".into()},
            Command::EnsureAgentOwnerDirect {agent_id:"a".into()},
            Command::PrepareAgentWorkspace {agent_id:"a".into()},
            Command::Provider {action:ProviderAction::UseLocal}, Command::Logout,
            Command::Local {agent_id:"a".into(),action:LocalAction::RuntimeStart,input:None,binding_id:None,requester:None},
            Command::Local {agent_id:"a".into(),action:LocalAction::RuntimeStop,input:None,binding_id:None,requester:None},
            Command::Local {agent_id:"a".into(),action:LocalAction::SaveAgentPolicy,input:None,binding_id:None,requester:None},
            Command::Local {agent_id:"a".into(),action:LocalAction::Decision {approval_id:"p".into()},input:None,binding_id:None,requester:None},
            Command::Local {agent_id:"a".into(),action:LocalAction::Runtime,input:Some(serde_json::json!({})),binding_id:None,requester:None},
            Command::Local {agent_id:"a".into(),action:LocalAction::SaveIssueWatch,input:Some(serde_json::json!({})),binding_id:None,requester:None}] {
            assert!(!management_read(&command), "{command:?}");
        }
    }
}

#[cfg(test)]
mod binding_recovery_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn invite_routes_only_hagency_puppets_and_requires_exact_owned_roster_entry() {
        let puppet: matrix_sdk::ruma::OwnedUserId="@_hagency_agt_a:s".try_into().unwrap();
        assert!(is_agent_invitation(&puppet));
        assert!(!is_agent_invitation(matrix_sdk::ruma::user_id!("@friend:s")));
        let context=json!({"roomId":"!r:s","projectId":"p","agents":[{"id":"a","puppetMxid":puppet,"state":"active"}]});
        let command=invited_agent_command(&context,"!r:s",puppet.as_str()).unwrap();
        assert!(matches!(command,Command::BindAgent {agent_id,input} if agent_id=="a" && input["projectId"]=="p" && input["roomId"]=="!r:s" && input["idempotencyKey"].as_str().is_some()));
        assert_eq!(invited_agent_command(&context,"!other:s",puppet.as_str()).unwrap_err(),"invalid_server_response");
        assert_eq!(invited_agent_command(&context,"!r:s","@_hagency_agt_a:foreign").unwrap_err(),"agent_owner_binding_required");
        assert_eq!(invited_agent_command(&json!({"roomId":"!r:s","agents":[]}),"!r:s",puppet.as_str()).unwrap_err(),"invalid_server_response");
        let mut retired=context;retired["agents"][0]["state"]=json!("retired");
        assert_eq!(invited_agent_command(&retired,"!r:s",puppet.as_str()).unwrap_err(),"agent_retired");
    }
    /// Regression (#121 S2): inviting another owner's `_hagency_agt_*` account
    /// registered the Room before the roster check refused it. The roster read
    /// that runs before registration refuses it now.
    #[test]
    fn only_an_agent_in_the_owners_roster_may_be_invited() {
        let roster=json!({"agents":[{"id":"a","puppetMxid":"@_hagency_agt_a:s","state":"active"},
            {"id":"b","puppetMxid":"@_hagency_agt_b:s","state":"retired"}]});
        assert_eq!(invited_agent(&roster,"@_hagency_agt_a:s").unwrap()["id"],"a");
        assert_eq!(invited_agent(&roster,"@_hagency_agt_a:evil").unwrap_err(),"agent_owner_binding_required");
        assert_eq!(invited_agent(&roster,"@_hagency_agt_b:s").unwrap_err(),"agent_retired");
        assert_eq!(invited_agent(&json!({}),"@_hagency_agt_a:s").unwrap_err(),"invalid_server_response");
    }
    #[test]
    fn a_pool_agent_is_in_a_room_when_its_account_is_a_member() {
        let personal = json!([{"id":"own","puppetMxid":"@_hagency_agt_own:s"}]);
        let placeable = json!([
            {"id":"own","puppetMxid":"@_hagency_agt_own:s","displayName":"Own"},
            {"id":"pool","puppetMxid":"@_hagency_agt_pool:s","displayName":"Pool"},
            {"id":"elsewhere","puppetMxid":"@_hagency_agt_elsewhere:s","displayName":"Elsewhere"},
            {"id":"","puppetMxid":"@_hagency_agt_unnamed:s"},
            {"id":"no-account"}
        ]);
        let joined: std::collections::HashSet<String> = ["@_hagency_agt_own:s","@_hagency_agt_pool:s","@_hagency_agt_unnamed:s","@person:s"]
            .into_iter().map(str::to_owned).collect();
        // The personal Agent is listed through its binding, not here; an Agent that is not
        // a member of this room is not in it.
        assert_eq!(pool_agents_in_room(&personal,&placeable,&joined),[json!({"agentId":"pool","displayName":"Pool","pool":true})]);
        assert!(pool_agents_in_room(&personal,&placeable,&Default::default()).is_empty());
        assert!(pool_agents_in_room(&personal,&Value::Null,&joined).is_empty());
    }
    #[test]
    fn invitation_success_requires_confirmed_binding_for_exact_agent_and_room() {
        let mut result=json!({"commandState":"pending","creation":{"binding":{"roomId":"!r:s","agentId":"a","state":"pending"}}});
        assert_eq!(invited_agent_joined(&result,"a","!r:s"),Ok(false));
        result["commandState"]=json!("active");
        assert!(invited_agent_joined(&result,"a","!r:s").is_err());
        result["creation"]["binding"]["state"]=json!("active");
        assert_eq!(invited_agent_joined(&result,"a","!r:s"),Ok(true));
        assert!(invited_agent_joined(&result,"other","!r:s").is_err());
        assert!(invited_agent_joined(&result,"a","!other:s").is_err());
        assert!(invited_agent_joined(&json!({"commandState":"active"}),"a","!r:s").is_err());
    }
    #[test]
    fn binding_retry_recovers_only_the_exact_agent_room_and_project() {
        let original = Command::BindAgent {agent_id:"a".into(),input:json!({"projectId":"p","roomId":"!r:s","idempotencyKey":"new"})};
        let record = json!({"operation":"agent.bind","agentId":"a","id":"original-journal","state":"unknown","input":{"projectId":"p","roomId":"!r:s","idempotencyKey":"original"}});
        let saved = json!({"commands":[record.clone()]});
        assert!(matches!(matching_binding_recovery(&original,&saved),Some(Command::ResumeAgentCommand{id}) if id=="original-journal"));
        for field in ["projectId","roomId"] {
            let mut foreign=record.clone();foreign["input"][field]=json!("different");
            assert!(matching_binding_recovery(&original,&json!({"commands":[foreign]})).is_none());
        }
        let mut foreign=record.clone();foreign["agentId"]=json!("other");
        assert!(matching_binding_recovery(&original,&json!({"commands":[foreign]})).is_none());
        assert!(matching_binding_recovery(&original,&json!({"commands":[record.clone(),record]})).is_none());
    }
}
