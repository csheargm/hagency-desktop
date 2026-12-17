//! Shared native Antigravity (ACP v1) turn engine.
//!
//! Used by both personal local Antigravity Agents (`Session::Antigravity`) and
//! shared resource-pool Antigravity execution (`shared_execution::antigravity_run`),
//! giving both paths 100% ACP v1 compliance:
//! - streaming `session/update` (`agent_message_chunk`, `tool_call`, `tool_call_update`,
//!   `usage_update`, `plan`, `current_mode_update`, `config_option_update`, etc.)
//! - bidirectional `session/request_permission` gated by the host (`Host::permission`)
//! - bidirectional `elicitation/create` (`form` / `url`) mapped to `QuestionQueue`
//! - cooperative cancellation (`run_controls::Action::Interrupt` -> `session/cancel`)
//! - host-bound loopback HTTP MCP bridge (`McpServer::Http`) for Matrix room tools
//! - normalized ACP v1 token usage evidence (`antigravity-reported-v1`).
use super::{Antigravity, approval_directory, claude_turn};
use crate::codex::{ApprovalQueue, Error, Profile, Result, TurnStatus};
use crate::room_tools::{RoomQueue, RoomReply};
use crate::{Scope, Usage};
use hagency_runtime::{
    acp::{
        elicitation,
        schema::{
            ContentBlock, HttpHeader, McpServer, NormalizedUsage, PermissionOptionKind,
            RequestPermissionOutcome, RequestPermissionRequest, SessionUpdate, StopReason,
            ToolCallInfo, ToolCallStatus,
        },
        session::{ControlUpdate, SessionEvent},
    },
    owned::AntigravityUsageEvidence,
    room_tools::RoomTools,
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Request, Response, StatusCode,
    body::{Bytes, Incoming},
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    convert::Infallible,
    future::Future,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, watch},
    task::{JoinHandle, JoinSet},
    time::Instant,
};

pub const ACCOUNTING_VERSION: &str = "antigravity-reported-v1";
const MCP_SERVER_NAME: &str = "hagency_matrix";
const MCP_MAX_BODY: usize = 16 * 1024;
const MCP_CALL_WAIT: Duration = Duration::from_secs(65);
const MAX_BUFFERED_EVENTS: usize = 256;
const MAX_TURN_EVENTS: usize = 16_384;

/// Trusted host callbacks for an Antigravity ACP v1 turn.
pub trait Host: Send {
    fn start(
        &mut self,
        process: &mut Antigravity,
        input: &str,
    ) -> impl Future<Output = Result<()>> + Send;
    fn bind_session(&mut self, session: &str) -> Result<()>;
    fn replace_session(&mut self, _session: &str) -> Result<()> {
        Err(Error::Protocol("Antigravity context changed"))
    }
    fn permission(
        &mut self,
        request_id: &str,
        tool: String,
        arguments: Value,
        directory: &Path,
        tool_call: &ToolCallInfo,
    ) -> impl Future<Output = claude_turn::ToolAnswer> + Send;
}

/// Process-bound accounting sink for shared-pool custody (personal agents use a no-op sink).
pub trait Capture: Send {
    fn bind(&mut self, process: &Antigravity) -> impl Future<Output = Result<()>> + Send;
    fn observe_usage(
        &mut self,
        evidence: AntigravityUsageEvidence,
    ) -> impl Future<Output = Result<()>> + Send;
    fn complete(
        &mut self,
        process: &Antigravity,
        stop_reason: StopReason,
        evidence: Option<AntigravityUsageEvidence>,
        text: &str,
    ) -> impl Future<Output = Result<()>> + Send;
}

/// Convert ACP v1 `NormalizedUsage` into `hagency_agent_local::Usage`.
///
/// NOTE: `hagency_agent_local::Usage.input` is INCLUSIVE of `cached_input` and
/// `cache_write_input` (`Usage::category_counts` subtracts them back out),
/// whereas `NormalizedUsage.fresh_input` is fresh input only.
pub fn to_local_usage(norm: NormalizedUsage) -> Result<Usage> {
    let total_input = norm
        .fresh_input
        .checked_add(norm.cache_read)
        .and_then(|v| v.checked_add(norm.cache_write))
        .ok_or(Error::Unknown)?;
    Ok(Usage {
        input: total_input,
        output: norm.output,
        cached_input: norm.cache_read,
        cache_write_input: Some(norm.cache_write),
        reasoning_output: norm.thought.unwrap_or(0),
        accounting_version: ACCOUNTING_VERSION.into(),
    })
}

