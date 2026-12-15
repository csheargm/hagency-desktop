//! Host-owned custody of one supervised `agy acp --stdio` child process.
use super::{
    Cleanup, SharedTextActivityControl, SharedTextProcessObservation, SharedTextProcessSource,
    StartError,
};
use crate::{
    acp::{
        Error,
        schema::{
            AgentCapabilities, AuthMethod, AuthenticateResponse, ContentBlock,
            CreateElicitationResponse, ForkSessionRequest, ImplementationInfo, InitializeResponse,
            JsonRpcId, ListSessionsRequest, ListSessionsResponse, LoadSessionRequest,
            LoadSessionResponse, NewSessionRequest, NewSessionResponse, NormalizedUsage,
            RequestPermissionOutcome, ResumeSessionRequest, ResumeSessionResponse,
            SessionConfigOption, SessionModeState, SessionModelState,
            SetSessionConfigOptionResponse,
        },
        session::{ClientHostHandlers, ControlUpdate, Limits, Phase, SessionDriver, SessionEvent},
    },
    antigravity::{self, SharedAntigravityPolicy},
};
use hagency_platform::{Launch, SupervisedProcess};
#[cfg(windows)]
use hagency_platform::{WindowsPipe as Receiver, WindowsPipe as Sender};
use serde_json::Value;
use std::{
    future::Future,
    io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
#[cfg(unix)]
use tokio::net::unix::pipe::{Receiver, Sender};
use tokio::time::Instant;

static NEXT_OBS_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

/// Opaque process-bound observation handle for shared-pool custody capture.
#[derive(Clone)]
pub struct AntigravityObservationSource {
    id: u64,
    retired: Arc<AtomicBool>,
}

impl PartialEq for AntigravityObservationSource {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.retired, &other.retired)
    }
}
impl Eq for AntigravityObservationSource {}

impl AntigravityObservationSource {
    fn new() -> Self {
        Self {
            id: NEXT_OBS_SOURCE_ID.fetch_add(1, Ordering::Relaxed),
            retired: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }
    fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }
}

/// Process-bound normalized ACP v1 usage evidence for shared-pool custody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntigravityUsageEvidence {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub reasoning: Option<u64>,
    pub turns: u32,
    pub is_terminal: bool,
}

impl AntigravityUsageEvidence {
    pub fn from_normalized(usage: NormalizedUsage, turns: u32, is_terminal: bool) -> Self {
        Self {
            input: Some(usage.fresh_input),
            output: Some(usage.output),
            cache_read: Some(usage.cache_read),
            cache_write: Some(usage.cache_write),
            reasoning: usage.thought,
            turns: turns.max(1),
            is_terminal,
        }
    }
}

/// Host-internal custody of one supervised ACP v1 (`agy acp --stdio`) child.
pub struct OwnedAntigravitySession {
    driver: SessionDriver<Receiver, Sender, Receiver>,
    owner: SupervisedProcess,
    cleanup: Cleanup,
    policy: Option<SharedAntigravityPolicy>,
    isolated_gemini_dir: Option<PathBuf>,
    shared_source: Option<SharedTextProcessSource>,
    obs_source: AntigravityObservationSource,
}

impl OwnedAntigravitySession {
    pub fn spawn(
        guardian: &Path,
        launch: &Launch,
        limits: Limits,
        handlers: ClientHostHandlers,
    ) -> Result<Self, StartError> {
        Self::spawn_inner(guardian, launch, limits, handlers, None, None)
    }

    pub fn spawn_shared(
        guardian: &Path,
        launch: &Launch,
        limits: Limits,
        handlers: ClientHostHandlers,
        policy: SharedAntigravityPolicy,
        isolated_gemini_dir: Option<PathBuf>,
    ) -> Result<Self, StartError> {
        Self::spawn_inner(
            guardian,
            launch,
            limits,
            handlers,
            Some(policy),
            isolated_gemini_dir,
        )
    }

