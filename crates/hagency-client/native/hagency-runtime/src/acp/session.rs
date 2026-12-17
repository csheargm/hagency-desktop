//! Bounded, cancel-safe ACP v1 `SessionDriver<R, W, E>` over NDJSON stdio pipes.
//!
//! Handles full bidirectional JSON-RPC 2.0 multiplexing:
//! - Client -> Agent requests (`initialize`, `authenticate`, `logout`,
//!   `session/{new,load,resume,list,close,delete,fork,set_mode,set_model,set_config_option,prompt}`)
//! - Client -> Agent notifications (`session/cancel`, `$/cancel_request`)
//! - Agent -> Client notifications (`session/update`, `elicitation/complete`, `$/cancel_request`)
//! - Agent -> Client requests (`session/request_permission`, `elicitation/create`,
//!   `fs/read_text_file`, `fs/write_text_file`, `terminal/{create,output,wait_for_exit,kill,release}`)
use super::{
    Error, MAX_FRAME_BYTES, PARTIAL_FRAME_MS, PROTOCOL_VERSION, error_code,
    fs::WorkspaceFs,
    methods,
    schema::{
        AgentCapabilities, AuthMethod, AuthenticateRequest, AuthenticateResponse,
        ClientCapabilities, CompleteElicitationNotification, ContentBlock,
        CreateElicitationRequest, CreateElicitationResponse, CreateTerminalRequest,
        ForkSessionRequest, ImplementationInfo, InitializeRequest, InitializeResponse,
        JsonRpcError, JsonRpcId, ListSessionsRequest, ListSessionsResponse, LoadSessionRequest,
        LoadSessionResponse, McpServer, NewSessionRequest, NewSessionResponse, PromptRequest,
        PromptResponse, ReadTextFileRequest, RequestPermissionOutcome, RequestPermissionRequest,
        RequestPermissionResponse, ResumeSessionRequest, ResumeSessionResponse, SessionConfigOption,
        SessionModeState, SessionModelState, SessionUpdate, SetSessionConfigOptionRequest,
        SetSessionConfigOptionResponse, TerminalIdRequest, WriteTextFileRequest,
    },
    terminal::TerminalManager,
};
use crate::deadline::Deadline;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::Instant,
};

const STDERR_CAP: usize = 32 * 1024;
const MAX_PENDING_AGENT_REQUESTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    New,
    Ready,
    Open,
    Running,
    Closed,
}

#[derive(Debug, Clone)]
pub struct Limits {
    pub init_timeout: Duration,
    pub rpc_timeout: Duration,
    pub turn_timeout: Option<Duration>,
    pub partial_frame_timeout: Duration,
    pub max_frame_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            init_timeout: Duration::from_secs(30),
            rpc_timeout: Duration::from_secs(30),
            turn_timeout: None,
            partial_frame_timeout: Duration::from_millis(PARTIAL_FRAME_MS),
            max_frame_bytes: MAX_FRAME_BYTES,
        }
    }
}

impl Limits {
    pub fn validate(&self) -> Result<(), Error> {
        if self.init_timeout.is_zero()
            || self.rpc_timeout.is_zero()
            || self.partial_frame_timeout.is_zero()
            || self.max_frame_bytes < 4096
            || self.max_frame_bytes > 16 * 1024 * 1024
        {
            return Err(Error::Input);
        }
        Ok(())
    }
}

/// Host-facing event surfaced during `session/prompt` (or replay during `session/load`).
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    Update {
        session_id: String,
        update: SessionUpdate,
    },
    PermissionRequest {
        request_id: JsonRpcId,
        request: RequestPermissionRequest,
    },
    ElicitationRequest {
        request_id: JsonRpcId,
        request: CreateElicitationRequest,
    },
    ElicitationComplete(CompleteElicitationNotification),
    RequestCancelled {
        request_id: JsonRpcId,
    },
    PromptCompleted(PromptResponse),
}

pub enum ControlUpdate<T> {
    Event(SessionEvent),
    Control(T),
}

#[derive(Debug, Clone)]
pub struct ClientHostHandlers {
    pub fs: Option<WorkspaceFs>,
    pub terminal_workspace: Option<PathBuf>,
    pub terminal_enabled: bool,
    pub elicitation_form: bool,
    pub elicitation_url: bool,
}

impl Default for ClientHostHandlers {
    fn default() -> Self {
        Self {
            fs: None,
            terminal_workspace: None,
            terminal_enabled: false,
            elicitation_form: true,
            elicitation_url: false,
        }
    }
}