/// Pick the best ACP v1 `RequestPermissionOutcome` matching a `ToolAnswer`.
pub fn select_permission_outcome(
    request: &RequestPermissionRequest,
    answer: claude_turn::ToolAnswer,
) -> RequestPermissionOutcome {
    match answer {
        claude_turn::ToolAnswer::Allow => {
            if let Some(opt) = request
                .options
                .iter()
                .find(|o| o.kind == PermissionOptionKind::AllowOnce)
                .or_else(|| {
                    request
                        .options
                        .iter()
                        .find(|o| o.kind == PermissionOptionKind::AllowAlways)
                })
                .or_else(|| request.options.first())
            {
                RequestPermissionOutcome::Selected {
                    option_id: opt.option_id.clone(),
                }
            } else {
                RequestPermissionOutcome::Cancelled
            }
        }
        claude_turn::ToolAnswer::Deny => {
            if let Some(opt) = request
                .options
                .iter()
                .find(|o| o.kind == PermissionOptionKind::RejectOnce)
                .or_else(|| {
                    request
                        .options
                        .iter()
                        .find(|o| o.kind == PermissionOptionKind::RejectAlways)
                })
            {
                RequestPermissionOutcome::Selected {
                    option_id: opt.option_id.clone(),
                }
            } else {
                RequestPermissionOutcome::Cancelled
            }
        }
        claude_turn::ToolAnswer::Unanswered => RequestPermissionOutcome::Cancelled,
    }
}

enum Wait<T> {
    Event(SessionEvent),
    Host(T),
    Control(crate::run_controls::Pending),
}

async fn wait_next<F: Future + ?Sized>(
    wire: &mut Antigravity,
    host: std::pin::Pin<&mut F>,
    controls: &mut Option<crate::run_controls::Stream>,
) -> Result<Wait<F::Output>> {
    let selected = async {
        tokio::select! { biased;
            control = crate::run_controls::next(controls) => Wait::Control(control),
            output = host => Wait::Host(output),
        }
    };
    tokio::pin!(selected);
    match wire
        .next_or_control(selected.as_mut())
        .await
        .map_err(|error| match error {
            hagency_runtime::acp::Error::Timeout => Error::Timeout,
            hagency_runtime::acp::Error::Envelope => {
                Error::Protocol("invalid Antigravity ACP event envelope")
            }
            hagency_runtime::acp::Error::State => {
                Error::Protocol("Antigravity ACP session is not running")
            }
            hagency_runtime::acp::Error::Rpc { code, .. } => {
                tracing::warn!(code, "Antigravity ACP prompt returned an RPC error");
                Error::Failed
            }
            _ => Error::Protocol("Antigravity ACP event wait"),
        })?
    {
        ControlUpdate::Event(event) => Ok(Wait::Event(event)),
        ControlUpdate::Control(value) => Ok(value),
    }
}