    fn spawn_inner(
        guardian: &Path,
        launch: &Launch,
        limits: Limits,
        handlers: ClientHostHandlers,
        policy: Option<SharedAntigravityPolicy>,
        isolated_gemini_dir: Option<PathBuf>,
    ) -> Result<Self, StartError> {
        if limits.validate().is_err() || tokio::runtime::Handle::try_current().is_err() {
            return Err(StartError::Settings);
        }
        let (mut owner, pipes) =
            SupervisedProcess::spawn_piped(guardian, launch).map_err(|error| {
                if error.kind() == io::ErrorKind::Unsupported {
                    StartError::Unsupported
                } else {
                    StartError::Uncertain {
                        kind: error.kind(),
                        cleanup: Cleanup::Unknown { kind: error.kind() },
                    }
                }
            })?;
        let driver = (|| {
            #[cfg(unix)]
            let (stdin, stdout, stderr) = {
                let (stdin, stdout, stderr) = pipes.into_parts();
                (
                    Sender::from_owned_fd(stdin)?,
                    Receiver::from_owned_fd(stdout)?,
                    Receiver::from_owned_fd(stderr)?,
                )
            };
            #[cfg(windows)]
            let (stdin, stdout, stderr) = pipes.into_async_parts()?;
            SessionDriver::new(stdout, stdin, stderr, limits, handlers).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid Antigravity ACP session limits",
                )
            })
        })();
        match driver {
            Ok(driver) => Ok(Self {
                driver,
                owner,
                cleanup: Cleanup::Pending,
                shared_source: policy.map(|_| SharedTextProcessSource::new()),
                policy,
                isolated_gemini_dir,
                obs_source: AntigravityObservationSource::new(),
            }),
            Err(error) => Err(StartError::Uncertain {
                kind: error.kind(),
                cleanup: observe_stop(&mut owner),
            }),
        }
    }

    pub fn id(&self) -> u32 {
        self.owner.id()
    }

    pub fn phase(&self) -> Phase {
        self.driver.phase()
    }

    pub fn bind_room_schemas(
        &mut self,
        tools: Option<crate::room_tools::RoomTools>,
    ) -> crate::antigravity::RoomSchemas {
        let schemas = match (self.isolated_gemini_dir.as_deref(), tools, self.policy) {
            (Some(dir), Some(tools), Some(policy)) if policy.tools() => {
                crate::antigravity::RoomSchemas::new(dir, tools)
            }
            _ => Default::default(),
        };
        self.driver.set_room_schemas(schemas.clone());
        schemas
    }

    pub fn policy(&self) -> Option<SharedAntigravityPolicy> {
        self.policy
    }

    pub fn session_id(&self) -> Option<&str> {
        self.driver.session_id()
    }

    pub fn agent_capabilities(&self) -> &AgentCapabilities {
        self.driver.agent_capabilities()
    }

    pub fn agent_info(&self) -> Option<&ImplementationInfo> {
        self.driver.agent_info()
    }

    pub fn auth_methods(&self) -> &[AuthMethod] {
        self.driver.auth_methods()
    }

    pub fn modes(&self) -> Option<&SessionModeState> {
        self.driver.modes()
    }

    pub fn models(&self) -> Option<&SessionModelState> {
        self.driver.models()
    }

    pub fn config_options(&self) -> &[SessionConfigOption] {
        self.driver.config_options()
    }

    pub fn stderr_snapshot(&self) -> String {
        self.driver.stderr_snapshot()
    }

    pub fn cleanup(&self) -> Cleanup {
        self.cleanup
    }

    pub fn restrict_activity(
        &mut self,
        activity: Arc<dyn Fn() -> Option<Instant> + Send + Sync>,
    ) -> Result<(), Error> {
        self.driver.restrict_activity(activity)
    }

    /// Initialize ACP v1 connection and verify the Antigravity ACP server version >= 1.5.16.
    pub async fn initialize(&mut self) -> Result<InitializeResponse, Error> {
        let info = ImplementationInfo {
            name: "hagency".to_owned(),
            title: Some("Hagency".to_owned()),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        let resp = self.driver.initialize(info).await?;
        if let Some(agent_info) = resp.agent_info.as_ref() {
            if agent_info.name.to_ascii_lowercase().contains("antigravity") {
                antigravity::check_version(Some(&agent_info.version))?;
            }
        }
        Ok(resp)
    }

    pub async fn authenticate(&mut self, method_id: &str) -> Result<AuthenticateResponse, Error> {
        self.driver.authenticate(method_id).await
    }

    pub async fn logout(&mut self) -> Result<(), Error> {
        self.driver.logout().await
    }

    pub async fn session_new(
        &mut self,
        req: NewSessionRequest,
    ) -> Result<NewSessionResponse, Error> {
        self.driver.session_new(req).await
    }

    pub async fn session_load(
        &mut self,
        req: LoadSessionRequest,
    ) -> Result<LoadSessionResponse, Error> {
        self.driver.session_load(req).await
    }

    pub async fn session_resume(
        &mut self,
        req: ResumeSessionRequest,
    ) -> Result<ResumeSessionResponse, Error> {
        self.driver.session_resume(req).await
    }

    pub async fn session_list(
        &mut self,
        req: ListSessionsRequest,
    ) -> Result<ListSessionsResponse, Error> {
        self.driver.session_list(req).await
    }

    pub async fn session_fork(
        &mut self,
        req: ForkSessionRequest,
    ) -> Result<NewSessionResponse, Error> {
        self.driver.session_fork(req).await
    }

    pub async fn session_close(&mut self, session_id: &str) -> Result<(), Error> {
        self.driver.session_close(session_id).await
    }

    pub async fn session_delete(&mut self, session_id: &str) -> Result<(), Error> {
        self.driver.session_delete(session_id).await
    }

    pub async fn session_set_mode(&mut self, mode_id: &str) -> Result<(), Error> {
        self.driver.session_set_mode(mode_id).await
    }

    pub async fn session_set_model(&mut self, model_id: &str) -> Result<(), Error> {
        self.driver.session_set_model(model_id).await
    }

    pub async fn session_set_config_option(
        &mut self,
        config_id: &str,
        value: Value,
        value_type: Option<String>,
    ) -> Result<SetSessionConfigOptionResponse, Error> {
        self.driver
            .session_set_config_option(config_id, value, value_type)
            .await
    }

    pub async fn start_prompt(&mut self, prompt: Vec<ContentBlock>) -> Result<JsonRpcId, Error> {
        self.driver.start_prompt(prompt).await
    }

    pub async fn cancel_session(&mut self) -> Result<(), Error> {
        self.driver.cancel_session().await
    }

    pub async fn cancel_request(&mut self, request_id: &JsonRpcId) -> Result<(), Error> {
        self.driver.cancel_request(request_id).await
    }

    pub async fn respond_permission(
        &mut self,
        request_id: &JsonRpcId,
        outcome: RequestPermissionOutcome,
    ) -> Result<(), Error> {
        self.driver.respond_permission(request_id, outcome).await
    }

    pub async fn respond_elicitation(
        &mut self,
        request_id: &JsonRpcId,
        response: CreateElicitationResponse,
    ) -> Result<(), Error> {
        self.driver.respond_elicitation(request_id, response).await
    }

    pub fn take_queued_event(&mut self) -> Option<SessionEvent> {
        self.driver.take_queued_event()
    }

    pub async fn next_event(&mut self) -> Result<SessionEvent, Error> {
        self.driver.next_event().await
    }

    pub async fn next_or_control<F>(
        &mut self,
        control: Pin<&mut F>,
    ) -> Result<ControlUpdate<F::Output>, Error>
    where
        F: Future + ?Sized,
    {
        self.driver.next_or_control(control).await
    }

    pub fn shared_process_source(&self) -> Result<SharedTextProcessSource, Error> {
        self.shared_source.clone().ok_or(Error::State)
    }

    pub fn observation_source(&self) -> Result<AntigravityObservationSource, Error> {
        if self.obs_source.is_retired() {
            return Err(Error::Closed);
        }
        Ok(self.obs_source.clone())
    }

    pub fn matches_observation_source(&self, source: &AntigravityObservationSource) -> bool {
        !self.obs_source.is_retired() && &self.obs_source == source
    }

    pub fn qualify_shared_account(
        &mut self,
        account_digest: &str,
    ) -> Result<SharedTextProcessObservation, Error> {
        let policy = self.policy.ok_or(Error::State)?;
        let source = self.shared_source.as_ref().ok_or(Error::State)?;
        if self.phase() != Phase::Ready {
            return Err(Error::State);
        }
        if !matches!(
            self.owner.observe_leader(std::time::Duration::from_millis(100)),
            Ok(true)
        ) {
            return Err(Error::State);
        }
        source
            .qualify_native(account_digest, policy.name(), policy.web(), policy.tools())
            .map_err(|_| Error::State)
    }

    pub fn install_renewable_shared_activity(
        &mut self,
        epoch: u64,
        until: std::time::Instant,
    ) -> Result<(), Error> {
        let source = self.shared_process_source()?;
        source
            .install_renewable_activity(epoch, until)
            .map_err(|_| Error::State)?;
        let restriction = source.clone();
        self.driver.restrict_activity(Arc::new(move || {
            restriction
                .current_deadline()
                .map(tokio::time::Instant::from_std)
        }))
    }

    pub fn shared_activity_control(&self) -> Result<SharedTextActivityControl, Error> {
        let source = self.shared_process_source()?;
        source.activity_control().map_err(|_| Error::State)
    }

    pub fn record_shared_prompt_input(&self, input: &str) -> Result<(), Error> {
        let source = self.shared_source.as_ref().ok_or(Error::State)?;
        let _ = source.begin_thread();
        source.begin_turn(input).map_err(|_| Error::State)
    }

    pub fn stop_shared_observation(&mut self) -> Result<SharedTextProcessObservation, Error> {
        let cleanup = self.stop();
        let source = self.shared_source.as_ref().ok_or(Error::State)?;
        Ok(source.stopped(cleanup))
    }

    pub fn shared_call_matches(
        &self,
        expected_source: &SharedTextProcessSource,
        expected_input_digest: &str,
    ) -> bool {
        self.shared_source.as_ref().is_some_and(|s| {
            s.same(expected_source) && s.matches_input_digest(expected_input_digest)
        })
    }

    pub fn stop(&mut self) -> Cleanup {
        self.driver.close();
        self.obs_source.retire();
        if let Some(source) = self.shared_source.as_ref() {
            source.retire();
        }
        if matches!(self.cleanup, Cleanup::Pending) {
            self.cleanup = observe_stop(&mut self.owner);
        }
        self.cleanup
    }
}

impl Drop for OwnedAntigravitySession {
    fn drop(&mut self) {
        let _ = self.stop();
        if let Some(dir) = self.isolated_gemini_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn observe_stop(owner: &mut SupervisedProcess) -> Cleanup {
    match owner.stop(std::time::Duration::from_secs(3)) {
        Ok(report) => Cleanup::Observed(report),
        Err(error) => Cleanup::Unknown {
            kind: error.kind(),
        },
    }
}
