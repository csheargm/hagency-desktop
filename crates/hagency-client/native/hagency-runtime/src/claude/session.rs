//! One native conversation stream. Task, approval and cleanup authority belong to the host.
mod control;
mod interrupt;
mod io;
mod lifecycle;
mod observation;
mod questions;
mod room_mcp;
mod steer;
mod task_mcp;
mod usage;
mod version;
mod missing_resume;
use super::{ControlOutcome, EventKind, Message};
pub use control::{
    ApprovalControlPolicy, ControlUpdate, DENIED, PermissionDecision, PreparedApproval, UNANSWERED,
    PreparedUpdate,
};
pub use interrupt::{InterruptReceipt, InterruptUpdate, PreparedInterrupt};
pub use io::{Limits, StderrSnapshot, Termination, WriteProgress};
pub use observation::{
    CompletionReceipt, Observation, ObservationKind, ObservationSource, join_answer,
};
pub use room_mcp::{PreparedRoomReply, RoomToolRequest};
pub use steer::{PreparedSteer, SteerState, SteerUpdate};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
pub use usage::{UsageCounts, UsageCoverage, UsageDiagnostics, UsageEvidence};

const INITIALIZE_ID: &str = "hagency-claude-initialize-1";
// These IDs are retained for replay detection. Stream observations retain only
// their latest receipt and must not share this cumulative storage bound.
const MAX_CALLBACK_IDS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("invalid Claude question or answer data")]
    Malformed,
    #[error("invalid Claude session limits")]
    Configuration,
    #[error("invalid Claude session state")]
    State,
    #[error("Claude session is closed")]
    Closed,
    #[error("Claude session operation was cancelled")]
    Cancelled,
    #[error("Claude session deadline exceeded")]
    Timeout,
    #[error("Claude session IO failed ({0})")]
    Io(&'static str),
    #[error("Claude session peer closed")]
    PeerEof,
    #[error("Claude session capacity exceeded")]
    Capacity,
    #[error("Claude session protocol failed: {0}")]
    Protocol(super::Error),
    #[error("Claude native resume context is missing before input")]
    MissingResume,
    #[error("Claude initialization was refused")]
    Refused,
    #[error("Claude CLI version is missing or older than 2.1.322")]
    UnsupportedVersion,
    #[error("Claude session identity or control response mismatch")]
    Identity,
    #[error("Claude permission request is cancelled or already answered")]
    PermissionUnavailable,
    #[error("Claude scoped task helper was not connected with its exact tool inventory")]
    TaskWriterStartup,
    #[error("Claude room tools were not connected with their exact inventory")]
    RoomToolStartup,
    #[error("Claude room tool request is cancelled or already answered")]
    RoomToolUnavailable,
    #[error("Claude session was closed by its host")]
    HostClosed,
}
impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        Self::Protocol(error)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    New,
    Initializing,
    Ready,
    Running,
    ResultObserved,
    Closed,
}