/// Handle one run control action. Returns `true` when an interrupt was sent.
async fn handle_control(
    wire: &mut Antigravity,
    mut pending: crate::run_controls::Pending,
) -> Result<bool> {
    use crate::run_controls::{Action, Outcome};
    if pending.is_closed() {
        return Ok(false);
    }
    match pending.action {
        Action::Steer { .. } => {
            pending.reply(Outcome::Unsupported);
            Ok(false)
        }
        Action::Interrupt => {
            pending.begin_write();
            let ok = wire.cancel_session().await.is_ok();
            pending.reply(if ok {
                Outcome::Accepted
            } else {
                Outcome::Rejected
            });
            Ok(ok)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn run<H: Host, C: Capture>(
    wire: &mut Antigravity,
    profile: &Profile,
    scope: &Scope,
    dispatch: &str,
    input: &str,
    queue: &ApprovalQueue,
    started: Option<tokio::sync::oneshot::Sender<()>>,
    mut controls: Option<crate::run_controls::Stream>,
    host: &mut H,
    capture: &mut C,
    room_bridge: Option<&RoomMcpBridge>,
    session_replaced: bool,
) -> Result<claude_turn::Outcome> {
    if queue
        .room
        .as_ref()
        .is_some_and(|room| !room.matches(scope, dispatch))
    {
        return Err(Error::Protocol("room tool dispatch differs"));
    }
    let _room_turn = match (room_bridge, queue.room.as_ref()) {
        (Some(bridge), Some(room)) => Some(bridge.begin(room)?),
        _ => None,
    };

    host.start(wire, input).await?;
    capture.bind(wire).await?;

    let session_id = wire.session_id().ok_or(Error::Unknown)?.to_owned();
    if session_replaced {
        host.replace_session(&session_id)?;
    } else {
        host.bind_session(&session_id)?;
    }

    if let Some(stream) = &mut controls {
        stream.activate();
    }
    if let Some(send) = started {
        let _ = send.send(());
    }

    let mut text = String::new();
    let live_item = format!("antigravity:{dispatch}");
    let mut requests = BTreeSet::new();
    let mut returns = BTreeSet::new();
    let mut buffered: VecDeque<SessionEvent> = VecDeque::new();
    let mut stopping = false;

    for _ in 0..MAX_TURN_EVENTS {
        let event = loop {
            if let Some(ev) = buffered.pop_front() {
                break ev;
            }
            if let Some(ev) = wire.take_queued_event() {
                break ev;
            }
            let never = std::future::pending::<()>();
            tokio::pin!(never);
            match wait_next(wire, never.as_mut(), &mut controls).await? {
                Wait::Event(ev) => break ev,
                Wait::Control(action) => {
                    if handle_control(wire, action).await? {
                        stopping = true;
                        controls.take();
                    }
                }
                Wait::Host(()) => unreachable!(),
            }
        };

        match event {
            SessionEvent::Update { update, .. } => match update {
                SessionUpdate::AgentMessageChunk { content, .. } => {
                    if let ContentBlock::Text { text: chunk, .. } = content {
                        if !chunk.is_empty() {
                            text.push_str(&chunk);
                            if let Some(live) = &queue.live_text {
                                live.append(&live_item, &chunk);
                            }
                        }
                    }
                }
                SessionUpdate::ToolCall(info) => {
                    requests.insert(info.tool_call_id);
                }
                SessionUpdate::ToolCallUpdate(update) => {
                    if matches!(
                        update.status,
                        Some(ToolCallStatus::Completed | ToolCallStatus::Failed)
                    ) {
                        returns.insert(update.tool_call_id);
                    }
                }
                SessionUpdate::UsageUpdate { .. } => {
                    // Context-window occupancy notification (`used`/`size`), not billing delta.
                }
                _ => {}
            },

            SessionEvent::PermissionRequest {
                request_id,
                request,
            } => {
                if stopping {
                    let _ = wire
                        .respond_permission(&request_id, RequestPermissionOutcome::Cancelled)
                        .await;
                    continue;
                }
                let raw_name = request.tool_call.effective_name().to_owned();
                let tool_name = if raw_name.starts_with("antigravity.") {
                    raw_name
                } else {
                    format!("antigravity.{raw_name}")
                };
                let arguments = request.tool_call.effective_input();
                let directory = approval_directory(&profile.cwd, &arguments);
                let req_id_str = request_id.as_key();

                let decision = host.permission(
                    &req_id_str,
                    tool_name,
                    arguments,
                    &directory,
                    &request.tool_call,
                );
                tokio::pin!(decision);

                let answer = loop {
                    match wait_next(wire, decision.as_mut(), &mut controls).await? {
                        Wait::Host(answer) => break Some(answer),
                        Wait::Control(action) => {
                            if handle_control(wire, action).await? {
                                stopping = true;
                                controls.take();
                                break Some(claude_turn::ToolAnswer::Unanswered);
                            }
                        }
                        Wait::Event(ev) => {
                            let cancelled = matches!(
                                &ev,
                                SessionEvent::RequestCancelled { request_id: id } if id == &request_id
                            );
                            let ended = matches!(&ev, SessionEvent::PromptCompleted(_));
                            if buffered.len() >= MAX_BUFFERED_EVENTS {
                                return Err(Error::Unknown);
                            }
                            buffered.push_back(ev);
                            if cancelled {
                                break None;
                            }
                            if ended {
                                break None;
                            }
                        }
                    }
                };
                if let Some(answer) = answer {
                    // A shared decision is for one call, including a descriptor read.
                    let outcome = if wire.policy().is_some() && matches!(answer, claude_turn::ToolAnswer::Allow) {
                        request.options.iter()
                            .find(|option| option.kind == PermissionOptionKind::AllowOnce)
                            .map(|option| RequestPermissionOutcome::Selected { option_id: option.option_id.clone() })
                            .unwrap_or(RequestPermissionOutcome::Cancelled)
                    } else {
                        select_permission_outcome(&request, answer)
                    };
                    wire.respond_permission(&request_id, outcome)
                        .await
                        .map_err(|_| Error::Protocol("Antigravity permission response"))?;
                }
            }

            SessionEvent::ElicitationRequest {
                request_id,
                request,
            } => {
                if stopping {
                    let _ = wire
                        .respond_elicitation(
                            &request_id,
                            hagency_runtime::acp::schema::CreateElicitationResponse::Cancel,
                        )
                        .await;
                    continue;
                }
                let questions = elicitation::to_questions(&request);
                let qid = request
                    .elicitation_id
                    .clone()
                    .unwrap_or_else(|| request_id.as_key());
                let waiter = async {
                    match &queue.questions {
                        Some(channel) => {
                            channel
                                .ask(
                                    scope,
                                    dispatch,
                                    qid.clone(),
                                    questions,
                                    Instant::now() + Duration::from_secs(300),
                                )
                                .await
                        }
                        None => None,
                    }
                };
                tokio::pin!(waiter);
                let submitted = loop {
                    match wait_next(wire, waiter.as_mut(), &mut controls).await? {
                        Wait::Host(ans) => break Some(ans),
                        Wait::Control(action) => {
                            if handle_control(wire, action).await? {
                                stopping = true;
                                controls.take();
                                break Some(None);
                            }
                        }
                        Wait::Event(ev) => {
                            let cancelled = matches!(
                                &ev,
                                SessionEvent::RequestCancelled { request_id: id } if id == &request_id
                            ) || matches!(
                                &ev,
                                SessionEvent::ElicitationComplete(n)
                                    if request.elicitation_id.as_deref() == Some(n.elicitation_id.as_str())
                            );
                            let ended = matches!(&ev, SessionEvent::PromptCompleted(_));
                            if buffered.len() >= MAX_BUFFERED_EVENTS {
                                return Err(Error::Unknown);
                            }
                            buffered.push_back(ev);
                            if cancelled || ended {
                                break None;
                            }
                        }
                    }
                };
                if let Some(submitted) = submitted {
                    let answers_ref = submitted.as_ref().map(|a| &a.answers);
                    let response = elicitation::from_answers(&request, answers_ref);
                    wire.respond_elicitation(&request_id, response)
                        .await
                        .map_err(|_| Error::Protocol("Antigravity elicitation response"))?;
                    if let Some(ans) = submitted {
                        ans.accepted();
                    }
                }
            }

            SessionEvent::ElicitationComplete(_) | SessionEvent::RequestCancelled { .. } => {}

            SessionEvent::PromptCompleted(resp) => {
                if let Some(live) = &queue.live_text {
                    if !text.is_empty() {
                        live.complete(&live_item, &text);
                    }
                }
                let (usage, evidence) =
                    if let Some(norm) = resp.usage.as_ref().and_then(|u| u.normalize()) {
                        let ev = AntigravityUsageEvidence::from_normalized(norm, 1, true);
                        capture.observe_usage(ev.clone()).await?;
                        (to_local_usage(norm)?, Some(ev))
                    } else {
                        (crate::unreported_usage(), None)
                    };
                capture
                    .complete(wire, resp.stop_reason, evidence, &text)
                    .await?;

                let status = match resp.stop_reason {
                    StopReason::EndTurn | StopReason::MaxTokens | StopReason::MaxTurnRequests => {
                        if stopping {
                            TurnStatus::Interrupted
                        } else {
                            TurnStatus::Completed
                        }
                    }
                    StopReason::Cancelled => TurnStatus::Interrupted,
                    StopReason::Refusal => TurnStatus::Failed,
                };
                return Ok(claude_turn::Outcome {
                    text,
                    usage,
                    status,
                    requests: requests.len(),
                    returns: returns.len(),
                    cumulative: true,
                    late_failure: None,
                    octos: None,
                });
            }
        }
    }

    Err(Error::Unknown)
}

/// Loopback HTTP MCP bridge exposing Hagency Matrix `RoomTools` to an ACP v1
/// session via `McpServer::Http` with a random per-process bearer token.
pub struct RoomMcpBridge {
    url: String,
    token: String,
    state: Arc<Mutex<Option<ActiveRoomTurn>>>,
    server: JoinHandle<()>,
}

struct ActiveRoomTurn {
    queue: RoomQueue,
    cancel: watch::Sender<bool>,
    seq: AtomicU64,
}

/// Active turn guard for `RoomMcpBridge`. Dropping revokes all in-flight calls.
pub struct RoomMcpTurn(Arc<Mutex<Option<ActiveRoomTurn>>>);

impl Drop for RoomMcpTurn {
    fn drop(&mut self) {
        if let Some(active) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = active.cancel.send(true);
        }
    }
}

impl RoomMcpBridge {
    pub async fn new(tools: RoomTools) -> Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let authority = listener.local_addr()?.to_string();
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(|_| Error::Protocol("room capability unavailable"))?;
        let token = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let url = format!("http://{authority}/matrix");
        let state: Arc<Mutex<Option<ActiveRoomTurn>>> = Arc::new(Mutex::new(None));
        let server_state = state.clone();
        let server_token = token.clone();
        let server = tokio::spawn(async move {
            let connections = Arc::new(Semaphore::new(16));
            let mut tasks = JoinSet::new();
            loop {
                tokio::select! { biased;
                    _ = tasks.join_next(), if !tasks.is_empty() => {},
                    accepted = listener.accept() => {
                        let Ok((socket, peer)) = accepted else { break; };
                        if !peer.ip().is_loopback() { continue; }
                        let Ok(permit) = connections.clone().try_acquire_owned() else { continue; };
                        let (state, token, authority) =
                            (server_state.clone(), server_token.clone(), authority.clone());
                        tasks.spawn(async move {
                            let _permit = permit;
                            let service = hyper::service::service_fn(move |req| {
                                serve_mcp(req, state.clone(), token.clone(), authority.clone(), tools)
                            });
                            let _ = tokio::time::timeout(
                                Duration::from_secs(90),
                                // The deadline belongs to the socket. A later tool call
                                // must not inherit the time spent on discovery or approval.
                                hyper::server::conn::http1::Builder::new()
                                    .keep_alive(false)
                                    .serve_connection(TokioIo::new(socket), service),
                            )
                            .await;
                        });
                    }
                }
            }
        });
        Ok(Self {
            url,
            token,
            state,
            server,
        })
    }

    pub fn mcp_server(&self) -> McpServer {
        McpServer::http(
            MCP_SERVER_NAME,
            self.url.clone(),
            vec![HttpHeader {
                name: "Authorization".to_owned(),
                value: format!("Bearer {}", self.token),
            }],
        )
    }

    pub fn begin(&self, queue: &RoomQueue) -> Result<RoomMcpTurn> {
        let mut locked = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if locked.is_some() {
            return Err(Error::Protocol("room turn already active"));
        }
        *locked = Some(ActiveRoomTurn {
            queue: queue.clone(),
            cancel: watch::channel(false).0,
            seq: AtomicU64::new(1),
        });
        Ok(RoomMcpTurn(self.state.clone()))
    }
}

impl Drop for RoomMcpBridge {
    fn drop(&mut self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.server.abort();
    }
}

fn mcp_response(status: StatusCode, value: Option<Value>) -> Response<Full<Bytes>> {
    let bytes = value.map(|v| v.to_string()).unwrap_or_default();
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(Full::new(Bytes::from(bytes)))
        .expect("static headers")
}

#[tokio::test]
async fn room_mcp_discovery_does_not_lend_its_deadline_to_a_tool_call() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let bridge = RoomMcpBridge::new(RoomTools::history_and_files()).await.unwrap();
    let authority = bridge.url.trim_start_matches("http://").trim_end_matches("/matrix");
    let mut socket = tokio::net::TcpStream::connect(authority).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let request = format!(
        "POST /matrix HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        bridge.token, body.len()
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    tokio::time::timeout(Duration::from_secs(3), socket.read_to_string(&mut response))
        .await.expect("the server should close the discovery socket").unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains("receive_file"));
}

