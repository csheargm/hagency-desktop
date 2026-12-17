//! One isolated Google Antigravity (`agy acp --stdio`) process, one original
//! admitted shared-pool call, and its Matrix bridge.
use super::claude_run::{
    authority::{Active, Claimed, Live},
    bridge::{self, Matrix},
};
use super::*;
use crate::console::lifecycle::DrainFailure;
use hagency_agent_local::{
    codex,
    runtime::{antigravity_turn, claude_turn},
};
use hagency_runtime::{
    acp::schema::{NewSessionRequest, StopReason, ToolCallInfo},
    antigravity::{self, HostToolDecision, SharedAntigravityPolicy},
    owned::{AntigravityUsageEvidence, ManagedProcessState, OwnedAntigravitySession},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio::sync::{oneshot, watch};

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    registry: OwnerResourceRegistry,
    claimed: Claimed,
    mut launch: launch::AntigravityLaunch,
    io: Io,
    until: Instant,
    mut cancel: watch::Receiver<bool>,
    sender: oneshot::Sender<Result<SharedExecutionProgress, NativeError>>,
    telemetry: crate::console::native::telemetry::OwnerTelemetry,
) -> Result<(), DrainFailure> {
    let mut sender = Some(sender);
    let session = guarded(&mut cancel, until, || {
        prepare_session(&claimed, &io, &launch, until)
    })
    .await;
    let session = match session {
        Ok(session) => session,
        Err(error) => {
            let _ = sender.take().unwrap().send(Err(error));
            return Err(DrainFailure::Unknown);
        }
    };
    let project = match session.route_room() {
        Some(room) if launch.policy.tools() => super::project_folder::for_room(&io, room).await,
        _ => None,
    };
    if let Err(error) = launch.bind_scope(claimed.root(), session.storage_scope(), project) {
        let _ = sender.take().unwrap().send(Err(error));
        return Err(DrainFailure::Unknown);
    }
    let mut process = match launch.spawn() {
        Ok(process) => process,
        Err(error) => {
            let _ = sender.take().unwrap().send(Err(error));
            return Err(DrainFailure::Unknown);
        }
    };
    let initialized = guarded(&mut cancel, until, || async {
        io.check_running(claimed.root()).await?;
        launch.check()?;
        process
            .initialize()
            .await
            .map(|_| ())
            .map_err(|_| failure(409, "shared_execution_initialize_failed"))
    })
    .await;
    let authority = match process
        .shared_process_source()
        .map_err(|_| invalid())
        .and_then(|source| claimed.bind(source))
    {
        Ok(authority) => Arc::new(authority),
        Err(error) => {
            process.stop();
            let _ = sender.take().unwrap().send(Err(error));
            return Err(DrainFailure::Unknown);
        }
    };
    let setup = guarded(&mut cancel, until, || async {
        initialized?;
        io.check_running(authority.root()).await?;
        let observation = launch.qualify(&mut process)?;
        let (lease, at, sent) = authority.qualified(&io, until, observation).await?;
        Active::new_antigravity(
            io.clone(),
            registry.clone(),
            authority.clone(),
            &mut process,
            lease,
            (at, sent),
        )
        .await
    })
    .await;
    let result = match setup {
        Ok(mut active) => {
            let _ = sender
                .take()
                .unwrap()
                .send(Ok(SharedExecutionProgress::Running {
                    command_id: authority.id().into(),
                }));
            work(
                &mut active,
                &launch,
                &mut process,
                session,
                &mut cancel,
                &telemetry,
            )
            .await
        }
        Err(error) => Err(error),
    };
    if let Some(sender) = sender.take() {
        let _ = sender.send(
            result
                .as_ref()
                .map(|_| SharedExecutionProgress::Recorded {
                    command_id: authority.id().into(),
                    observation_id: String::new(),
                    process_state: None,
                })
                .map_err(|e| failure(e.status, &e.code)),
        );
    }
    if let Err(error) = &result {
        tracing::warn!(code = %error.code, "Shared Antigravity process ending after operation failure");
        if super::claude_workspace::scope_revoked(error) {
            launch.retire_plaintext();
        }
    }
    let observation = process
        .stop_shared_observation()
        .map_err(|_| DrainFailure::Unknown)?;
    let stopped = observation.state() == ManagedProcessState::Stopped;
    authority
        .stopped(&io, &registry, observation, || {
            if stopped {
                launch.seal_stopped()
            } else {
                Ok(())
            }
        })
        .await
        .map_err(|_| DrainFailure::Unknown)?;
    if stopped {
        Ok(())
    } else {
        Err(DrainFailure::Unknown)
    }
}