impl ClientHostHandlers {
    pub fn capabilities(&self) -> ClientCapabilities {
        let fs = self.fs.as_ref().map(|f| super::schema::FileSystemCapabilities {
            read_text_file: f.allow_read(),
            write_text_file: f.allow_write(),
            meta: None,
        });
        let elicitation = if self.elicitation_form || self.elicitation_url {
            Some(super::schema::ElicitationCapabilities {
                form: self.elicitation_form.then(Map::new),
                url: self.elicitation_url.then(Map::new),
                meta: None,
            })
        } else {
            None
        };
        ClientCapabilities {
            fs,
            terminal: self.terminal_enabled && self.terminal_workspace.is_some(),
            elicitation,
            auth: None,
            meta: None,
        }
    }
}

struct PendingInbound {
    method: String,
}

pub struct SessionDriver<R, W, E> {
    stdout: R,
    stdin: W,
    stderr: Option<E>,
    stderr_buf: Vec<u8>,
    read_buf: Vec<u8>,
    queued_events: VecDeque<SessionEvent>,
    limits: Limits,
    phase: Phase,
    next_id: i64,
    active_prompt_id: Option<JsonRpcId>,
    pending_inbound: BTreeMap<String, (JsonRpcId, PendingInbound)>,
    agent_capabilities: AgentCapabilities,
    agent_info: Option<ImplementationInfo>,
    auth_methods: Vec<AuthMethod>,
    session_id: Option<String>,
    modes: Option<SessionModeState>,
    models: Option<SessionModelState>,
    config_options: Vec<SessionConfigOption>,
    fs: Option<WorkspaceFs>,
    terminals: Option<TerminalManager>,
    client_capabilities: ClientCapabilities,
    activity: Option<Arc<dyn Fn() -> Option<Instant> + Send + Sync>>,
}

impl<R, W, E> SessionDriver<R, W, E>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    E: AsyncRead + Unpin,
{
    pub fn new(
        stdout: R,
        stdin: W,
        stderr: E,
        limits: Limits,
        handlers: ClientHostHandlers,
    ) -> Result<Self, Error> {
        limits.validate()?;
        let client_capabilities = handlers.capabilities();
        let terminals = handlers
            .terminal_workspace
            .map(|ws| TerminalManager::new(ws, handlers.terminal_enabled));
        Ok(Self {
            stdout,
            stdin,
            stderr: Some(stderr),
            stderr_buf: Vec::new(),
            read_buf: Vec::new(),
            queued_events: VecDeque::new(),
            limits,
            phase: Phase::New,
            next_id: 1,
            active_prompt_id: None,
            pending_inbound: BTreeMap::new(),
            agent_capabilities: AgentCapabilities::default(),
            agent_info: None,
            auth_methods: Vec::new(),
            session_id: None,
            modes: None,
            models: None,
            config_options: Vec::new(),
            fs: handlers.fs,
            terminals,
            client_capabilities,
            activity: None,
        })
    }