async fn serve_mcp(
    req: Request<Incoming>,
    state: Arc<Mutex<Option<ActiveRoomTurn>>>,
    token: String,
    authority: String,
    tools: RoomTools,
) -> std::result::Result<Response<Full<Bytes>>, Infallible> {
    if req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        != Some(format!("Bearer {token}").as_str())
        || req.headers().contains_key("origin")
        || req.headers().get("host").and_then(|v| v.to_str().ok()) != Some(authority.as_str())
    {
        return Ok(mcp_response(StatusCode::FORBIDDEN, None));
    }
    if req.uri().path() != "/matrix" || req.uri().query().is_some() {
        return Ok(mcp_response(StatusCode::NOT_FOUND, None));
    }
    if req.method() != hyper::Method::POST {
        return Ok(mcp_response(StatusCode::METHOD_NOT_ALLOWED, None));
    }
    let body = tokio::time::timeout(
        Duration::from_secs(5),
        Limited::new(req.into_body(), MCP_MAX_BODY).collect(),
    )
    .await;
    let Ok(Ok(body)) = body else {
        return Ok(mcp_response(StatusCode::PAYLOAD_TOO_LARGE, None));
    };
    let Ok(value) = serde_json::from_slice::<Value>(&body.to_bytes()) else {
        return Ok(mcp_response(StatusCode::BAD_REQUEST, None));
    };
    let id = value.get("id").cloned();
    if value["jsonrpc"] != "2.0" || !value["method"].is_string() {
        return Ok(mcp_response(StatusCode::BAD_REQUEST, None));
    }
    if id.is_none() {
        return Ok(mcp_response(
            if matches!(
                value["method"].as_str(),
                Some("notifications/initialized" | "notifications/roots/list_changed")
            ) {
                StatusCode::ACCEPTED
            } else {
                StatusCode::BAD_REQUEST
            },
            None,
        ));
    }
    let result = match value["method"].as_str().unwrap_or("") {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-06-18",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": MCP_SERVER_NAME, "version": "1" }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools.definitions() })),
        "resources/list" => Ok(json!({ "resources": [] })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "tools/call" => Ok(call_room_tool(&state, tools, &value["params"]).await),
        _ => Err(json!({ "code": -32601, "message": "Method not found" })),
    };
    Ok(mcp_response(
        StatusCode::OK,
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        }),
    ))
}

