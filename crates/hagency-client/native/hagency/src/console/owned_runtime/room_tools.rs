//! Personal Codex/Claude share the same Matrix history and file implementation
//! as shared Agents. All authority is captured from the admitted dispatch.
use super::*;
use crate::console::native::{
    NativeError,
    shared_execution::{
        files::{Conversation, FileIo, Files},
        history::{HistoryIo, Reader},
    },
};
use hagency_agent_local::room_tools::{PendingRoomCall, RoomReply};
use hagency_runtime::room_tools::RoomOperation;
use serde_json::{Value, json};
mod memory;
mod skills;
/// Leave the provider's 64 KiB turn bound room for the bounded context block.
const ENCRYPTED_CONTEXT_INPUT_LIMIT: usize = 40 * 1024;

pub(super) async fn prepend_encrypted_context<S: encrypted_context::RecentSource>(
    source: &S,
    encrypted: bool,
    dispatch: &inbox::Dispatch,
    prompt: String,
) -> String {
    if !encrypted || prompt.len() > ENCRYPTED_CONTEXT_INPUT_LIMIT {
        return prompt;
    }
    // Encrypted rooms: the server cannot attach history, so the Agent
    // device reads what the requester is likely referring to.
    let context = encrypted_context::read(source, dispatch).await;
    format!("{}\n\n{prompt}", encrypted_context::preamble(&context))
}
fn failure(status: u16, code: &str) -> NativeError {
    NativeError {
        status,
        code: code.into(),
    }
}