    pub(crate) fn set_room_schemas(&mut self, schemas: crate::antigravity::RoomSchemas) {
        if let Some(fs) = &mut self.fs {
            fs.room_schemas = schemas;
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn agent_capabilities(&self) -> &AgentCapabilities {
        &self.agent_capabilities
    }

    pub fn agent_info(&self) -> Option<&ImplementationInfo> {
        self.agent_info.as_ref()
    }

    pub fn auth_methods(&self) -> &[AuthMethod] {
        &self.auth_methods
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn modes(&self) -> Option<&SessionModeState> {
        self.modes.as_ref()
    }

    pub fn models(&self) -> Option<&SessionModelState> {
        self.models.as_ref()
    }

    pub fn config_options(&self) -> &[SessionConfigOption] {
        &self.config_options
    }

    pub fn stderr_snapshot(&self) -> String {
        String::from_utf8_lossy(&self.stderr_buf).into_owned()
    }

    pub fn restrict_activity(
        &mut self,
        activity: Arc<dyn Fn() -> Option<Instant> + Send + Sync>,
    ) -> Result<(), Error> {
        if self.phase == Phase::Closed {
            return Err(Error::Closed);
        }
        self.activity = Some(activity);
        Ok(())
    }

    pub fn close(&mut self) {
        self.phase = Phase::Closed;
        self.active_prompt_id = None;
        if let Some(terminals) = self.terminals.as_mut() {
            terminals.kill_all_sync();
        }
    }

    fn next_request_id(&mut self) -> JsonRpcId {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        JsonRpcId::Number(id)
    }

    fn effective_deadline(&self, fallback: Option<Duration>) -> Deadline {
        let base = fallback.map(Deadline::after).unwrap_or(Deadline::UNBOUNDED);
        match self.activity.as_ref().and_then(|f| f()) {
            Some(until) => base.limit(until),
            None => base,
        }
    }

    // ---- Client -> Agent Methods (Full ACP v1) ----

    pub async fn initialize(
        &mut self,
        client_info: ImplementationInfo,
    ) -> Result<InitializeResponse, Error> {
        if self.phase != Phase::New {
            return Err(Error::State);
        }
        let req = InitializeRequest {
            protocol_version: PROTOCOL_VERSION,
            client_capabilities: Some(self.client_capabilities.clone()),
            client_info: Some(client_info),
            meta: None,
        };
        let deadline = self.effective_deadline(Some(self.limits.init_timeout));
        let resp: InitializeResponse = self
            .call_rpc(methods::INITIALIZE, serde_json::to_value(req).map_err(|_| Error::Input)?, deadline)
            .await?;
        if resp.protocol_version != PROTOCOL_VERSION {
            self.close();
            return Err(Error::Unsupported);
        }
        self.agent_capabilities = resp.agent_capabilities.clone();
        self.agent_info = resp.agent_info.clone();
        self.auth_methods = resp.auth_methods.clone();
        self.phase = Phase::Ready;
        Ok(resp)
    }

    pub async fn authenticate(&mut self, method_id: &str) -> Result<AuthenticateResponse, Error> {
        self.require_ready_or_open()?;
        let req = AuthenticateRequest {
            method_id: method_id.to_owned(),
            meta: None,
        };
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.call_rpc(
            methods::AUTHENTICATE,
            serde_json::to_value(req).map_err(|_| Error::Input)?,
            deadline,
        )
        .await
    }

    pub async fn logout(&mut self) -> Result<(), Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_logout() {
            return Err(Error::Unsupported);
        }
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let _: Value = self.call_rpc(methods::LOGOUT, json!({}), deadline).await?;
        Ok(())
    }

    pub async fn session_new(
        &mut self,
        mut req: NewSessionRequest,
    ) -> Result<NewSessionResponse, Error> {
        self.require_ready_or_open()?;
        self.validate_mcp_servers(&mut req.mcp_servers)?;
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let resp: NewSessionResponse = self
            .call_rpc(
                methods::SESSION_NEW,
                serde_json::to_value(req).map_err(|_| Error::Input)?,
                deadline,
            )
            .await?;
        self.session_id = Some(resp.session_id.clone());
        self.modes = resp.modes.clone();
        self.models = resp.models.clone();
        self.config_options = resp.config_options.clone();
        self.phase = Phase::Open;
        Ok(resp)
    }

    pub async fn session_load(
        &mut self,
        mut req: LoadSessionRequest,
    ) -> Result<LoadSessionResponse, Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_load() {
            return Err(Error::Unsupported);
        }
        self.validate_mcp_servers(&mut req.mcp_servers)?;
        let sid = req.session_id.clone();
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let resp: LoadSessionResponse = self
            .call_rpc(
                methods::SESSION_LOAD,
                serde_json::to_value(req).map_err(|_| Error::Input)?,
                deadline,
            )
            .await?;
        self.session_id = Some(sid);
        if resp.modes.is_some() {
            self.modes = resp.modes.clone();
        }
        if resp.models.is_some() {
            self.models = resp.models.clone();
        }
        if !resp.config_options.is_empty() {
            self.config_options = resp.config_options.clone();
        }
        self.phase = Phase::Open;
        Ok(resp)
    }

    pub async fn session_resume(
        &mut self,
        mut req: ResumeSessionRequest,
    ) -> Result<ResumeSessionResponse, Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_resume() {
            return Err(Error::Unsupported);
        }
        self.validate_mcp_servers(&mut req.mcp_servers)?;
        let sid = req.session_id.clone();
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let resp: ResumeSessionResponse = self
            .call_rpc(
                methods::SESSION_RESUME,
                serde_json::to_value(req).map_err(|_| Error::Input)?,
                deadline,
            )
            .await?;
        self.session_id = Some(sid);
        if resp.modes.is_some() {
            self.modes = resp.modes.clone();
        }
        if resp.models.is_some() {
            self.models = resp.models.clone();
        }
        if !resp.config_options.is_empty() {
            self.config_options = resp.config_options.clone();
        }
        self.phase = Phase::Open;
        Ok(resp)
    }