async fn prepare_session(
    claimed: &Claimed,
    io: &Io,
    launch: &launch::AntigravityLaunch,
    until: Instant,
) -> Result<SharedAntigravitySession, NativeError> {
    let route = match claimed {
        Claimed::Root(_) => None,
        Claimed::Attempt(c) => {
            let d = &c.1;
            super::claude_run::session_route::route(
                io,
                &d.command.original_runtime_command,
                &d.command.command_id,
                &d.command_digest,
                &d.token,
                until,
            )
            .await
        }
        #[cfg(feature = "shared-budget-execution")]
        Claimed::Budget(c) => {
            let d = &c.1;
            super::claude_run::session_route::route(
                io,
                &d.command.original_runtime_command,
                &d.command.command_id,
                &d.command_digest,
                &d.token,
                until,
            )
            .await
        }
    };
    let settings = launch.session_settings_digest()?;
    match claimed {
        Claimed::Root(c) => c.0.prepare_antigravity_session(route, settings),
        Claimed::Attempt(c) => c.0.prepare_antigravity_session(route, settings),
        #[cfg(feature = "shared-budget-execution")]
        Claimed::Budget(c) => c.0.prepare_antigravity_session(route, settings),
    }
    .map_err(store)
}

struct SharedAntigravityHost {
    pending: Option<SharedCallCustody>,
    send: Option<oneshot::Sender<SharedCallCustody>>,
    live: Live,
    policy: SharedAntigravityPolicy,
    workspace: PathBuf,
    work: SharedWorkItem,
    session_id: String,
    schemas: antigravity::RoomSchemas,
}

struct SharedAntigravityCapture {
    receive: Option<oneshot::Receiver<SharedCallCustody>>,
    sink: Option<SharedCallSink>,
    receipt: Option<SharedWorkReceipt>,
}

fn make_capture(
    live: Live,
    policy: SharedAntigravityPolicy,
    workspace: PathBuf,
    session_id: String,
    schemas: antigravity::RoomSchemas,
    pending: SharedCallCustody,
) -> (SharedAntigravityHost, SharedAntigravityCapture) {
    let work = pending.work().clone();
    let (send, receive) = oneshot::channel();
    (
        SharedAntigravityHost {
            pending: Some(pending),
            send: Some(send),
            live,
            policy,
            workspace,
            work,
            session_id,
            schemas,
        },
        SharedAntigravityCapture {
            receive: Some(receive),
            sink: None,
            receipt: None,
        },
    )
}

impl antigravity_turn::Host for SharedAntigravityHost {
    async fn start(
        &mut self,
        process: &mut OwnedAntigravitySession,
        input: &str,
    ) -> codex::Result<()> {
        let custody = self.pending.as_ref().ok_or(codex::Error::Unknown)?;
        if input != custody.model_input() {
            return Err(codex::Error::Protocol("shared Antigravity input differs"));
        }
        custody
            .start_antigravity_turn(process)
            .await
            .map_err(|_| codex::Error::Unknown)?;
        let custody = self.pending.take().ok_or(codex::Error::Unknown)?;
        if let Err(custody) = self.send.take().ok_or(codex::Error::Unknown)?.send(custody) {
            self.pending = Some(custody);
            return Err(codex::Error::Unknown);
        }
        Ok(())
    }

    fn bind_session(&mut self, _session: &str) -> codex::Result<()> {
        Ok(())
    }

    async fn permission(
        &mut self,
        request_id: &str,
        tool: String,
        arguments: Value,
        _directory: &Path,
        tool_call: &ToolCallInfo,
    ) -> claude_turn::ToolAnswer {
        if self.live.proof().await.is_err() {
            return claude_turn::ToolAnswer::Deny;
        }
        if self.schemas.is_descriptor_read(tool_call) {
            tracing::info!("Antigravity requested an advertised room tool descriptor");
            return claude_turn::ToolAnswer::Allow;
        }
        match antigravity::evaluate_shared_tool(self.policy, &self.workspace, tool_call) {
            HostToolDecision::Deny => claude_turn::ToolAnswer::Deny,
            HostToolDecision::AutoAllow => {
                claude_turn::ToolAnswer::allowed(self.live.proof().await.is_ok())
            }
            HostToolDecision::AskRequester => {
                let request = json!({
                    "id": request_id,
                    "method": "antigravity/can_use_tool",
                    "params": {
                        "sessionId": self.session_id,
                        "toolName": tool,
                        "input": arguments,
                    },
                    "sessionAllowed": false,
                    "managerCanDecide": true,
                });
                // The bridge asks for 115s starting at server registration. Leave
                // room for encrypted device setup, registration and the final take.
                let result = tokio::time::timeout(
                    Duration::from_secs(145),
                    bridge::permission(&self.live, &self.work, request),
                ).await;
                let answer = approval_answer(result);
                if answer == claude_turn::ToolAnswer::Allow && self.live.proof().await.is_err() {
                    return claude_turn::ToolAnswer::Deny;
                }
                answer
            }
        }
    }
}