#[cfg(test)]
#[tokio::test]
async fn agy_missing_send_id_reports_the_advertised_contract_before_dispatch() {
    let state = Arc::new(Mutex::new(None));
    let params = json!({"name":"send_file","arguments":{"path":"private-name.zip"}});
    let result = call_room_tool(&state, RoomTools::history_and_files(), &params).await;
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().unwrap();
    let error: Value = serde_json::from_str(text).unwrap();
    assert_eq!(error["error"], "invalid_room_tool_arguments");
    assert_eq!(error["executed"], false);
    assert_eq!(error["inputSchema"]["required"], json!(["call_id", "path"]));
    assert!(!text.contains("private-name.zip"));
    let hidden = call_room_tool(&state, RoomTools::history(), &params).await;
    assert_eq!(hidden["content"][0]["text"], RoomReply::unavailable().text());
}

#[cfg(test)]
#[tokio::test]
async fn agy_room_bridge_exposes_and_validates_memory_tools_only_when_enabled() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let personal = RoomTools::history_and_files()
        .with_timers()
        .with_roles()
        .with_memory()
        .with_skills();
    let bridge = RoomMcpBridge::new(personal).await.unwrap();
    let authority = bridge
        .url
        .trim_start_matches("http://")
        .trim_end_matches("/matrix");
    let mut socket = tokio::net::TcpStream::connect(authority).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let request = format!(
        "POST /matrix HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        bridge.token,
        body.len()
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    tokio::time::timeout(Duration::from_secs(3), socket.read_to_string(&mut response))
        .await
        .expect("discovery response")
        .unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains("memory_list"));
    assert!(response.contains("memory_propose"));
    assert!(response.contains("skill_read"));
    assert!(response.contains("skill_propose"));

    let state = Arc::new(Mutex::new(None));
    let malformed = json!({"name":"memory_propose","arguments":{"text":"private-note"}});
    let result = call_room_tool(&state, personal, &malformed).await;
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().unwrap();
    let error: Value = serde_json::from_str(text).unwrap();
    assert_eq!(error["error"], "invalid_room_tool_arguments");
    assert_eq!(error["executed"], false);
    assert_eq!(error["tool"], "memory_propose");
    assert!(!text.contains("private-note"));

    for call in [
        json!({"name":"memory_list","arguments":{}}),
        json!({"name":"memory_propose","arguments":{"text":"use metric","reason":"team rule"}}),
        json!({"name":"skill_read","arguments":{"name":"release"}}),
        json!({"name":"skill_propose","arguments":{"name":"release","description":"how we ship","body_md":"run tests","reason":"team rule"}}),
    ] {
        let (name, arguments) = (call["name"].as_str().unwrap(), &call["arguments"]);
        assert!(RoomTools::personal().parse(name, arguments).is_ok(), "{name}: valid arguments, so hiding is what refuses it");
        let hidden = call_room_tool(&state, RoomTools::history_and_files(), &call).await;
        assert_eq!(hidden["content"][0]["text"], RoomReply::unavailable().text());
    }
}