/// Private payloads deliberately have no Debug/Serialize projection. The caller
/// owns these streams; only OwnedClaudeSession separately owns a process.
pub struct SessionDriver<R, W, E> {
    wire: io::Wire<R, W, E>,
    phase: Phase,
    session_id: Option<String>,
    prelude_session_id: Option<String>,
    completion: lifecycle::Completion,
    continuous: bool,
    awaiting_init: bool,
    /// The input being run is the owner's slash command, not a prompt.
    owner_command: bool,
    /// That command reported that it emptied the conversation.
    conversation_reset: bool,
    /// The session a frame before init named after that report: the
    /// conversation the reset opened.
    opened_session_id: Option<String>,
    prompt_id: Option<String>,
    prompt_started: bool,
    control: control::State,
    interrupt: interrupt::State,
    source: Arc<()>,
    account: Option<super::account::Metadata>,
    injected_account: Option<super::account::AccountBinding>,
    observations: observation::State,
    task_mcp: Option<super::TaskMcp>,
    task_mcp_attempted: bool,
    room_mcp: Option<room_mcp::State>,
}
impl<R, W, E> SessionDriver<R, W, E> {
    pub(crate) fn bind_injected_account(
        &mut self,
        binding: &super::account::AccountBinding,
    ) -> Result<(), Error> {
        binding.check()?;
        if self.phase != Phase::New || self.injected_account.is_some() {
            return Err(Error::State);
        }
        self.injected_account = Some(binding.clone());
        Ok(())
    }
    fn account_matches(&self, binding: &super::account::AccountBinding) -> bool {
        self.account
            .as_ref()
            .is_some_and(|metadata| match &self.injected_account {
                Some(injected) => {
                    injected.provider_digest() == binding.provider_digest()
                        && metadata.matches_injected(binding)
                }
                None => metadata.matches(binding),
            })
    }
    pub(crate) fn attach_shared_activity(
        &mut self,
        activity: Arc<dyn Fn() -> Option<tokio::time::Instant> + Send + Sync>,
    ) -> Result<(), Error> {
        if self.phase != Phase::Ready {
            return Err(Error::State);
        }
        self.wire.attach_activity(activity)
    }
    pub(crate) fn qualify_account(
        &self,
        binding: &super::account::AccountBinding,
    ) -> Result<super::account::AccountObservation, Error> {
        binding.check()?;
        if self.phase != Phase::Ready || !self.account_matches(binding) {
            return Err(Error::Identity);
        }
        Ok(super::account::AccountObservation {
            source: self.source.clone(),
            binding: binding.clone(),
        })
    }
    pub(crate) fn matches_account_observation(
        &self,
        receipt: &super::account::AccountObservation,
    ) -> bool {
        self.phase != Phase::Closed
            && Arc::ptr_eq(&self.source, &receipt.source)
            && self.account_matches(&receipt.binding)
    }
    pub fn new(stdout: R, stdin: W, stderr: E, limits: Limits) -> Result<Self, Error> {
        Ok(Self {
            wire: io::Wire::new(stdout, stdin, stderr, limits)?,
            phase: Phase::New,
            session_id: None,
            prelude_session_id: None,
            completion: Default::default(),
            continuous: false,
            awaiting_init: false,
            owner_command: false,
            conversation_reset: false,
            opened_session_id: None,
            prompt_id: None,
            prompt_started: false,
            control: control::State::default(),
            interrupt: Default::default(),
            source: Arc::new(()),
            account: None,
            injected_account: None,
            observations: Default::default(),
            task_mcp: None,
            task_mcp_attempted: false,
            room_mcp: None,
        })
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn ignored_frames(&self) -> u64 {
        self.wire.ignored_frames()
    }
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }
    /// The startup failed, for whatever reason, before any prompt byte was
    /// written. It is not evidence about the saved context.
    pub(crate) fn failed_before_prompt(&self) -> bool {
        self.phase == Phase::Closed && !self.prompt_started && self.wire.termination().is_some()
    }
    /// The native CLI itself reported, before any input, that the pinned
    /// resume context does not exist. A timeout, refusal, exit or unexpected
    /// frame during startup says nothing about the saved context.
    pub(crate) fn resume_missing_before_prompt(&self) -> bool {
        self.phase == Phase::Closed
            && !self.prompt_started
            && self
                .wire
                .termination()
                .is_some_and(|t| t.cause == Error::MissingResume)
    }
    /// Pin the CLI's explicit resume argument before initialization or input.
    /// The original system/init must report this same native identity.
    pub(crate) fn expect_resume(&mut self, id: &str) -> Result<(), Error> {
        if self.phase != Phase::New
            || self.session_id.is_some()
            || id.is_empty()
            || id.starts_with('-')
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::Identity);
        }
        self.session_id = Some(id.to_owned());
        Ok(())
    }
    pub fn termination(&self) -> Option<&Termination> {
        self.wire.termination()
    }
    pub fn write_progress(&self) -> Option<WriteProgress> {
        self.wire.write_progress()
    }
    pub fn stderr_snapshot(&self) -> StderrSnapshot {
        self.wire.stderr_snapshot()
    }
    pub fn close(&mut self) {
        self.fail(Error::HostClosed);
    }
    fn fail(&mut self, error: Error) {
        self.phase = Phase::Closed;
        self.observations.retire();
        self.control.clear();
        self.room_mcp = None;
        self.wire.close(error);
    }
    fn observe(&mut self, message: &Message, received: tokio::time::Instant) -> Result<(), Error> {
        let mut continues = false;
        match message {
            Message::Event {
                session_id,
                kind,
                payload,
            } => {
                let init = *kind == EventKind::System && payload["subtype"] == "init";
                match &self.session_id {
                    bound if init && self.awaiting_init => {
                        // The owner's `/clear` ends the conversation: the CLI
                        // said so under the session it was resumed with, and
                        // this init opens the next one. Nothing else may
                        // change the session a turn is bound to.
                        let reset = self.conversation_reset;
                        if (!reset && bound.as_ref().is_some_and(|id| id != session_id))
                            || self
                                .prompt_id
                                .as_ref()
                                .is_some_and(|id| !lifecycle::correlated(payload, id))
                        {
                            return Err(Error::Identity);
                        }
                        if !reset
                            && self
                                .prelude_session_id
                                .as_ref()
                                .is_some_and(|id| id != session_id)
                        {
                            return Err(Error::Identity);
                        }
                        // Frames before this init already named the
                        // conversation the reset opened: init is its init.
                        if self
                            .opened_session_id
                            .as_ref()
                            .is_some_and(|id| id != session_id)
                        {
                            return Err(Error::Identity);
                        }
                        self.session_id = Some(session_id.clone());
                        self.awaiting_init = false;
                        self.completion.judge_start();
                        self.wire.read_resets(false);
                    }
                    Some(bound) if bound == session_id && !init && !self.awaiting_init => {}
                    Some(bound) if bound == session_id && init && !self.awaiting_init => {
                        if !self.completion.begin_steer_cycle(payload)? {
                            self.completion.begin_background_response(payload)?;
                        }
                    }
                    _ => return Err(Error::Identity),
                }
                if *kind == EventKind::CommandLifecycle {
                    let stopped = self.interrupt_receipt().is_some_and(|r| r.accepted());
                    self.completion
                        .steers
                        .lifecycle(payload, &self.wire, stopped)?;
                    self.completion
                        .note_command(payload, self.prompt_id.as_deref());
                }
                if *kind == EventKind::Result
                    && self
                        .prompt_id
                        .as_ref()
                        .is_some_and(|id| !self.completion.correlate(payload, id))
                    && !self.completion.background_result(payload)
                {
                    return Err(Error::Identity);
                }
                self.completion.observe(*kind, payload)?;
                if *kind == EventKind::Result {
                    continues = self.completion.continues_answer();
                    let stop = if self.is_interrupting() {
                        Some(self.interrupt.started_request_id().ok_or(Error::State)?)
                    } else {
                        None
                    };
                    self.completion.observe_result_stop(stop);
                }
            }
            Message::Permission { request_id, .. } => {
                if self.session_id.is_none()
                    || self.awaiting_init
                    || self.room_mcp.as_ref().is_some_and(|s| s.seen(request_id))
                {
                    return Err(Error::Identity);
                }
                self.control.admit(message, received, &self.wire)?;
            }
            Message::Mcp { .. } => self.admit_room_request(message, received)?,
            Message::ControlCancel { request_id } => {
                if self
                    .room_mcp
                    .as_ref()
                    .is_some_and(|state| state.seen(request_id))
                {
                    self.room_mcp
                        .as_mut()
                        .ok_or(Error::State)?
                        .cancel(request_id)?;
                } else {
                    self.control.cancel(request_id)?;
                }
            }
            Message::ControlResponse {
                request_id,
                outcome,
            } => {
                if let Some(steer) = self.interrupt.observe(request_id, outcome, &self.wire)? {
                    self.completion.steers.cancelled(&steer)?;
                }
            }
        }
        if let Some(receipt) = self.interrupt_receipt().filter(|r| r.accepted()) {
            let id = receipt.request_id().to_owned();
            self.completion.accepted_stop(&id);
        }
        if self.completion.finished() && !self.interrupt.pending() {
            self.phase = Phase::ResultObserved;
        }
        self.control.observed();
        self.observations.accept(
            message,
            self.session_id.as_deref().ok_or(Error::Identity)?,
            self.completion.snapshot_requested(),
            continues,
        )?;
        Ok(())
    }
}
/// Metadata that may precede the initialize response: the kinds a retained
/// idle process may also emit before its next input. It reports no model,
/// tool or command activity and binds no identity. Everything else there,
/// including any other session state, still ends the session.
fn startup_metadata(kind: EventKind, payload: &serde_json::Value) -> bool {
    match kind {
        EventKind::AuthStatus | EventKind::RateLimit => true,
        EventKind::System => {
            payload["subtype"] == "ui_invalidate"
                || (payload["subtype"] == "session_state_changed" && payload["state"] == "idle")
                || hook_report(payload)
        }
        _ => false,
    }
}
/// The native CLI reports a hook from the account's own settings as `system`
/// frames: its start, its progress and its result. A session-start hook is
/// reported before the initialize response. The frames describe the owner's
/// configuration at work; they carry no model output, usage or authority, and
/// their text is never read here.
fn hook_report(payload: &serde_json::Value) -> bool {
    matches!(
        payload["subtype"].as_str(),
        // `commands_changed` is the CLI re-listing the owner's slash commands and skills
        // (plugins load after start-up, and again when an MCP server is added). It names
        // no tool, usage or authority, and the list is never read here.
        Some("hook_started" | "hook_progress" | "hook_response" | "commands_changed")
    )
}
struct Operation<'a, R, W, E> {
    driver: &'a mut SessionDriver<R, W, E>,
    finished: bool,
}
impl<'a, R, W, E> Operation<'a, R, W, E> {
    fn new(driver: &'a mut SessionDriver<R, W, E>, expected: Phase) -> Result<Self, Error> {
        if driver.phase == Phase::Closed {
            return Err(Error::Closed);
        }
        if driver.phase != expected {
            driver.fail(Error::State);
            return Err(Error::State);
        }
        Ok(Self {
            driver,
            finished: false,
        })
    }
    fn finish<T>(mut self, result: Result<T, Error>) -> Result<T, Error> {
        if let Err(error) = result {
            self.driver.fail(error);
        }
        self.finished = true;
        result
    }
}
impl<R, W, E> Drop for Operation<'_, R, W, E> {
    fn drop(&mut self) {
        if !self.finished {
            self.driver.fail(Error::Cancelled);
        }
    }
}
impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin, E: AsyncRead + Unpin> SessionDriver<R, W, E> {
    pub async fn initialize(&mut self) -> Result<(), Error> {
        let operation = Operation::new(self, Phase::New)?;
        operation.driver.phase = Phase::Initializing;
        let result = operation.driver.initialize_inner().await;
        operation.finish(result)
    }
    async fn initialize_inner(&mut self) -> Result<(), Error> {
        // One response deadline covers the write and read, not one per event.
        let until = self.wire.event_deadline();
        self.wire
            .send(super::initialize(INITIALIZE_ID)?, until)
            .await?;
        for _ in 0..64 {
            match self.wire.next(until).await?.message {
                // Native2.1.321 can invalidate its UI before acknowledging
                // initialization, even in stream-json mode. Such a frame binds
                // no session, usage or authority and never extends the deadline.
                Message::Event { kind, payload, .. } if startup_metadata(kind, &payload) => {
                    self.wire.ignored_metadata();
                }
                Message::ControlResponse {
                    request_id,
                    outcome,
                } if request_id == INITIALIZE_ID => {
                    return match outcome {
                        ControlOutcome::Success(value) => {
                            // The native initialize response precedes all model input.
                            // Do not guess a protocol generation from executable name.
                            version::check(&value["claude_code_version"])?;
                            // Missing identity metadata does not prevent personal
                            // execution. A shared account qualification requires it.
                            self.account = super::account::Metadata::read(&value["account"]);
                            self.phase = Phase::Ready;
                            Ok(())
                        }
                        ControlOutcome::Refused => Err(Error::Refused),
                    };
                }
                Message::Event {
                    session_id,
                    kind: EventKind::Result,
                    payload,
                } if missing_resume::exact(self.session_id.as_deref(), &session_id, &payload) => {
                    return Err(Error::MissingResume);
                }
                _ => return Err(Error::Identity),
            }
        }
        Err(Error::Capacity)
    }
    /// Hook reports that were read together with the frame the last operation
    /// ended on, for example a session-start hook that finished as the CLI
    /// answered `initialize`. They are metadata (see `hook_report`). The
    /// callers' rule that no other input may be waiting is unchanged: any
    /// other buffered frame is still refused.
    pub(super) async fn pass_buffered_hook_reports(&mut self) -> Result<(), Error> {
        let until = self.wire.event_deadline();
        for _ in 0..16 {
            if !self.wire.has_buffered_input() {
                return Ok(());
            }
            match self.wire.next(until).await?.message {
                Message::Event {
                    kind: EventKind::System,
                    payload,
                    ..
                } if hook_report(&payload) => {}
                _ => return Err(Error::Identity),
            }
        }
        Err(Error::Capacity)
    }
    /// Flushed stdin only: neither execution acknowledgement nor a task receipt.
    pub async fn prompt(&mut self, text: &str) -> Result<WriteProgress, Error> {
        let operation = Operation::new(self, Phase::Ready)?;
        let result = operation.driver.prompt_inner(text, false).await;
        operation.finish(result)
    }
    /// A slash command of the account's owner, written as it is: no host line
    /// and no task guidance before it, so the CLI runs it as a command. The
    /// turn that follows is read like any other.
    pub async fn owner_command(&mut self, text: &str) -> Result<WriteProgress, Error> {
        let operation = Operation::new(self, Phase::Ready)?;
        let result = operation.driver.prompt_inner(text, true).await;
        operation.finish(result)
    }
    async fn prompt_inner(&mut self, text: &str, command: bool) -> Result<WriteProgress, Error> {
        self.pass_buffered_hook_reports().await?;
        if self.wire.has_buffered_input() {
            return Err(Error::Identity);
        }
        if text.is_empty() || text.len() > super::MAX_TEXT_BYTES {
            return Err(Error::Protocol(super::Error::Input));
        }
        let bytes = if command {
            super::owner_command(text, self.session_id.as_deref())?
        } else {
            let guided = self.task_mcp.as_ref().map(|helper| {
                format!("{}\n\nAssigned task input:\n{}", helper.guidance(), text)
            });
            super::prompt(
                guided.as_deref().unwrap_or(text),
                self.session_id.as_deref(),
            )?
        };
        let bytes = if self.continuous {
            let id = lifecycle::prompt_id();
            let mut value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| Error::State)?;
            value["uuid"] = id.clone().into();
            self.prompt_id = Some(id);
            super::encode(value)?
        } else {
            bytes
        };
        self.awaiting_init = true;
        self.owner_command = command;
        self.conversation_reset = false;
        self.opened_session_id = None;
        self.wire.read_resets(command);
        // Set before entering the writer: even a cancelled partial write can
        // have delivered model input and must never authorize fresh replay.
        self.prompt_started = true;
        self.phase = Phase::Running;
        self.wire.send(bytes, self.wire.event_deadline()).await
    }
    /// Observations alone authorize no reply. The execution host binds them to
    /// the admitted call and handles each original private approval request.
    pub async fn next_message(&mut self) -> Result<Message, Error> {
        let operation = Operation::new(self, Phase::Running)?;
        let result = operation.driver.next_inner().await;
        operation.finish(result)
    }
    async fn next_inner(&mut self) -> Result<Message, Error> {
        let mut deadline = self.callback_deadline()?;
        // The CLI reports init for a local command only when the command has
        // finished, and a command may take long: `/cost` on a subscription
        // sign-in asks the account service first (27 s measured with CLI
        // 2.1.322, more than a minute seen). The frame wait would end that
        // turn as a protocol failure. Until its init the command is bounded
        // by the session lifetime, like the turn it is. No approval, stop or
        // added message can be pending before init.
        if self.awaiting_init && self.owner_command {
            deadline = crate::deadline::Deadline::UNBOUNDED;
        }
        // Current Claude emits command/state metadata before system/init. It
        // carries no usage or approval authority: bind its ID to the eventual
        // init, retain the same deadline, and keep init as observation one.
        for _ in 0..64 {
            let received = self.wire.next(deadline).await?;
            if self.observe_prelude(&received.message)? {
                continue;
            }
            self.observe(&received.message, received.at)?;
            return Ok(received.message);
        }
        Err(Error::Capacity)
    }
    // Ordinary reads and cooperative control reads must admit exactly the
    // same pre-init metadata, including the native /usage query after child
    // work finishes. Metadata never becomes usage or callback authority.
    // A hook of the account's own settings may be reported here too, bound to
    // the same session as the init that follows.
    fn observe_prelude(&mut self, message: &Message) -> Result<bool, Error> {
        let Message::Event {
            session_id,
            kind,
            payload,
        } = message
        else {
            return Ok(false);
        };
        let command = self.awaiting_init && self.owner_command;
        if *kind == EventKind::ConversationReset {
            if !command {
                // Read for the owner's command only. Anywhere else it stays
                // what it was before this frame was known: not read. A
                // session that then changes still ends at its init.
                self.wire.ignored_metadata();
                return Ok(true);
            }
            // This command's reset of this session, or not a reset to act on.
            if self
                .prompt_id
                .as_ref()
                .is_some_and(|id| payload["user_message_uuid"] != id.as_str())
            {
                return Err(Error::Identity);
            }
        }
        if self.awaiting_init && *kind == EventKind::CommandLifecycle {
            self.completion
                .note_command(payload, self.prompt_id.as_deref());
        }
        // A local command reports its own progress before init (`/compact`:
        // status frames; `/clear`: the emptied task list). For the owner's
        // command such a frame is metadata like the ones below: no usage, no
        // approval and no answer can precede init.
        if self.awaiting_init
            && (*kind == EventKind::CommandLifecycle
                || *kind == EventKind::ConversationReset
                || (*kind == EventKind::System
                    && (payload["subtype"] == "session_state_changed"
                        || hook_report(payload)
                        || (command && payload["subtype"] != "init"))))
        {
            if let Some(opened) = &self.opened_session_id {
                // Once a frame named the new conversation, the old one is
                // over: nothing more is read under it.
                if opened != session_id || *kind == EventKind::ConversationReset {
                    return Err(Error::Identity);
                }
                return Ok(true);
            }
            if self
                .prelude_session_id
                .as_ref()
                .is_some_and(|id| id != session_id)
                || self.session_id.as_ref().is_some_and(|id| id != session_id)
            {
                // After the owner's reset the CLI already speaks for the
                // conversation it opened: a session-start hook of the
                // account's own settings is reported under the new id, before
                // init (CLI 2.1.323, offline capture 2026-11-13). The reset
                // itself comes under the session it ends, and without a reset
                // another session is a fault as before.
                if !(command && self.conversation_reset)
                    || *kind == EventKind::ConversationReset
                {
                    return Err(Error::Identity);
                }
                self.opened_session_id = Some(session_id.clone());
                return Ok(true);
            }
            self.prelude_session_id = Some(session_id.clone());
            self.conversation_reset |= *kind == EventKind::ConversationReset;
            return Ok(true);
        }
        Ok(false)
    }
    /// The owner's command of this turn emptied the conversation, and the
    /// session id is now the new conversation's. The host must move its saved
    /// pointer; true until the next input is written.
    pub fn conversation_reset(&self) -> bool {
        self.conversation_reset && !self.awaiting_init
    }
    /// The input of this turn was written as the owner's own command.
    pub fn owner_command_turn(&self) -> bool {
        self.owner_command
    }
}