fn approval_answer(
    result: Result<Result<bool, NativeError>, tokio::time::error::Elapsed>,
) -> claude_turn::ToolAnswer {
    use claude_turn::ToolAnswer;
    match result {
        Ok(Ok(allowed)) => ToolAnswer::allowed(allowed),
        Ok(Err(error)) if error.code == "approval_expired" => ToolAnswer::Unanswered,
        Err(_) => {
            tracing::warn!("Shared Antigravity approval exchange timed out");
            ToolAnswer::Unanswered
        }
        Ok(Err(error)) => {
            tracing::warn!(code = %error.code, "Shared Antigravity approval exchange failed");
            ToolAnswer::Deny
        }
    }
}

#[cfg(test)]
mod tests;

impl antigravity_turn::Capture for SharedAntigravityCapture {
    async fn bind(&mut self, process: &OwnedAntigravitySession) -> codex::Result<()> {
        let custody = self
            .receive
            .take()
            .ok_or(codex::Error::Unknown)?
            .await
            .map_err(|_| codex::Error::Unknown)?;
        self.sink = Some(
            custody
                .bind_started_antigravity_turn(process)
                .await
                .map_err(|_| codex::Error::Unknown)?,
        );
        Ok(())
    }

    async fn observe_usage(&mut self, _evidence: AntigravityUsageEvidence) -> codex::Result<()> {
        Ok(())
    }

    async fn complete(
        &mut self,
        process: &OwnedAntigravitySession,
        stop_reason: StopReason,
        evidence: Option<AntigravityUsageEvidence>,
        text: &str,
    ) -> codex::Result<()> {
        let receipt = self
            .sink
            .as_mut()
            .ok_or(codex::Error::Unknown)?
            .finish_antigravity(process, stop_reason, evidence, text)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Shared Antigravity receipt persistence failed");
                codex::Error::Unknown
            })?;
        self.receipt = Some(receipt);
        Ok(())
    }
}

impl SharedAntigravityCapture {
    async fn finish(
        mut self,
        host: &mut SharedAntigravityHost,
    ) -> Result<Option<SharedWorkReceipt>, NativeError> {
        if let Some(receipt) = self.receipt.take() {
            return Ok(Some(receipt));
        }
        if let Some(mut sink) = self.sink.take() {
            let receipt = sink.record_unknown().await.map_err(store)?;
            return Ok(Some(receipt));
        }
        if let Some(custody) = host.pending.take() {
            custody.finish_failed_start().await.map_err(store)?;
            return Ok(None);
        }
        if let Some(rx) = self.receive.take() {
            if let Ok(custody) = rx.await {
                custody.finish_failed_start().await.map_err(store)?;
            }
        }
        Ok(None)
    }
}