async fn call_room_tool(
    state: &Arc<Mutex<Option<ActiveRoomTurn>>>,
    tools: RoomTools,
    params: &Value,
) -> Value {
    let text_result = |reply: RoomReply| {
        json!({
            "isError": reply.is_error(),
            "content": [{ "type": "text", "text": reply.text() }]
        })
    };
    let Some(name) = params["name"].as_str() else {
        return text_result(RoomReply::unavailable());
    };
    let operation = match tools.parse(name, &params["arguments"]) {
        Ok(operation) => operation,
        Err(hagency_runtime::room_tools::Error::Malformed) => {
            // Only an advertised tool can be malformed. Report the published
            // contract without echoing input or allocating a delivery identity.
            let Some(definition) = tools.definitions().into_iter().find(|d| d["name"] == name) else {
                return text_result(RoomReply::unavailable());
            };
            let error = json!({
                "error": "invalid_room_tool_arguments",
                "executed": false,
                "tool": name,
                "description": definition["description"],
                "inputSchema": definition["inputSchema"],
            });
            return json!({
                "isError": true,
                "content": [{"type": "text", "text": error.to_string()}]
            });
        }
        Err(hagency_runtime::room_tools::Error::Unsupported) => {
            return text_result(RoomReply::unavailable());
        }
    };
    let admission = {
        let locked = state.lock().unwrap_or_else(|e| e.into_inner());
        locked.as_ref().map(|active| {
            let call_id = format!(
                "antigravity:mcp:{}",
                active.seq.fetch_add(1, Ordering::Relaxed)
            );
            (active.queue.clone(), active.cancel.subscribe(), call_id)
        })
    };
    let Some((queue, mut cancel, call_id)) = admission else {
        return text_result(RoomReply::unavailable());
    };
    tokio::select! { biased;
        _ = cancel.changed() => text_result(RoomReply::unavailable()),
        reply = queue.call(operation, call_id, Instant::now() + MCP_CALL_WAIT) => text_result(reply),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn agy_room_bridge_accepts_roots_changed_during_turn_setup() {
        let bridge = RoomMcpBridge::new(RoomTools::history_and_files())
            .await
            .unwrap();
        let authority = bridge
            .url
            .trim_start_matches("http://")
            .trim_end_matches("/matrix");
        let mut socket = tokio::net::TcpStream::connect(authority).await.unwrap();
        let body = r#"{"jsonrpc":"2.0","method":"notifications/roots/list_changed"}"#;
        let request = format!(
            "POST /matrix HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            bridge.token,
            body.len()
        );
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 202"));
        assert!(response.ends_with("\r\n\r\n"));
    }
}