    pub async fn session_list(
        &mut self,
        req: ListSessionsRequest,
    ) -> Result<ListSessionsResponse, Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_list() {
            return Err(Error::Unsupported);
        }
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.call_rpc(
            methods::SESSION_LIST,
            serde_json::to_value(req).map_err(|_| Error::Input)?,
            deadline,
        )
        .await
    }

    pub async fn session_fork(
        &mut self,
        mut req: ForkSessionRequest,
    ) -> Result<NewSessionResponse, Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_fork() {
            return Err(Error::Unsupported);
        }
        self.validate_mcp_servers(&mut req.mcp_servers)?;
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let resp: NewSessionResponse = self
            .call_rpc(
                methods::SESSION_FORK,
                serde_json::to_value(req).map_err(|_| Error::Input)?,
                deadline,
            )
            .await?;
        self.session_id = Some(resp.session_id.clone());
        self.modes = resp.modes.clone();
        self.models = resp.models.clone();
        self.config_options = resp.config_options.clone();
        self.phase = Phase::Open;
        Ok(resp)
    }

    pub async fn session_close(&mut self, session_id: &str) -> Result<(), Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_close() {
            return Err(Error::Unsupported);
        }
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let _: Value = self
            .call_rpc(
                methods::SESSION_CLOSE,
                json!({ "sessionId": session_id }),
                deadline,
            )
            .await?;
        if self.session_id.as_deref() == Some(session_id) {
            self.session_id = None;
            self.phase = Phase::Ready;
        }
        Ok(())
    }

    pub async fn session_delete(&mut self, session_id: &str) -> Result<(), Error> {
        self.require_ready_or_open()?;
        if !self.agent_capabilities.supports_delete() {
            return Err(Error::Unsupported);
        }
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let _: Value = self
            .call_rpc(
                methods::SESSION_DELETE,
                json!({ "sessionId": session_id }),
                deadline,
            )
            .await?;
        if self.session_id.as_deref() == Some(session_id) {
            self.session_id = None;
            self.phase = Phase::Ready;
        }
        Ok(())
    }

    pub async fn session_set_mode(&mut self, mode_id: &str) -> Result<(), Error> {
        let sid = self.require_open_session()?;
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let _: Value = self
            .call_rpc(
                methods::SESSION_SET_MODE,
                json!({ "sessionId": sid, "modeId": mode_id }),
                deadline,
            )
            .await?;
        if let Some(modes) = self.modes.as_mut() {
            modes.current_mode_id = mode_id.to_owned();
        }
        Ok(())
    }

    pub async fn session_set_model(&mut self, model_id: &str) -> Result<(), Error> {
        let sid = self.require_open_session()?;
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let _: Value = self
            .call_rpc(
                methods::SESSION_SET_MODEL,
                json!({ "sessionId": sid, "modelId": model_id }),
                deadline,
            )
            .await?;
        if let Some(models) = self.models.as_mut() {
            models.current_model_id = Some(model_id.to_owned());
        }
        Ok(())
    }

    pub async fn session_set_config_option(
        &mut self,
        config_id: &str,
        value: Value,
        value_type: Option<String>,
    ) -> Result<SetSessionConfigOptionResponse, Error> {
        let sid = self.require_open_session()?;
        let req = SetSessionConfigOptionRequest {
            session_id: sid,
            config_id: config_id.to_owned(),
            value_type,
            value,
            meta: None,
        };
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        let resp: SetSessionConfigOptionResponse = self
            .call_rpc(
                methods::SESSION_SET_CONFIG_OPTION,
                serde_json::to_value(req).map_err(|_| Error::Input)?,
                deadline,
            )
            .await?;
        if !resp.config_options.is_empty() {
            self.config_options = resp.config_options.clone();
        }
        Ok(resp)
    }

    /// Start a prompt turn (`session/prompt`). Poll `next_event()` or
    /// `next_or_control()` until `SessionEvent::PromptCompleted`.
    pub async fn start_prompt(&mut self, prompt: Vec<ContentBlock>) -> Result<JsonRpcId, Error> {
        if self.phase != Phase::Open {
            return Err(Error::State);
        }
        let sid = self.session_id.clone().ok_or(Error::State)?;
        let req_id = self.next_request_id();
        let req = PromptRequest {
            session_id: sid,
            prompt,
            meta: None,
        };
        let frame = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": methods::SESSION_PROMPT,
            "params": serde_json::to_value(req).map_err(|_| Error::Input)?,
        });
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.write_json(&frame, deadline).await?;
        self.active_prompt_id = Some(req_id.clone());
        self.phase = Phase::Running;
        Ok(req_id)
    }

    /// Send ACP `session/cancel` notification for the active session.
    pub async fn cancel_session(&mut self) -> Result<(), Error> {
        let Some(sid) = self.session_id.clone() else {
            return Err(Error::State);
        };
        let frame = json!({
            "jsonrpc": "2.0",
            "method": methods::SESSION_CANCEL,
            "params": { "sessionId": sid },
        });
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.write_json(&frame, deadline).await
    }

    /// Send ACP protocol `$/cancel_request` notification for an in-flight request.
    pub async fn cancel_request(&mut self, request_id: &JsonRpcId) -> Result<(), Error> {
        let frame = json!({
            "jsonrpc": "2.0",
            "method": methods::CANCEL_REQUEST,
            "params": { "requestId": request_id },
        });
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.write_json(&frame, deadline).await
    }

    /// Reply to an agent `session/request_permission` request.
    pub async fn respond_permission(
        &mut self,
        request_id: &JsonRpcId,
        outcome: RequestPermissionOutcome,
    ) -> Result<(), Error> {
        let key = request_id.as_key();
        let removed = self.pending_inbound.remove(&key);
        if removed
            .as_ref()
            .is_none_or(|(_, info)| info.method != methods::SESSION_REQUEST_PERMISSION)
        {
            return Err(Error::State);
        }
        let resp = RequestPermissionResponse {
            outcome,
            meta: None,
        };
        let frame = json!({
            "jsonrpc": "2.0",
            "id": request_id,
            "result": serde_json::to_value(resp).map_err(|_| Error::Input)?,
        });
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.write_json(&frame, deadline).await
    }

    /// Reply to an agent `elicitation/create` request.
    pub async fn respond_elicitation(
        &mut self,
        request_id: &JsonRpcId,
        response: CreateElicitationResponse,
    ) -> Result<(), Error> {
        let key = request_id.as_key();
        let removed = self.pending_inbound.remove(&key);
        if removed
            .as_ref()
            .is_none_or(|(_, info)| info.method != methods::ELICITATION_CREATE)
        {
            return Err(Error::State);
        }
        let frame = json!({
            "jsonrpc": "2.0",
            "id": request_id,
            "result": serde_json::to_value(response).map_err(|_| Error::Input)?,
        });
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.write_json(&frame, deadline).await
    }

    /// Drain queued events (e.g. replayed updates from `session/load`).
    pub fn take_queued_event(&mut self) -> Option<SessionEvent> {
        self.queued_events.pop_front()
    }

    /// Read the next `SessionEvent` during an active prompt turn.
    pub async fn next_event(&mut self) -> Result<SessionEvent, Error> {
        if let Some(ev) = self.queued_events.pop_front() {
            return Ok(ev);
        }
        if self.phase != Phase::Running {
            return Err(Error::State);
        }
        let deadline = self
            .limits
            .turn_timeout
            .map(Deadline::after)
            .unwrap_or(Deadline::UNBOUNDED);
        loop {
            let msg = self.read_turn_event(deadline).await?;
            if let Some(event) = self.handle_incoming(msg, None).await? {
                return Ok(event);
            }
            if let Some(ev) = self.queued_events.pop_front() {
                return Ok(ev);
            }
        }
    }

    /// Race `next_event()` against a host control future (approvals, interrupts,
    /// lease checks) cleanly without losing buffered bytes.
    pub async fn next_or_control<F>(
        &mut self,
        mut control: Pin<&mut F>,
    ) -> Result<ControlUpdate<F::Output>, Error>
    where
        F: Future + ?Sized,
    {
        if let Some(ev) = self.queued_events.pop_front() {
            return Ok(ControlUpdate::Event(ev));
        }
        if self.phase != Phase::Running {
            return Err(Error::State);
        }
        let deadline = self
            .limits
            .turn_timeout
            .map(Deadline::after)
            .unwrap_or(Deadline::UNBOUNDED);
        loop {
            let msg = tokio::select! {
                biased;
                res = &mut control => return Ok(ControlUpdate::Control(res)),
                line = self.read_turn_event(deadline) => line?,
            };
            if let Some(event) = self.handle_incoming(msg, None).await? {
                return Ok(ControlUpdate::Event(event));
            }
            if let Some(ev) = self.queued_events.pop_front() {
                return Ok(ControlUpdate::Event(ev));
            }
        }
    }

    // Keep the frame read and its partial-frame timer alive across owner renewals.
    async fn read_turn_event(&mut self, deadline: Deadline) -> Result<Value, Error> {
        let Some(activity) = self.activity.clone() else {
            return self.read_json(deadline).await;
        };
        let read = self.read_json(deadline);
        tokio::pin!(read);
        loop {
            let until = activity()
                .filter(|t| *t > Instant::now())
                .ok_or(Error::Timeout)?;
            tokio::select! { biased;
                _ = tokio::time::sleep_until(until) => continue,
                frame = &mut read => {
                    if activity().is_none_or(|t| t <= Instant::now()) {
                        return Err(Error::Timeout);
                    }
                    return frame;
                }
            }
        }
    }

    // ---- Internal JSON-RPC 2.0 Multiplexing ----

    fn require_ready_or_open(&self) -> Result<(), Error> {
        match self.phase {
            Phase::Ready | Phase::Open => Ok(()),
            Phase::Closed => Err(Error::Closed),
            _ => Err(Error::State),
        }
    }

    fn require_open_session(&self) -> Result<String, Error> {
        if self.phase != Phase::Open {
            return Err(Error::State);
        }
        self.session_id.clone().ok_or(Error::State)
    }

    fn validate_mcp_servers(&self, servers: &mut Vec<McpServer>) -> Result<(), Error> {
        for srv in servers.iter() {
            if !srv.is_allowed_by(&self.agent_capabilities.mcp_capabilities) {
                return Err(Error::Unsupported);
            }
        }
        Ok(())
    }

    async fn call_rpc<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
        deadline: Deadline,
    ) -> Result<T, Error> {
        let req_id = self.next_request_id();
        let frame = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params,
        });
        self.write_json(&frame, deadline).await?;
        loop {
            let msg = self.read_json(deadline).await?;
            // Check if this is the response to our pending RPC.
            if msg.get("method").is_none() && msg.get("id").is_some() {
                let id: JsonRpcId =
                    serde_json::from_value(msg.get("id").cloned().unwrap_or(Value::Null))
                        .map_err(|_| Error::Envelope)?;
                if id == req_id {
                    if let Some(err) = msg.get("error") {
                        let parsed: JsonRpcError =
                            serde_json::from_value(err.clone()).map_err(|_| Error::Envelope)?;
                        return Err(Error::from_rpc(parsed.code, parsed.message));
                    }
                    let result = msg.get("result").cloned().unwrap_or(Value::Null);
                    return serde_json::from_value(result).map_err(|_| Error::Envelope);
                }
            }
            if let Some(ev) = self.handle_incoming(msg, Some(&req_id)).await? {
                self.queued_events.push_back(ev);
            }
        }
    }

    async fn handle_incoming(
        &mut self,
        msg: Value,
        ignore_response_id: Option<&JsonRpcId>,
    ) -> Result<Option<SessionEvent>, Error> {
        // Response to an active `session/prompt` request
        if msg.get("method").is_none() && msg.get("id").is_some() {
            let id: JsonRpcId =
                serde_json::from_value(msg.get("id").cloned().unwrap_or(Value::Null))
                    .map_err(|_| Error::Envelope)?;
            if ignore_response_id == Some(&id) {
                return Ok(None);
            }
            if self.active_prompt_id.as_ref() == Some(&id) {
                self.active_prompt_id = None;
                self.phase = Phase::Open;
                if let Some(err) = msg.get("error") {
                    let parsed: JsonRpcError =
                        serde_json::from_value(err.clone()).map_err(|_| Error::Envelope)?;
                    return Err(Error::from_rpc(parsed.code, parsed.message));
                }
                let result = msg.get("result").cloned().unwrap_or(Value::Null);
                let resp: PromptResponse =
                    serde_json::from_value(result).map_err(|_| Error::Envelope)?;
                return Ok(Some(SessionEvent::PromptCompleted(resp)));
            }
            return Ok(None);
        }

        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .ok_or(Error::Envelope)?
            .to_owned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let id = msg
            .get("id")
            .cloned()
            .filter(|v| !v.is_null())
            .map(serde_json::from_value::<JsonRpcId>)
            .transpose()
            .map_err(|_| Error::Envelope)?;

        match (method.as_str(), id) {
            // ---- Notifications (no id) ----
            (methods::SESSION_UPDATE, None) => {
                let sid = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let update_val = params.get("update").cloned().unwrap_or(Value::Null);
                let update = SessionUpdate::parse(update_val)?;
                match &update {
                    SessionUpdate::CurrentModeUpdate { current_mode_id } => {
                        if let Some(modes) = self.modes.as_mut() {
                            modes.current_mode_id = current_mode_id.clone();
                        }
                    }
                    SessionUpdate::ConfigOptionUpdate { config_options } => {
                        self.config_options = config_options.clone();
                    }
                    _ => {}
                }
                Ok(Some(SessionEvent::Update {
                    session_id: sid,
                    update,
                }))
            }
            (methods::ELICITATION_COMPLETE, None) => {
                let n: CompleteElicitationNotification =
                    serde_json::from_value(params).map_err(|_| Error::Envelope)?;
                Ok(Some(SessionEvent::ElicitationComplete(n)))
            }
            (methods::CANCEL_REQUEST, None) => {
                let req_id: JsonRpcId = serde_json::from_value(
                    params.get("requestId").cloned().unwrap_or(Value::Null),
                )
                .map_err(|_| Error::Envelope)?;
                if let Some((orig_id, _)) = self.pending_inbound.remove(&req_id.as_key()) {
                    self.send_rpc_error(
                        &orig_id,
                        error_code::REQUEST_CANCELLED,
                        "request cancelled by agent",
                    )
                    .await?;
                }
                Ok(Some(SessionEvent::RequestCancelled { request_id: req_id }))
            }
            (_, None) => {
                // Unknown notification — ignore per JSON-RPC 2.0 / ACP extensibility.
                Ok(None)
            }

            // ---- Agent -> Client Requests (has id; MUST send a reply) ----
            (methods::SESSION_REQUEST_PERMISSION, Some(req_id)) => {
                let req: RequestPermissionRequest = match serde_json::from_value(params) {
                    Ok(r) => r,
                    Err(_) => {
                        self.send_rpc_error(
                            &req_id,
                            error_code::INVALID_PARAMS,
                            "invalid session/request_permission params",
                        )
                        .await?;
                        return Ok(None);
                    }
                };
                self.track_inbound(req_id.clone(), methods::SESSION_REQUEST_PERMISSION)?;
                Ok(Some(SessionEvent::PermissionRequest {
                    request_id: req_id,
                    request: req,
                }))
            }
            (methods::ELICITATION_CREATE, Some(req_id)) => {
                let req: CreateElicitationRequest = match serde_json::from_value(params) {
                    Ok(r) => r,
                    Err(_) => {
                        self.send_rpc_error(
                            &req_id,
                            error_code::INVALID_PARAMS,
                            "invalid elicitation/create params",
                        )
                        .await?;
                        return Ok(None);
                    }
                };
                self.track_inbound(req_id.clone(), methods::ELICITATION_CREATE)?;
                Ok(Some(SessionEvent::ElicitationRequest {
                    request_id: req_id,
                    request: req,
                }))
            }
            (methods::FS_READ_TEXT_FILE, Some(req_id)) => {
                let res = match (
                    self.fs.as_ref(),
                    serde_json::from_value::<ReadTextFileRequest>(params),
                ) {
                    (Some(fs), Ok(req)) => fs.read_text_file(req).await.map(|r| json!(r)),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "fs/read_text_file not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid fs/read_text_file params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (methods::FS_WRITE_TEXT_FILE, Some(req_id)) => {
                let res = match (
                    self.fs.as_ref(),
                    serde_json::from_value::<WriteTextFileRequest>(params),
                ) {
                    (Some(fs), Ok(req)) => fs.write_text_file(req).await.map(|()| json!({})),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "fs/write_text_file not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid fs/write_text_file params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (methods::TERMINAL_CREATE, Some(req_id)) => {
                let res = match (
                    self.terminals.as_mut(),
                    serde_json::from_value::<CreateTerminalRequest>(params),
                ) {
                    (Some(tm), Ok(req)) => tm.create(req).await.map(|r| json!(r)),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "terminal/create not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid terminal/create params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (methods::TERMINAL_OUTPUT, Some(req_id)) => {
                let res = match (
                    self.terminals.as_ref(),
                    serde_json::from_value::<TerminalIdRequest>(params),
                ) {
                    (Some(tm), Ok(req)) => tm.output(req).await.map(|r| json!(r)),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "terminal/output not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid terminal/output params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (methods::TERMINAL_WAIT_FOR_EXIT, Some(req_id)) => {
                let res = match (
                    self.terminals.as_ref(),
                    serde_json::from_value::<TerminalIdRequest>(params),
                ) {
                    (Some(tm), Ok(req)) => tm.wait_for_exit(req).await.map(|r| json!(r)),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "terminal/wait_for_exit not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid terminal/wait_for_exit params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (methods::TERMINAL_KILL, Some(req_id)) => {
                let res = match (
                    self.terminals.as_ref(),
                    serde_json::from_value::<TerminalIdRequest>(params),
                ) {
                    (Some(tm), Ok(req)) => tm.kill(req).await.map(|()| json!({})),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "terminal/kill not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid terminal/kill params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (methods::TERMINAL_RELEASE, Some(req_id)) => {
                let res = match (
                    self.terminals.as_mut(),
                    serde_json::from_value::<TerminalIdRequest>(params),
                ) {
                    (Some(tm), Ok(req)) => tm.release(req).await.map(|()| json!({})),
                    (None, _) => Err(JsonRpcError {
                        code: error_code::METHOD_NOT_FOUND,
                        message: "terminal/release not supported".to_owned(),
                        data: None,
                    }),
                    (_, Err(_)) => Err(JsonRpcError {
                        code: error_code::INVALID_PARAMS,
                        message: "invalid terminal/release params".to_owned(),
                        data: None,
                    }),
                };
                self.send_rpc_result(&req_id, res).await?;
                Ok(None)
            }
            (_, Some(req_id)) => {
                self.send_rpc_error(
                    &req_id,
                    error_code::METHOD_NOT_FOUND,
                    &format!("unsupported client method: {method}"),
                )
                .await?;
                Ok(None)
            }
        }
    }

    fn track_inbound(&mut self, id: JsonRpcId, method: &str) -> Result<(), Error> {
        if self.pending_inbound.len() >= MAX_PENDING_AGENT_REQUESTS {
            return Err(Error::Capacity);
        }
        self.pending_inbound.insert(
            id.as_key(),
            (
                id,
                PendingInbound {
                    method: method.to_owned(),
                },
            ),
        );
        Ok(())
    }

    async fn send_rpc_result(
        &mut self,
        id: &JsonRpcId,
        res: Result<Value, JsonRpcError>,
    ) -> Result<(), Error> {
        let frame = match res {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        };
        let deadline = self.effective_deadline(Some(self.limits.rpc_timeout));
        self.write_json(&frame, deadline).await
    }

    async fn send_rpc_error(
        &mut self,
        id: &JsonRpcId,
        code: i64,
        message: &str,
    ) -> Result<(), Error> {
        self.send_rpc_result(
            id,
            Err(JsonRpcError {
                code,
                message: message.to_owned(),
                data: None,
            }),
        )
        .await
    }

    async fn write_json(&mut self, value: &Value, deadline: Deadline) -> Result<(), Error> {
        if self.phase == Phase::Closed {
            return Err(Error::Closed);
        }
        let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Input)?;
        if bytes.len() + 1 > self.limits.max_frame_bytes {
            return Err(Error::Capacity);
        }
        bytes.push(b'\n');
        let write = async {
            self.stdin
                .write_all(&bytes)
                .await
                .map_err(|e| Error::Io(e.kind()))?;
            self.stdin.flush().await.map_err(|e| Error::Io(e.kind()))
        };
        tokio::select! {
            biased;
            _ = deadline.wait() => { self.close(); Err(Error::Timeout) }
            res = write => res,
        }
    }

    async fn read_json(&mut self, deadline: Deadline) -> Result<Value, Error> {
        let line = self.read_line_bytes(deadline).await?;
        let val = crate::json::parse(&line)?;
        if !val.is_object() {
            return Err(Error::Envelope);
        }
        Ok(val)
    }

    async fn read_line_bytes(&mut self, deadline: Deadline) -> Result<Vec<u8>, Error> {
        let mut partial_started: Option<Instant> = None;
        loop {
            if let Some(pos) = self.read_buf.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.read_buf.drain(..=pos).collect();
                if line.last() == Some(&b'\n') {
                    line.pop();
                }
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.is_empty() {
                    partial_started = None;
                    continue;
                }
                return Ok(line);
            }
            if !self.read_buf.is_empty() && partial_started.is_none() {
                partial_started = Some(Instant::now());
            }
            let effective = match partial_started {
                Some(t) => deadline.limit(t + self.limits.partial_frame_timeout),
                None => deadline,
            };
            let mut out_chunk = [0u8; 8192];
            let mut err_chunk = [0u8; 4096];
            if let Some(stderr) = self.stderr.as_mut() {
                tokio::select! {
                    biased;
                    _ = effective.wait() => return Err(Error::Timeout),
                    res = self.stdout.read(&mut out_chunk) => {
                        let n = res.map_err(|e| Error::Io(e.kind()))?;
                        if n == 0 {
                            return if self.read_buf.is_empty() { Err(Error::Closed) } else { Err(Error::UnexpectedEof) };
                        }
                        if self.read_buf.len() + n > self.limits.max_frame_bytes {
                            self.close();
                            return Err(Error::Capacity);
                        }
                        self.read_buf.extend_from_slice(&out_chunk[..n]);
                    }
                    res = stderr.read(&mut err_chunk) => {
                        match res {
                            Ok(0) | Err(_) => { self.stderr = None; }
                            Ok(n) => self.push_stderr(&err_chunk[..n]),
                        }
                    }
                }
            } else {
                tokio::select! {
                    biased;
                    _ = effective.wait() => return Err(Error::Timeout),
                    res = self.stdout.read(&mut out_chunk) => {
                        let n = res.map_err(|e| Error::Io(e.kind()))?;
                        if n == 0 {
                            return if self.read_buf.is_empty() { Err(Error::Closed) } else { Err(Error::UnexpectedEof) };
                        }
                        if self.read_buf.len() + n > self.limits.max_frame_bytes {
                            self.close();
                            return Err(Error::Capacity);
                        }
                        self.read_buf.extend_from_slice(&out_chunk[..n]);
                    }
                }
            }
        }
    }

    fn push_stderr(&mut self, bytes: &[u8]) {
        self.stderr_buf.extend_from_slice(bytes);
        if self.stderr_buf.len() > STDERR_CAP {
            let excess = self.stderr_buf.len() - STDERR_CAP;
            self.stderr_buf.drain(..excess);
        }
    }
}

#[cfg(test)]
mod activity_tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncWriteExt, duplex, empty, sink};

    #[tokio::test(start_paused = true)]
    async fn acp_turn_read_follows_renewal_and_refuses_expiry() {
        let (out, mut provider) = duplex(1024);
        let mut driver =
            SessionDriver::new(out, sink(), empty(), Limits::default(), Default::default())
                .unwrap();
        let start = Instant::now();
        let lease = Arc::new(Mutex::new(start + Duration::from_secs(2)));
        let clock = lease.clone();
        driver
            .restrict_activity(Arc::new(move || Some(*clock.lock().unwrap())))
            .unwrap();
        let progress = async {
            tokio::time::sleep_until(start + Duration::from_secs(1)).await;
            *lease.lock().unwrap() = start + Duration::from_secs(5);
            tokio::time::sleep_until(start + Duration::from_secs(3)).await;
            provider.write_all(b"{}\n").await.unwrap();
        };
        let (frame, ()) = tokio::join!(driver.read_turn_event(Deadline::UNBOUNDED), progress);
        assert_eq!(frame.unwrap(), json!({}));
        assert_eq!(
            driver.read_turn_event(Deadline::UNBOUNDED).await,
            Err(Error::Timeout)
        );
    }
}