async fn work(
    active: &mut Active,
    launch: &launch::AntigravityLaunch,
    process: &mut OwnedAntigravitySession,
    mut session: SharedAntigravitySession,
    cancel: &mut watch::Receiver<bool>,
    telemetry: &crate::console::native::telemetry::OwnerTelemetry,
) -> Result<(), NativeError> {
    let live = active.live.clone();
    if live.authority.is_root() {
        let (b, proof, _) = live.proof().await?;
        if live
            .registry
            .shared_bootstrap_requires_successor(proof)
            .await
            .map_err(store)?
        {
            super::demand_io::require_pair(&b).await?;
            return Ok(());
        }
    }
    let admission = live.io.hosting_admission()?;
    let (work, mut turn) = loop {
        let Some(turn) = admission.enter_turn() else {
            active
                .wait(cancel, async {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    Ok(())
                })
                .await?;
            continue;
        };
        let found = active
            .wait(cancel, async {
                let live = &live;
                let first = live.proof().await?;
                let reply: Timed<io::WorkReply> = live
                    .io
                    .asked_again_renewed(
                        first.2.until,
                        first,
                        |held| held.2.lease.authority.epoch,
                        || live.renewing(),
                        || live.proof(),
                        |(b, _, state)| async move {
                            b.upload(
                                live.authority.work_poll(state.lease.authority),
                                state.until,
                            )
                            .await
                        },
                    )
                    .await?;
                Ok(reply.value.work)
            })
            .await?;
        if let Some(work) = found {
            work.validate().map_err(store)?;
            let item = &work;
            let binding = if cfg!(feature = "shared-intake") {
                active
                    .wait(cancel, async {
                        let live = &live;
                        let first = live.proof().await?;
                        live.io
                            .asked_again_renewed(
                                first.2.until,
                                first,
                                |held| held.2.lease.authority.epoch,
                                || live.renewing(),
                                || live.proof(),
                                |(b, _, state)| async move {
                                    #[cfg(feature = "shared-budget-execution")]
                                    if live.authority.is_budget() {
                                        return super::demands::budget_binding(
                                            &b,
                                            item,
                                            state.until,
                                        )
                                        .await;
                                    }
                                    super::demands::binding(&b, item, state.until).await
                                },
                            )
                            .await
                    })
                    .await?
            } else {
                None
            };
            // A renewal can complete during either exchange above. Take
            // the proof for the local writers now and keep its epoch through
            // the demand binding and inbox commit.
            active
                .intake_unrenewed(cancel, async {
                    let (b, proof, _) = live.proof().await?;
                    if cfg!(feature = "shared-intake") {
                        let (registry, root) = (&live.registry, live.authority.root());
                        let work = item;
                        #[cfg(feature = "shared-budget-execution")]
                        if live.authority.is_budget() {
                            super::demands::bind_budget_work(
                                &b, registry, root, work, proof, binding,
                            )
                            .await?;
                        } else {
                            super::demands::bind_work(&b, registry, root, work, proof, binding)
                                .await?;
                        }
                        #[cfg(not(feature = "shared-budget-execution"))]
                        super::demands::bind_work(&b, registry, root, work, proof, binding).await?;
                        let (_, fresh, _) = live.proof().await?;
                        registry
                            .receive_shared_work(fresh, work.clone())
                            .await
                            .map_err(store)?;
                    } else {
                        live.registry
                            .receive_shared_work(proof, work.clone())
                            .await
                            .map_err(store)?;
                    }
                    Ok(())
                })
                .await
                .inspect_err(|error| io::ended_before_its_turn("accept_work", error))?;
            active
                .wait(cancel, async {
                    let live = &live;
                    let first = live.proof().await?;
                    let ack: Timed<io::AckReply> = live
                        .io
                        .asked_again_renewed(
                            first.2.until,
                            first,
                            |held| held.2.lease.authority.epoch,
                            || live.renewing(),
                            || live.proof(),
                            |(b, _, state)| async move {
                                b.upload(
                                    live.authority.work_ack(SharedWorkInput {
                                        authority: state.lease.authority,
                                        work_id: item.id.clone(),
                                        work_digest: digest(item)?,
                                    }),
                                    state.until,
                                )
                                .await
                            },
                        )
                        .await?;
                    if !ack.value.acknowledged {
                        return Err(invalid());
                    }
                    Ok(())
                })
                .await?;
            break (work, turn);
        }
        drop(turn);
        active
            .wait(cancel, async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Ok(())
            })
            .await?;
    };

    let plaintext_input = if !work.encrypted {
        active
            .wait(cancel, async {
                let live = &live;
                let item = &work;
                let first = live.proof().await?;
                let (proof, context) = live
                    .io
                    .asked_again_renewed(
                        first.2.until,
                        first,
                        |held| held.2.lease.authority.epoch,
                        || live.renewing(),
                        || live.proof(),
                        |(b, proof, state)| async move {
                            #[cfg(feature = "shared-budget-execution")]
                            if live.authority.is_budget() {
                                let context = super::budget_context_io::context(
                                    &b,
                                    item,
                                    state.lease.authority,
                                    state.until,
                                )
                                .await?;
                                return Ok((proof, context));
                            }
                            let context = super::context_io::context(
                                &b,
                                item,
                                state.lease.authority,
                                state.until,
                            )
                            .await?;
                            Ok((proof, context))
                        },
                    )
                    .await?;
                super::context_io::prepare(&live.registry, proof, item, context)
                    .await
                    .map(Some)
            })
            .await?
    } else {
        None
    };

    active
        .wait(cancel, async {
            let (_, proof, _) = live.proof().await?;
            session
                .attach(proof, work.clone(), process)
                .await
                .map_err(store)
        })
        .await?;
    launch.bind_admitted_scope(&session)?;

    let mut history = active
        .wait(cancel, async {
            let (b, _, _) = live.proof().await?;
            super::history::Reader::new(&live.io, &b, &work, plaintext_input.as_ref()).await
        })
        .await?;
    if let Some(reader) = &mut history {
        reader.use_native_compaction();
        reader.include_later();
    }
    let input = active
        .wait(cancel, async {
            let (b, _, _) = live.proof().await?;
            if work.encrypted {
                let mut text = super::e2ee::input(&live.io, &b, &work).await?;
                if let Some(reader) = &mut history {
                    text = reader.prompt(text).await;
                }
                let (_, fresh, _) = live.proof().await?;
                live.registry
                    .prepare_shared_decrypted_input(fresh, work.clone(), text)
                    .await
                    .map_err(store)
            } else {
                plaintext_input.ok_or_else(|| failure(409, "native_context_protocol_required"))
            }
        })
        .await?;

    let workspace = launch.workspace()?;
    let files = active
        .wait(cancel, async {
            let (b, _, _) = live.proof().await?;
            super::files::Files::for_workspace(
                &live.io,
                &b,
                &work,
                &workspace,
                launch.policy.tools(),
                Some(&input),
            )
            .await
        })
        .await?;
    let room_tools = history.as_ref().map(|_| {
        if files.is_some() {
            hagency_runtime::room_tools::RoomTools::history_and_files()
        } else {
            hagency_runtime::room_tools::RoomTools::history()
        }
    });
    // ACP setup can outlast an activity epoch, especially on a cold launch.
    // Poll the same initialization future while the owner renews its lease.
    let (room_bridge, acp_session_id) = active
        .wait(cancel, async {
            let room_bridge = match room_tools {
                Some(tools) if process.agent_capabilities().mcp_capabilities.http => Some(
                    antigravity_turn::RoomMcpBridge::new(tools)
                        .await
                        .map_err(|_| failure(409, "shared_execution_initialize_failed"))?,
                ),
                _ => None,
            };

            let cwd_str = workspace.to_str().ok_or_else(invalid)?.to_owned();
            let mcp_servers = room_bridge
                .as_ref()
                .map(|b| vec![b.mcp_server()])
                .unwrap_or_default();
            let session_resp = process
                .session_new(NewSessionRequest {
                    cwd: cwd_str,
                    mcp_servers,
                    additional_directories: Vec::new(),
                    system_prompt: None,
                    meta: None,
                })
                .await
                .map_err(|_| failure(409, "shared_execution_initialize_failed"))?;
            let acp_session_id = session_resp.session_id.clone();

            let effort_opt = match launch.profile.effort.as_str() {
                "" | "none" => None,
                other => Some(other),
            };
            let target_model =
                antigravity::resolve_acp_model_id(&session_resp, &launch.profile.model, effort_opt);
            if process
                .models()
                .and_then(|m| m.current_model_id.as_deref())
                != Some(target_model.as_str())
            {
                let _ = process.session_set_model(&target_model).await;
            }
            Ok((room_bridge, acp_session_id))
        })
        .await?;

    // Derive the room root and reserve the call under the same fresh proof.
    // A concurrent epoch change would be reported as a local authority failure.
    let (call_id, message_root) = active
        .intake_unrenewed(cancel, async {
            let (bound, proof, _) = live.proof().await?;
            let root = super::e2ee::message_root(&live.io, &bound, &work.assignment_id)?;
            let call = live
                .registry
                .prepare_shared_input_call(proof, work.clone(), input.clone())
                .await
                .map_err(store)?;
            Ok((call.call_id, root))
        })
        .await?;
    let scope = hagency_agent_local::Scope {
        agent: live.authority.root().reserve_command.proposed_agent_id.clone(),
        binding: work.assignment_id.clone(),
        room: work.room_id.clone(),
        requester: work.requester_mxid.clone(),
        thread: work.thread_root.clone(),
    };
    let mut matrix = Matrix::new(
        live.clone(),
        work.clone(),
        scope.clone(),
        &call_id,
        &message_root,
        history,
        files,
    )?;
    let stream = matrix
        .controls
        .claim(&scope, &work.id, &call_id)
        .map_err(|_| invalid())?;
    let queue = matrix.queue.clone();

    let issued =
        super::claude_run::start_and_issue(active, cancel, &live, &work, &input, call_id.clone())
            .await?;
    let text = issued.model_input().to_owned();
    let (mut host, mut capture) = make_capture(
        live.clone(),
        launch.policy,
        workspace.clone(),
        acp_session_id,
        process.bind_room_schemas(room_tools.filter(|_| room_bridge.is_some())),
        issued,
    );
    let (started, mut began) = oneshot::channel();
    let stop = matrix.stop_sender();
    let result = {
        let serve = matrix.serve();
        tokio::pin!(serve);
        let native_polled = std::sync::atomic::AtomicBool::new(false);
        let native = async {
            native_polled.store(true, std::sync::atomic::Ordering::Relaxed);
            let native = antigravity_turn::run(
                process,
                &launch.profile,
                &scope,
                &work.id,
                &text,
                &queue,
                Some(started),
                Some(stream),
                &mut host,
                &mut capture,
                room_bridge.as_ref(),
                false,
            );
            tokio::pin!(native);
            let mut start_seen = false;
            loop {
                tokio::select! { biased;
                    value = &mut began, if !start_seen => {
                        start_seen = true;
                        if value.is_ok() {
                            turn.started();
                        }
                    },
                    result = &mut native => return result.map_err(|error| {
                        tracing::warn!(%error, "Shared Antigravity turn ended with an error");
                        failure(409, "shared_execution_event_unknown")
                    }),
                }
            }
        };
        tokio::pin!(native);
        let watched = async {
            tokio::select! { biased;
                result = &mut native => Ok(result),
                _ = &mut serve => Err(failure(409, "shared_execution_matrix_unavailable")),
                _ = tokio::time::sleep(Duration::from_secs(3600)) => Err(failure(409, "shared_execution_expired")),
            }
        };
        match active.wait(cancel, watched).await {
            Ok(result) => result,
            Err(error) if !native_polled.load(std::sync::atomic::Ordering::Relaxed) => Err(error),
            Err(error) => {
                let deadline = active
                    .live
                    .state()
                    .until
                    .min(Instant::now() + Duration::from_secs(3));
                let mut interrupt_receipt = None;
                super::claude_run::finish_after_stop(&mut native, deadline, || {
                    use hagency_agent_local::run_controls::{Action, SubmitError};
                    match stop.submit(Action::Interrupt) {
                        Ok(submission) => {
                            interrupt_receipt = Some(submission);
                            true
                        }
                        Err(SubmitError::Busy) => true,
                        Err(_) => false,
                    }
                })
                .await
                .unwrap_or(Err(error))
            }
        }
    };

    let receipt = capture.finish(&mut host).await;
    if !matches!(
        tokio::time::timeout(
            Duration::from_secs(30),
            active.wait(cancel, matrix.flush_messages()),
        )
        .await,
        Ok(Ok(()))
    ) {
        tracing::warn!(
            code = "shared_message_delivery_pending",
            "Native messages remain in encrypted local custody"
        );
    }
    if result.is_ok() && matches!(&receipt, Ok(Some(r)) if r.state == "unknown") {
        matrix.finish(&Err(failure(409, "shared_execution_event_unknown")));
    } else {
        matrix.finish(&result);
    }
    if let Ok(done) = &result {
        let binding = hagency_metering::dashboard::ledger::ExecutionBinding {
            execution_id: call_id,
            resource_id: live.authority.root().reserve_command.resource_id.clone(),
            account_id: None,
            allocation_id: Some(live.authority.root().reserve_command.allocation_id.clone()),
            agent_id: Some(live.authority.root().reserve_command.proposed_agent_id.clone()),
            requester_id: Some(work.requester_mxid.clone()),
            room_id: Some(work.room_id.clone()),
            runtime: hagency_metering::dashboard::ledger::Runtime::Antigravity,
            runtime_version: process.agent_info().map(|i| i.version.clone()),
            model: Some(launch.profile.model.clone()),
            parent_execution_id: None,
            started_at_ms: crate::console::native::telemetry::now_ms(),
        };
        let _ = telemetry.personal_usage(&binding, &done.usage);
    }
    match receipt {
        Ok(Some(receipt)) => {
            if let Err(error) = live
                .authority
                .report(&live.io, &live.registry, &work, &receipt)
                .await
            {
                tracing::debug!(code = %error.code, "Antigravity work receipt retained for recovery");
            }
        }
        Ok(None) => {}
        Err(error) => return Err(error),
    }
    result.map(|_| ())
}
