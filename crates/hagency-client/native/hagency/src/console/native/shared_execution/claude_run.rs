//! Shared Claude uses the same native loop as personal Claude; only authority,
//! Matrix delivery and the original durable usage sink differ.
use super::*;
use crate::console::lifecycle::DrainFailure;
use hagency_agent_local::runtime::claude_turn;
use hagency_runtime::owned::{ManagedProcessState, OwnedClaudeSession};
use tokio::sync::{oneshot, watch};
pub(super) mod authority;
pub(super) mod bridge;
mod policy;
pub(super) mod session_route;
pub(super) use authority::Claimed;
use authority::{Active, Live};
#[cfg(feature = "shared-budget-execution")]
use authority::Authority;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    r: OwnerResourceRegistry,
    claimed: Claimed,
    mut launch: launch::ClaudeLaunch,
    io: Io,
    _observed: u64,
    _started: Instant,
    until: Instant,
    mut cancel: watch::Receiver<bool>,
    sender: oneshot::Sender<Result<SharedExecutionProgress, NativeError>>,
    telemetry: crate::console::native::telemetry::OwnerTelemetry,
) -> Result<(), DrainFailure> {
    let mut sender = Some(sender);
    let session = guarded(&mut cancel, until, || claimed.prepare_session(&io, &launch, until))
        .await.inspect_err(failed("prepare_session", "owner_host"));
    let mut session = match session {
        Ok(session) => session,
        Err(error) => {
            let _ = sender.take().unwrap().send(Err(error));
            return Err(DrainFailure::Unknown);
        }
    };
    // With tools, the routed Room's space may name a shared project folder.
    // A run without a route (the bootstrap) or without tools uses no files.
    let project = match session.route_room() {
        Some(room) if launch.policy.tools() => super::project_folder::for_room(&io, room).await,
        _ => None,
    };
    if let Err(error) = launch.bind_session_scope(&session, claimed.root(), project) {
        failed("bind_session_scope", "owner_host")(&error);
        let _ = sender.take().unwrap().send(Err(error));
        return Err(DrainFailure::Unknown);
    }
    let mut process = match launch.spawn(until, session.resume_id()).inspect_err(failed("spawn", "provider")) {
        Ok(p) => p,
        Err(error) => {
            let _ = sender.take().unwrap().send(Err(error));
            return Err(DrainFailure::Unknown);
        }
    };
    // Initialization cannot consume model input or bind work. A missing native
    // file may be rebuilt once, only after the original process is proven stopped.
    // Even failed initialization is bound below so original cleanup is durable.
    let initialized = guarded(&mut cancel, until, || async {
        io.check_running(claimed.root()).await.inspect_err(failed("initialize_scope", "authority"))?;
        launch.check().inspect_err(failed("initialize_launch", "owner_host"))?;
        // Failed resumed starts are counted per saved session, for this host
        // process only.
        let counted = session.resume_id().map(|saved| format!("shared\n{saved}"));
        if let Err(error) = process.initialize().await {
            use hagency_runtime::claude::{resume_failures, session::Error as Native};
            if !matches!(&error, Native::MissingResume) {
                // A timeout, a refusal, an exit or an unexpected frame says
                // nothing about the saved session: do not retire it, return
                // the failure, so that the next request resumes it. An
                // unsupported installation is never counted: a fresh start
                // meets the same thing.
                let Some(counted) = counted.filter(|_| !matches!(&error, Native::UnsupportedVersion)) else {
                    return Err(initialize_error(error));
                };
                let failures = resume_failures::record(&counted);
                tracing::warn!(
                    code = "claude_resume_start_failed",
                    scope = "shared",
                    cause = %error,
                    failures,
                    "A resumed Claude session failed to start before input"
                );
                // Only a saved session that keeps failing this way, and whose
                // failed process is proven stopped before any prompt byte, is
                // replaced, and only once a fresh process has initialized.
                if failures < resume_failures::LIMIT
                    || process.failed_before_prompt_resume_id() != session.resume_id()
                {
                    return Err(initialize_error(error));
                }
                io.check_running(claimed.root()).await?;
                launch.check()?;
                let mut fresh = launch.spawn(until, None)?;
                if let Err(error) = fresh.initialize().await {
                    // Nothing is retired and the count is kept. The fresh
                    // process is the one whose cleanup is bound below.
                    fresh.stop();
                    process = fresh;
                    return Err(initialize_error(error));
                }
                if session.rebuild_unresumable(&process).is_err() {
                    fresh.stop();
                    process = fresh;
                    return Err(failure(409, "shared_execution_initialize_failed"));
                }
                resume_failures::clear(&counted);
                process = fresh;
                tracing::warn!(
                    code = "claude_saved_session_discarded",
                    scope = "shared",
                    reason = "native_resume_failed_repeatedly",
                    "A saved Claude session was discarded; this conversation continues in a fresh one"
                );
                return Ok(());
            }
            session.rebuild_missing(&process)
                .map_err(|_| failure(409, "shared_execution_initialize_failed"))?;
            if let Some(counted) = &counted {
                resume_failures::clear(counted);
            }
            // The only discard of a saved shared session on a single failure.
            // A notice to the room that the earlier conversation is gone
            // would be raised from here, and from the discard above.
            tracing::warn!(
                code = "claude_saved_session_discarded",
                scope = "shared",
                reason = "native_context_missing",
                "A saved Claude session was discarded; this conversation continues in a fresh one"
            );
            io.check_running(claimed.root()).await?;
            launch.check()?;
            process = launch.spawn(until, None)?;
            process.initialize().await
                .map_err(initialize_error)?;
        } else if let Some(counted) = &counted {
            hagency_runtime::claude::resume_failures::clear(counted);
        }
        Ok(())
    }).await.inspect_err(failed("initialize", "provider"));
    let authority = match process
        .shared_process_source()
        .map_err(|_| invalid())
        .and_then(|source| claimed.bind(source))
        .inspect_err(failed("bind_process", "owner_host"))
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
        io.check_running(authority.root()).await.inspect_err(failed("qualification_proof", "authority"))?;
        launch.check().inspect_err(failed("qualification_launch", "owner_host"))?;
        let observation = process
            .qualify_shared(launch.binding()?)
            .map_err(|_| failure(409, "shared_execution_identity_failed"))
            .inspect_err(failed("qualify_account", "provider"))?;
        let (lease, at, sent) = authority.qualified(&io, until, observation).await
            .inspect_err(failed("qualified_activity", "exchange"))?;
        Active::new(
            io.clone(),
            r.clone(),
            authority.clone(),
            &mut process,
            lease,
            (at, sent),
        )
        .await
    })
    .await.inspect_err(failed("activate", "authority"));
    let result = match setup {
        Ok(mut active) => {
            let _ = sender
                .take()
                .unwrap()
                .send(Ok(SharedExecutionProgress::Running {
                    command_id: authority.id().into(),
                }));
            work(&mut active, &launch, &mut process, session, &mut cancel, &telemetry).await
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
    if result.as_ref().err().is_some_and(super::claude_workspace::scope_revoked) {
        launch.retire_plaintext();
    }
    if let Err(error) = result {
        tracing::warn!(stage = "stop", source = "owner_host", status = error.status, code = %error.code,
            "Shared Claude process ending after operation failure");
    }
    let observation = process
        .stop_shared_observation()
        .map_err(|_| DrainFailure::Unknown)?;
    let stopped = observation.state() == ManagedProcessState::Stopped;
    // Commit physical stop locally before archival; only publish restart
    // readiness after the private archive has committed successfully.
    authority
        .stopped(&io, &r, observation, || {
            if stopped { launch.seal_stopped() } else { Ok(()) }
        })
        .await
        .map_err(|_| DrainFailure::Unknown)?;
    if stopped {
        Ok(())
    } else {
        Err(DrainFailure::Unknown)
    }
}

fn initialize_error(error: hagency_runtime::claude::session::Error) -> NativeError {
    if matches!(error, hagency_runtime::claude::session::Error::UnsupportedVersion) {
        tracing::warn!("Shared Claude requires Claude Code 2.1.322 or newer");
        failure(409, "shared_claude_version_unsupported")
    } else {
        failure(409, "shared_execution_initialize_failed")
    }
}
fn failed(stage: &'static str, source: &'static str) -> impl FnOnce(&NativeError) {
    move |error| tracing::warn!(stage, source, status = error.status, code = %error.code, "Shared Claude operation failed")
}

async fn intake_work(
    active: &mut Active,
    live: &Live,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Option<SharedWorkItem>, NativeError> {
    let reply: Timed<io::WorkReply> = active.wait(cancel, async {
        let first = live.proof().await?;
        live.io.asked_again_renewed(
            first.2.until, first, |held| held.2.lease.authority.epoch,
            || live.renewing(), || live.proof(), |(b, _, state)| async move {
                b.upload(live.authority.work_poll(state.lease.authority), state.until).await
            },
        ).await
    }).await.inspect_err(failed("work_poll", "exchange"))?;
    let Some(work) = reply.value.work else { return Ok(None) };
    work.validate().map_err(store).inspect_err(failed("work_validate", "server_reply"))?;
    let item = &work;
    let binding = if cfg!(feature = "shared-intake") {
        active.wait(cancel, async {
            let first = live.proof().await?;
            live.io.asked_again_renewed(
                first.2.until, first, |held| held.2.lease.authority.epoch,
                || live.renewing(), || live.proof(), |(b, _, state)| async move {
                    #[cfg(feature = "shared-budget-execution")]
                    if live.authority.is_budget() {
                        return super::demands::budget_binding(&b, item, state.until).await;
                    }
                    super::demands::binding(&b, item, state.until).await
                },
            ).await
        }).await.inspect_err(failed("demand_binding", "exchange"))?
    } else { None };

    // The server's descriptive binding names the immutable work and demand.
    // A poll or a binding exchange can end while its parallel renewal is
    // pending. Take both local proofs only after that renewal has settled,
    // with no further renewal between the durable binding and inbox write.
    active.intake_unrenewed(cancel, async {
        if cfg!(feature = "shared-intake") {
            let (b, proof, _) = live.proof().await.inspect_err(failed("demand_binding_proof", "authority"))?;
            let (registry, root) = (&live.registry, live.authority.root());
            #[cfg(feature = "shared-budget-execution")]
            let saved = if live.authority.is_budget() {
                super::demands::bind_budget_work(&b, registry, root, item, proof, binding).await
            } else {
                super::demands::bind_work(&b, registry, root, item, proof, binding).await
            };
            #[cfg(not(feature = "shared-budget-execution"))]
            let saved = super::demands::bind_work(&b, registry, root, item, proof, binding).await;
            saved.inspect_err(failed("demand_binding_store", "owner_host"))?;
        }
        let (_, proof, _) = live.proof().await.inspect_err(failed("work_inbox_proof", "authority"))?;
        live.registry.receive_shared_work(proof, item.clone()).await.map_err(store)
            .inspect_err(failed("work_inbox_store", "owner_host"))
    }).await.inspect_err(failed("work_intake", "owner_host"))?;

    let (work_id, work_digest) = (work.id.clone(), digest(&work)?);
    let ack: Timed<io::AckReply> = active.wait(cancel, async {
        let first = live.proof().await?;
        live.io.asked_again_renewed(
            first.2.until, first, |held| held.2.lease.authority.epoch,
            || live.renewing(), || live.proof(), |(b, _, state)| {
                let (work_id, work_digest) = (work_id.clone(), work_digest.clone());
                async move {
                    b.upload(live.authority.work_ack(SharedWorkInput {
                        authority: state.lease.authority, work_id, work_digest,
                    }), state.until).await
                }
            },
        ).await
    }).await.inspect_err(failed("work_ack", "exchange"))?;
    if !ack.value.acknowledged {
        let error = invalid();
        failed("work_ack", "server_reply")(&error);
        return Err(error);
    }
    Ok(Some(work))
}

async fn work(
    active: &mut Active,
    launch: &launch::ClaudeLaunch,
    process: &mut OwnedClaudeSession,
    mut session: SharedClaudeSession,
    cancel: &mut watch::Receiver<bool>,
    telemetry: &crate::console::native::telemetry::OwnerTelemetry,
) -> Result<(), NativeError> {
    let live = active.live.clone();
    let turn_policy = launch.turn_policy_path().and_then(|path| policy::load(&path))
        .inspect_err(failed("turn_policy", "owner_host"))?;
    if live.authority.is_root() {
        let (b, p, _) = live.proof().await?;
        if live
            .registry
            .shared_bootstrap_requires_successor(p)
            .await
            .map_err(store)?
        {
            super::demand_io::require_pair(&b).await?;
            return Ok(());
        }
    }
    let admission = live.io.hosting_admission().inspect_err(failed("hosting_admission", "authority"))?;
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
        let found = intake_work(active, &live, cancel).await?;
        if let Some(work) = found {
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
        let context = active.wait(cancel, async {
            // Only the exchanges are asked again (`Io::asked_again_renewed`); this host's
            // record of the input is made once, so a refusal of its own decides: a
            // context for another thread is refused at once.
            let live = &live;
            let item = &work;
            let first = live.proof().await?;
            live
                .io
                .asked_again_renewed(first.2.until, first, |held| held.2.lease.authority.epoch, || live.renewing(), || live.proof(), |(b, _, state)| async move {
                    #[cfg(feature = "shared-budget-execution")]
                    if live.authority.is_budget() {
                        return super::budget_context_io::context(&b, item, state.lease.authority, state.until).await;
                    }
                    super::context_io::context(&b, item, state.lease.authority, state.until).await
                })
                .await
        }).await.inspect_err(failed("work_context", "exchange"))?;
        active.intake_unrenewed(cancel, async {
            let (_, p, _) = live.proof().await?;
            super::context_io::prepare(&live.registry, p, &work, context)
                .await
                .map(Some)
        }).await.inspect_err(failed("work_context_store", "owner_host"))?
    } else { None };
    active.intake_unrenewed(cancel, async {
        let (_, proof, _) = live.proof().await?;
        session.attach(proof, work.clone(), process).await.map_err(store)
    }).await.inspect_err(failed("attach_session", "owner_host"))?;
    launch.bind_admitted_scope(&session).inspect_err(failed("bind_admitted_scope", "owner_host"))?;
    let mut history = active
        .wait(cancel, async {
            let (b, _, _) = live.proof().await?;
            super::history::Reader::new(&live.io, &b, &work, plaintext_input.as_ref()).await
        })
        .await.inspect_err(failed("room_history", "exchange"))?;
    if let Some(reader) = &mut history {
        reader.use_native_compaction();
    }
    let input = if work.encrypted {
        let text = active.wait(cancel, async {
            let (b, _, _) = live.proof().await?;
            let mut text = super::e2ee::input(&live.io, &b, &work).await?;
            if let Some(reader) = &mut history {
                text = if session.is_resuming() { reader.followup_prompt(text) } else { reader.prompt(text).await };
            }
            Ok(text)
        }).await.inspect_err(failed("encrypted_input", "matrix"))?;
        active.intake_unrenewed(cancel, async {
            let (_, proof, _) = live.proof().await?;
            live.registry.prepare_shared_decrypted_input(proof, work.clone(), text).await.map_err(store)
        }).await.inspect_err(failed("encrypted_input_store", "owner_host"))?
    } else {
        plaintext_input.ok_or_else(|| failure(409, "native_context_protocol_required"))?
    };
    let files = active
        .wait(cancel, async {
            let (b, _, _) = live.proof().await?;
            super::files::Files::for_workspace(
                &live.io,
                &b,
                &work,
                &launch.profile.cwd,
                launch.policy.tools(),
                Some(&input),
            )
            .await
        })
        .await.inspect_err(failed("workspace_files", "owner_host"))?;
    if history.is_some() {
        let tools = if files.is_some() {
            hagency_runtime::room_tools::RoomTools::history_and_files()
        } else {
            hagency_runtime::room_tools::RoomTools::history()
        };
        active
            .wait(cancel, async {
                process
                    .bind_room_tools(tools)
                    .await
                    .map_err(|_| failure(409, "shared_history_tool_unavailable"))
            })
            .await.inspect_err(failed("bind_room_tools", "provider"))?;
    }
    let call = active.intake_unrenewed(cancel, async {
        let (_, p, _) = live.proof().await?;
        live.registry.prepare_shared_input_call(p, work.clone(), input.clone()).await.map_err(store)
    }).await.inspect_err(failed("prepare_input_call", "owner_host"))?;
    let call_id = call.call_id.clone();
    // Build all fallible host channels before central admission. Once custody
    // is issued, every exit must retain an original accounting receipt.
    let scope = hagency_agent_local::Scope {
        agent: live
            .authority
            .root()
            .reserve_command
            .proposed_agent_id
            .clone(),
        binding: work.assignment_id.clone(),
        room: work.room_id.clone(),
        requester: work.requester_mxid.clone(),
        thread: work.thread_root.clone(),
    };
    let (message_bound, _, _) = live.proof().await?;
    let message_root = super::e2ee::message_root(&live.io, &message_bound, &work.assignment_id)?;
    let mut matrix = bridge::Matrix::new(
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
    let issued = start_and_issue(active, cancel, &live, &work, &input, call.call_id)
        .await.inspect_err(failed("start_and_issue", "authority"))?;
    let text = issued.model_input().to_owned();
    let (mut host, mut capture) = bridge::capture(live.clone(), launch.policy, issued, session);
    let progress = capture.progress();
    let (started, mut began) = oneshot::channel();
    let stop = matrix.stop_sender();
    let result = {
        let serve = matrix.serve();
        tokio::pin!(serve);
        let native_polled = std::sync::atomic::AtomicBool::new(false);
        let native = async {
            native_polled.store(true, std::sync::atomic::Ordering::Relaxed);
            let native=claude_turn::run(process,&launch.profile,&scope,&work.id,&text,&queue,Some(started),Some(stream),&mut host,&mut capture);
            tokio::pin!(native);
            let mut start_seen=false;
            loop{tokio::select!{biased;
                value=&mut began,if !start_seen=>{start_seen=true;if value.is_ok(){turn.started();}},
                result=&mut native=>return result.map_err(|_|failure(409,"shared_execution_event_unknown")),
            }}
        };
        tokio::pin!(native);
        let watched = async {
            tokio::select! { biased;
                result = &mut native => Ok(result),
                _ = &mut serve => Err(failure(409, "shared_execution_matrix_unavailable")),
                error = turn_policy.expired(progress) => Err(error),
            }
        };
        match active.wait(cancel, watched).await {
            Ok(result) => result,
            // Cancellation can arrive after central admission but before the
            // native future's first poll. Cleanup must not start that model call.
            Err(error) if !native_polled.load(std::sync::atomic::Ordering::Relaxed) => Err(error),
            Err(error) => {
                // Dropping an OwnedClaudeSession operation kills its child. Keep
                // this exact reader/capture alive while the cooperative interrupt
                // collects the provider's final result and output-token evidence.
                let deadline = active.live.state().until.min(Instant::now() + Duration::from_secs(3));
                let mut interrupt_receipt = None;
                finish_after_stop(&mut native, deadline, || {
                    use hagency_agent_local::run_controls::{Action, SubmitError};
                    match stop.submit(Action::Interrupt) {
                        Ok(submission) => { interrupt_receipt = Some(submission); true }
                        Err(SubmitError::Busy) => true,
                        Err(_) => false, // The original start may still be acknowledging.
                    }
                }).await.unwrap_or(Err(error))
            }
        }
    };
    // Always retain original failure/unknown accounting before physical stop.
    let receipt = capture.finish(&mut host).await;
    if !matches!(tokio::time::timeout(Duration::from_secs(30),
        active.wait(cancel, matrix.flush_messages())).await, Ok(Ok(())))
    {
        tracing::warn!(code = "shared_message_delivery_pending", "Native messages remain in encrypted local custody");
    }
    matrix.finish(&result);
    if let Ok(outcome) = &result
        && let Some(error) = &outcome.late_failure
    {
        let (kind, detail) = error.diagnostic();
        tracing::warn!(
            code = "shared_claude_answer_kept_after_stream_failure",
            kind,
            detail,
            "Shared Claude stream failed after its final answer; the answer is kept and its usage stays incomplete"
        );
    }
    // The owner's report takes the call's categories only when the durable
    // receipt holds its usage complete; any other issued call is listed
    // without counts. This never changes the receipt or the budget.
    if let Ok(Some(receipt)) = &receipt {
        let measured = match &result {
            Ok(outcome) if receipt.usage_complete => Some(&outcome.usage),
            _ => None,
        };
        telemetry.shared_claude_usage(
            live.authority.root(),
            &work,
            &call_id,
            &launch.profile.model,
            measured,
        );
    }
    match receipt {
        Ok(Some(receipt)) => {
            if let Err(error) = live
                .authority
                .report(&live.io, &live.registry, &work, &receipt)
                .await
            {
                tracing::debug!(code=%error.code,"Claude work receipt retained for recovery");
            }
        }
        Ok(None) => {}
        Err(error) => return Err(error),
    }
    result.map(|_| ()).inspect_err(failed("native_turn", "provider"))
}

/// The start of a turn and the issue of its call, as the Claude and Octos
/// drivers make them. Both run with no renewal beside them
/// (`Active::start_unrenewed`): a renewal moves the lease's epoch, under
/// which the server takes the start and the store issues the call. A
/// renewal that is due, or falls due within the start's asks, comes first.
/// Each ask again takes a fresh proof of the same lease, and is not made
/// past the latest moment of its renewal (`Lease::start_lease`). Work that
/// ends before the start is asked, at that renewal or as the start is begun,
/// is named there; a start that ends without an issued call is named here
/// (`io::ended_before_its_turn`), and work under a budget is given back
/// unissued.
pub(in crate::console::native::shared_execution) async fn start_and_issue(
    active: &mut Active,
    cancel: &mut watch::Receiver<bool>,
    live: &Live,
    work: &SharedWorkItem,
    input: &SharedPreparedInput,
    call_id: String,
) -> Result<SharedCallCustody, NativeError> {
    let started = active
        .start_unrenewed(
            cancel,
            move || async move {
                let (b, p, state) = live.proof().await?;
                let attempt = live
                    .registry
                    .begin_shared_input_start(p, work.clone(), call_id, input.clone())
                    .await
                    .map_err(store)?;
                Ok::<_, NativeError>((b, attempt, state.start_lease()))
            },
            move |(b, attempt, lease)| async move {
                let fresh = move || async move {
                    let (b, p, state) = live.proof().await?;
                    Ok::<_, NativeError>((b, p, state.start_lease()))
                };
                #[cfg(feature = "shared-budget-execution")]
                if live.authority.is_budget() {
                    return super::budget_context_io::start(
                        &live.io,
                        b,
                        &live.registry,
                        attempt,
                        work,
                        input,
                        lease,
                        fresh,
                    )
                    .await;
                }
                super::context_io::start(
                    &live.io,
                    b,
                    &live.registry,
                    attempt,
                    work,
                    input,
                    lease,
                    fresh,
                )
                .await
            },
        )
        .await?;
    let error = match started {
        Ok(issued) => return Ok(issued),
        Err(error) => error,
    };
    super::io::ended_before_its_turn("issue", &error);
    #[cfg(feature = "shared-budget-execution")]
    if let Authority::Budget(_, delivery) = live.authority.as_ref()
        && let Ok(Some(receipt)) = super::budget_work_io::refuse_unissued(
            &live.io,
            &live.registry,
            &delivery.command,
            work,
            Some(input),
        )
        .await
    {
        let _ = live
            .authority
            .report(&live.io, &live.registry, work, &receipt)
            .await;
    }
    Err(error)
}
pub(in crate::console::native::shared_execution) async fn finish_after_stop<F: std::future::Future>(
    future: F,
    deadline: Instant,
    mut interrupt: impl FnMut() -> bool,
) -> Option<F::Output> {
    tokio::pin!(future);
    let mut requested = false;
    let mut retry = tokio::time::interval(Duration::from_millis(10));
    retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! { biased;
            result = &mut future => return Some(result),
            _ = tokio::time::sleep_until(deadline.into()) => return None,
            _ = retry.tick(), if !requested => { requested = interrupt(); }
        }
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;
    #[test]
    fn unsupported_cli_version_has_a_named_host_refusal() {
        assert_eq!(initialize_error(hagency_runtime::claude::session::Error::UnsupportedVersion).code,
            "shared_claude_version_unsupported");
        assert_eq!(initialize_error(hagency_runtime::claude::session::Error::PeerEof).code,
            "shared_execution_initialize_failed");
    }
    #[tokio::test]
    async fn stop_keeps_original_future_until_interrupt_result_is_captured() {
        let (send, receive) = oneshot::channel();
        let mut send = Some(send);
        let mut attempts = 0;
        let answer = finish_after_stop(async { receive.await.unwrap() }, Instant::now() + Duration::from_secs(1), || {
            attempts += 1;
            if attempts < 3 { return false; }
            send.take().unwrap().send(("final answer", 27)).unwrap();
            true
        }).await;
        assert_eq!(answer, Some(("final answer", 27)));
        assert_eq!(attempts, 3, "start acknowledgement was retained until control became active");
    }
    #[tokio::test]
    async fn silent_child_stop_capture_is_bounded_without_inventing_usage() {
        let mut requested = 0;
        let result = finish_after_stop(std::future::pending::<()>(), Instant::now() + Duration::from_millis(20), || {
            requested += 1; true
        }).await;
        assert!(result.is_none());
        assert_eq!(requested, 1);
    }
}