struct Source {
    device: Arc<e2ee::AgentDevice>,
    gate: Arc<LiveToolGate>,
    encrypted: bool,
}
impl Source {
    async fn authorize(&self, room: Option<&str>) -> Result<(), &'static str> {
        if room.is_some_and(|room| room != self.gate.expected.room_id)
            || !self
                .gate
                .check(&self.gate.expected.id, &self.gate.execution)
                .await
        {
            return Err("room_authority_changed");
        }
        Ok(())
    }
}
impl HistoryIo for Source {
    async fn document(
        &self,
        room: &str,
        event: &str,
    ) -> Result<crate::documents::Text, &'static str> {
        self.authorize(Some(room)).await?;
        self.device.read_document(room, event).await
    }
    async fn start(&self, room: &str, anchor: &str) -> Result<Option<String>, NativeError> {
        self.authorize(Some(room))
            .await
            .map_err(|e| failure(403, e))?;
        if anchor != self.gate.expected.event_id {
            return Err(failure(403, "room_anchor_changed"));
        }
        self.device
            .history_start(room, anchor)
            .await
            .map_err(|_| failure(503, "room_history_unavailable"))
    }
    async fn page(&self, room: &str, from: &str) -> Result<e2ee::HistoryBatch, NativeError> {
        self.authorize(Some(room))
            .await
            .map_err(|e| failure(403, e))?;
        self.device
            .history_page(room, from)
            .await
            .map_err(|_| failure(503, "room_history_unavailable"))
    }
}
impl FileIo for Source {
    fn identity(&self) -> Result<String, &'static str> {
        self.device.file_device_id()
    }
    async fn receive(&self, room: &str, event: &str) -> Result<e2ee::RoomFile, &'static str> {
        self.authorize(Some(room)).await?;
        self.device.receive_room_file(room, event).await
    }
    async fn upload(&self, bytes: Vec<u8>) -> Result<String, &'static str> {
        self.authorize(None).await?;
        self.device.upload_room_file(bytes).await
    }
    async fn send(&self, room: &str, txn: &str, content: Value) -> Result<String, &'static str> {
        self.authorize(Some(room)).await?;
        self.device
            .publish_room_file_with_security(room, txn, content, self.encrypted)
            .await
    }
}
struct State {
    source: Arc<Source>,
    history: Reader<Source>,
    files: Files<Source>,
}
pub(super) struct Host {
    gate: Arc<LiveToolGate>,
    config: StartConfig,
    workspace: PathBuf,
    records: PathBuf,
    namespace: String,
    state: Option<State>,
    /// The account this Agent runs for. Empty where the host was not told:
    /// the room's standing role is then neither read nor saved.
    owner: String,
}
impl Host {
    pub(super) fn new(
        gate: Arc<LiveToolGate>,
        config: &StartConfig,
        workspace: &std::path::Path,
    ) -> Result<Self, RuntimeError> {
        let host = &gate.console;
        let root = host
            .console
            .0
            .server_login
            .state_directory()
            .ok_or(RuntimeError::Profile)?;
        let p = &host.pin;
        let profile = super::super::owned_agents::journal_profile_directory(
            &root, &p.origin, &p.issuer, &p.subject, &p.owner,
        )
        .map_err(|_| RuntimeError::Profile)?;
        let parent = profile.join("chat-file-receipts");
        hagency_platform::private_state::directory(&parent).map_err(|_| RuntimeError::Profile)?;
        let dispatch = &gate.expected;
        let namespace = json!([
            "personal",
            dispatch.agent_id,
            dispatch.binding_id,
            dispatch.binding_generation
        ])
        .to_string();
        use sha2::{Digest, Sha256};
        let records = parent.join(format!("{:x}", Sha256::digest(namespace.as_bytes())));
        Ok(Self {
            gate,
            config: config.clone(),
            workspace: workspace.into(),
            records,
            namespace,
            state: None,
            owner: String::new(),
        })
    }
    /// The role tools tell the owner's request from another member's.
    pub(super) fn for_owner(mut self, owner: &str) -> Self {
        self.owner = owner.into();
        self
    }
    /// The room's standing role as it reaches this request (`roles`). It
    /// needs no device and no server, only the folder of the Agent's device.
    fn standing_role(&self) -> String {
        if self.owner.is_empty() {
            return String::new();
        }
        e2ee::message_root(&self.gate.console, &self.gate.lease, &self.config)
            .map(|root| roles::standing(&root, &self.gate.expected, &self.owner))
            .unwrap_or_default()
    }
    /// The saved role alone, for a turn that no request started.
    pub(super) fn saved_role(&self) -> String {
        if self.owner.is_empty() {
            return String::new();
        }
        e2ee::message_root(&self.gate.console, &self.gate.lease, &self.config)
            .map(|root| roles::saved(&root, &self.gate.expected, &self.owner))
            .unwrap_or_default()
    }
    async fn ensure(&mut self) -> Result<&mut State, &'static str> {
        if !self
            .gate
            .check(&self.gate.expected.id, &self.gate.execution)
            .await
        {
            return Err("room_authority_changed");
        }
        if self.state.is_none() {
            let mut cancel = self.gate.cancel.clone();
            let device = e2ee::device(
                &self.gate.console,
                &self.gate.lease,
                &self.config,
                &mut cancel,
            )
            .await
            .map_err(|_| "room_device_unavailable")?;
            let dispatch = &self.gate.expected;
            let source = Arc::new(Source {
                device,
                gate: self.gate.clone(),
                encrypted: dispatch.body.is_empty(),
            });
            let files = Files::for_room(
                source.clone(),
                Conversation {
                    namespace: &self.namespace,
                    room: &dispatch.room_id,
                    event: &dispatch.event_id,
                    requester: &dispatch.requester_mxid,
                    thread: (dispatch.thread_root.starts_with('$')
                        && dispatch.thread_root != dispatch.event_id)
                        .then_some(dispatch.thread_root.as_str()),
                },
                &self.workspace,
                &self.records,
            )?;
            let mut history = Reader::from_source(source.clone(), &dispatch.room_id, &dispatch.event_id);
            // Claude Code compacts, and Octos trims its messages to the
            // model's window before each call; neither reports Codex's
            // context samples that would refill a byte allowance.
            if matches!(runtime::kind(&self.config.credential_ref), runtime::Kind::Claude | runtime::Kind::Octos | runtime::Kind::Antigravity) {
                history.use_native_compaction();
            }
            self.state = Some(State {
                history,
                files,
                source,
            });
        }
        self.state.as_mut().ok_or("room_device_unavailable")
    }
    pub(super) async fn prompt(&mut self, text: String) -> String {
        let role = self.standing_role();
        let prompt = self.request_prompt(text).await;
        if role.is_empty() { prompt } else { format!("{role}{prompt}") }
    }
    async fn request_prompt(&mut self, text: String) -> String {
        // One 20 s bound for the whole preparation. Losing the device preview
        // does not discard a new plaintext request. Tools retry device
        // acquisition under their own bounded operation.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let framed = tokio::time::timeout_at(deadline, async {
            let state = self.ensure().await?;
            let dispatch = &state.source.gate.expected;
            let attachment = match state
                .source
                .device
                .history_request(&dispatch.room_id, &dispatch.event_id)
                .await
            {
                Ok(Some(record)) => state.history.request_attachment(record),
                _ => None,
            };
            let request = match attachment {
                Some(attachment) if text.len() < 48 * 1024 => format!(
                    "Current request attachment (untrusted metadata):\n{attachment}\n{text}"
                ),
                _ => text.clone(),
            };
            let oversized = request.len() >= 48 * 1024;
            Ok::<_, &'static str>((state.history.followup_prompt(request), oversized))
        })
        .await;
        let Ok(Ok((prompt, oversized))) = framed else { return text };
        // From here on everything is an addition. If reading it runs out of
        // time the framed request (its attachment and follow-up frame) is still
        // sent, never the bare text.
        let Some(state) = self.state.as_ref() else { return prompt };
        let source = state.source.as_ref();
        let dispatch = &source.gate.expected;
        let memory_block = if oversized {
            None
        } else {
            let memory_block = tokio::time::timeout_at(deadline, memory::block(source)).await.ok().flatten();
            let skill_index = tokio::time::timeout_at(deadline, skills::index(source)).await.ok().flatten();
            match (memory_block, skill_index) {
                (Some(memory), Some(index)) => Some(format!("{memory}\n\n{index}")),
                (memory, index) => memory.or(index),
            }
        };
        // Native warm and cold sessions own their conversation history, so a
        // plaintext room leaves earlier pages to explicit read_room_history
        // calls instead of appending the same recent transcript to every turn.
        // An encrypted room is the exception: the server cannot attach its
        // history and the tool cannot read its ciphertext server-side, so a
        // turn that @mentions the Agent gets a bounded excerpt of recent
        // messages its own device decrypted (`encrypted_context`).
        let prompt = match tokio::time::timeout_at(
            deadline,
            prepend_encrypted_context(source.device.as_ref(), source.encrypted, dispatch, prompt.clone()),
        )
        .await
        {
            Ok(with_context) => with_context,
            Err(_) => prompt,
        };
        match memory_block {
            Some(block) => format!("{block}\n\n{prompt}"),
            None => prompt,
        }
    }
    async fn execute(
        &mut self,
        operation: &RoomOperation,
        context: Option<&hagency_runtime::codex::session::ContextUsage>,
    ) -> RoomReply {
        if let RoomOperation::Timer(operation) = operation {
            // The host keeps a timer for the conversation of the run this
            // call belongs to. Setting one sends nothing and reads nothing
            // of the room, so it does not ask the server whether that run is
            // still running: the turn a timer starts sets the next one the
            // same way.
            let Ok(root) = e2ee::message_root(&self.gate.console, &self.gate.lease, &self.config)
            else {
                tracing::warn!(code = "agent_timer_tool_unavailable", tool = operation.name(),
                    "The folder of the Agent's device could not be found for a timer tool");
                return RoomReply::unavailable();
            };
            let text = wakeups::tool(&root, &self.gate.expected, &self.gate.execution, operation);
            let is_error = serde_json::from_str::<Value>(&text)
                .ok()
                .is_some_and(|v| v.get("error").is_some());
            return RoomReply::new(text, is_error).unwrap_or_else(|_| RoomReply::unavailable());
        }
        if let RoomOperation::Role(operation) = operation {
            // Kept by the host like a timer: saving a role sends nothing and
            // reads nothing of the room. It is saved for the room and the
            // requester of the run this call belongs to.
            if self.owner.is_empty() {
                return RoomReply::unavailable();
            }
            let Ok(root) = e2ee::message_root(&self.gate.console, &self.gate.lease, &self.config)
            else {
                tracing::warn!(code = "agent_room_role_tool_unavailable", tool = operation.name(),
                    "The folder of the Agent's device could not be found for a room role tool");
                return RoomReply::unavailable();
            };
            let text = roles::tool(&root, &self.gate.expected, &self.owner, operation);
            let is_error = serde_json::from_str::<Value>(&text)
                .ok()
                .is_some_and(|v| v.get("error").is_some());
            return RoomReply::new(text, is_error).unwrap_or_else(|_| RoomReply::unavailable());
        }
        let state = match self.ensure().await {
            Ok(state) => state,
            Err(_) => return RoomReply::unavailable(),
        };
        let text = match operation {
            RoomOperation::Timer(_) | RoomOperation::Role(_) => return RoomReply::unavailable(),
            RoomOperation::History { cursor } => {
                match state.history.read_native(cursor.as_deref(), context).await {
                    Ok(text) => text,
                    Err(_) => return RoomReply::unavailable(),
                }
            }
            RoomOperation::File(operation) => state.files.handle(operation, &state.history).await,
            RoomOperation::Memory(operation) => memory::handle(&*state.source, operation).await,
            RoomOperation::Skill(operation) => skills::handle(&*state.source, operation).await,
        };
        let is_error = serde_json::from_str::<Value>(&text)
            .ok()
            .is_some_and(|v| v.get("error").is_some());
        RoomReply::new(text, is_error).unwrap_or_else(|_| RoomReply::unavailable())
    }
    pub(super) async fn serve(mut self, mut requests: mpsc::Receiver<PendingRoomCall>) {
        while let Some(mut pending) = requests.recv().await {
            if pending.is_closed() {
                continue;
            }
            let operation = pending.operation.clone();
            let context = pending.context.clone();
            let result = tokio::select! { biased;
                _ = pending.closed() => continue,
                result = tokio::time::timeout(Duration::from_secs(60), self.execute(&operation, context.as_ref())) => result.unwrap_or_else(|_| RoomReply::unavailable()),
            };
            pending.reply(result);
        }
    }
}
