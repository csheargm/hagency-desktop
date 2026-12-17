//! Which Agent setup reuses, and that a missing owner chat fails setup.
use super::*;
use std::sync::Mutex;

/// Lists one active Agent `a9` named "dan-agent"; `owner_direct` is the
/// reply to `EnsureAgentOwnerDirect`.
struct Server {
    log: Mutex<Vec<Command>>,
    owner_direct: Result<Value, &'static str>,
}
impl CommandExecutor for Server {
    fn execute(&self, command: Command) -> CommandFuture<'_> {
        let reply = match &command {
            Command::Projects => Ok(json!({"projects":[{"id":"p1","spaceId":"!s:x","active":true}]})),
            Command::Agents => Ok(json!({"agents":[{"id":"a9","puppetMxid":"@_hagency_agt_9:x","displayName":"dan-agent","state":"active"}]})),
            Command::CreateAgent { .. } => Ok(json!({"creation":{"agent":{"id":"a1","puppetMxid":"@_hagency_agt_1:x"}}})),
            Command::Provider { action: ProviderAction::UseLocal } => Ok(json!({"credentialRef":"codex-shared:1"})),
            Command::Provider { action: ProviderAction::Models } => Ok(json!({"models":[{"model":"gpt-6.1"}]})),
            Command::Local { action: LocalAction::AgentPolicy, .. } => Ok(json!({"policy":{"revision":1,"policy":{"requests":"AskOwner"}}})),
            Command::EnsureAgentOwnerDirect { .. } => self.owner_direct.clone().map_err(failure),
            _ => Ok(json!({})),
        };
        self.log.lock().unwrap().push(command);
        Box::pin(async move { reply })
    }
}
fn server(owner_direct: Result<Value, &'static str>) -> Server {
    Server { log: Mutex::new(vec![]), owner_direct }
}
fn spec() -> SimpleAgentSpec {
    SimpleAgentSpec { name: "dan-agent".into(), runtime: Runtime::Codex, model: None, workspace_root: None, reservation: 0, daily_budget: DAILY_TOKEN_BUDGET, high_risk: HIGH_RISK_DENY, reasoning_effort: None }
}
fn created(server: &Server) -> bool {
    server.log.lock().unwrap().iter().any(|c| matches!(c, Command::CreateAgent { .. }))
}

/// Regression: `@dan:alpha` and `@dan:beta` both asked for "dan-agent" and
/// the second requester was handed the first one's Agent by display name.
#[tokio::test]
async fn known_identity_never_reuses_an_agent_by_display_name() {
    let server = server(Ok(json!({"roomId":"!dm:x"})));
    let report = create_simple_agent_as(&server, &spec(), AgentIdentity::Known(None)).await.unwrap();
    assert_eq!(report.agent_id, "a1");
    assert!(created(&server));
}

#[tokio::test]
async fn known_identity_reuses_exactly_the_stored_agent_id() {
    let server = server(Ok(json!({"roomId":"!dm:x"})));
    let report = create_simple_agent_as(&server, &spec(), AgentIdentity::Known(Some("a9"))).await.unwrap();
    assert_eq!(report.agent_id, "a9");
    assert!(!created(&server));
}

/// Regression: an `EnsureAgentOwnerDirect` failure was dropped with `.ok()`
/// and setup reported a ready Agent with no owner chat for approvals.
#[tokio::test]
async fn owner_chat_failure_fails_setup() {
    let failing = server(Err("matrix_unavailable"));
    let error = create_simple_agent(&failing, &spec()).await.unwrap_err();
    assert_eq!(error.code, "matrix_unavailable");
    let missing = server(Ok(json!({})));
    assert_eq!(create_simple_agent(&missing, &spec()).await.unwrap_err().code, "owner_direct_room_missing");
}

/// Regression: a second Create with the same name made another Agent and chat.
#[test]
fn an_agent_is_reused_by_name_unless_clearly_gone() {
    for state in ["active", "creating", "paused", "pending"] {
        assert!(super::agents::is_reusable(&json!({"state":state})), "{state}");
    }
    for state in ["retired", "removed", "failed"] {
        assert!(!super::agents::is_reusable(&json!({"state":state})), "{state}");
    }
}

/// Lists one Agent named "dan-agent" with `agent`'s fields; this device is
/// `dev-here`. `device_required` makes the first model read ask for a device.
struct Owner {
    log: Mutex<Vec<Command>>,
    agent: Value,
    device_required: Mutex<bool>,
}
impl CommandExecutor for Owner {
    fn execute(&self, command: Command) -> CommandFuture<'_> {
        let mut listed = self.agent.clone();
        listed["id"] = json!("a9");
        listed["puppetMxid"] = json!("@_hagency_agt_9:x");
        listed["displayName"] = json!("dan-agent");
        let reply = match &command {
            Command::Projects => Ok(json!({"projects":[{"id":"p1","spaceId":"!s:x","active":true}]})),
            Command::Agents => Ok(json!({"agents":[listed]})),
            Command::Devices => Ok(json!({"devices":[],"currentDeviceId":"dev-here"})),
            Command::AgentDetails { .. } => Ok(json!({"agent":listed})),
            Command::CreateAgent { .. } => Ok(json!({"creation":{"agent":{"id":"a1","puppetMxid":"@_hagency_agt_1:x"}}})),
            Command::Provider { action: ProviderAction::UseLocal } => Ok(json!({"credentialRef":"codex-shared:1"})),
            Command::Provider { action: ProviderAction::Models } => Ok(json!({"models":[{"model":"gpt-6.1"}]})),
            Command::Local { action: LocalAction::AgentModel, .. } if std::mem::take(&mut *self.device_required.lock().unwrap()) => {
                Err(failure("agent_execution_device_required"))
            }
            Command::Local { action: LocalAction::AgentPolicy, .. } => Ok(json!({"policy":{"revision":1,"policy":{"requests":"AskOwner"}}})),
            Command::EnsureAgentOwnerDirect { .. } => Ok(json!({"roomId":"!dm:x"})),
            _ => Ok(json!({})),
        };
        self.log.lock().unwrap().push(command);
        Box::pin(async move { reply })
    }
}
fn owner(agent: Value, device_required: bool) -> Owner {
    Owner { log: Mutex::new(vec![]), agent, device_required: Mutex::new(device_required) }
}

fn did(owner: &Owner, wanted: impl Fn(&Command) -> bool) -> bool {
    owner.log.lock().unwrap().iter().any(wanted)
}
/// Setup changed the Agent: saved a model or policy, moved it or started it.
fn touched(owner: &Owner) -> bool {
    did(owner, |c| {
        matches!(
            c,
            Command::AssignAgentToCurrentDevice { .. }
                | Command::Local { action: LocalAction::SaveAgentModel | LocalAction::SaveAgentPolicy | LocalAction::StartAgentService, .. }
        )
    })
}

/// Regression (B1): a second Mac's Create with the default name took over the
/// owner's working Agent of that name: it moved it here with no confirmation,
/// reset its model and policy and started it with `takeover`. A working,
/// paused or leaving Agent of that name is now left alone.
#[tokio::test]
async fn create_by_name_never_takes_a_working_agent() {
    for agent in [
        json!({"state":"active","executionDeviceId":"dev-other","generation":3}),
        json!({"state":"creating","executionDeviceId":"dev-other","generation":1}),
        json!({"state":"active","executionDeviceId":"dev-here","generation":2}),
        json!({"state":"suspended","executionDeviceId":"dev-here","generation":2}),
        json!({"state":"suspended","executionDeviceId":null,"generation":2}),
        json!({"state":"retiring","generation":2}),
    ] {
        let owner = owner(agent.clone(), false);
        let error = create_simple_agent(&owner, &spec()).await.unwrap_err();
        assert_eq!(error.code, NAME_TAKEN, "{agent}");
        assert!(!touched(&owner), "{agent}");
        assert!(!did(&owner, |c| matches!(c, Command::CreateAgent { .. })), "{agent}");
    }
}

/// An Agent no device runs yet, or one this device was still creating, is the
/// shell an earlier Create left: setup finishes it instead of making another.
#[tokio::test]
async fn create_by_name_finishes_its_own_unfinished_agent() {
    for agent in [
        json!({"state":"active","executionDeviceId":null,"generation":1}),
        json!({"state":"creating","generation":1}),
        json!({"state":"creating","executionDeviceId":"dev-here","generation":1}),
    ] {
        let owner = owner(agent.clone(), false);
        let report = create_simple_agent(&owner, &spec()).await.unwrap();
        assert_eq!(report.agent_id, "a9", "{agent}");
        assert!(!did(&owner, |c| matches!(c, Command::CreateAgent { .. })), "{agent}");
    }
}

/// [`Owner`], except that the details read before a device move report the
/// Agent on `dev-other`.
struct Elsewhere<'a>(&'a Owner);
impl CommandExecutor for Elsewhere<'_> {
    fn execute(&self, command: Command) -> CommandFuture<'_> {
        if matches!(command, Command::AgentDetails { .. }) {
            self.0.log.lock().unwrap().push(command);
            return Box::pin(async { Ok(json!({"agent":{"id":"a9","executionDeviceId":"dev-other","generation":4}})) });
        }
        self.0.execute(command)
    }
}

/// Setup assigns this device only to an Agent no device runs; one that turns
/// out to run elsewhere stops setup before anything is saved or moved.
#[tokio::test]
async fn setup_assigns_only_an_agent_no_device_runs() {
    let unassigned = owner(json!({"state":"creating","executionDeviceId":null,"generation":1}), true);
    create_simple_agent(&unassigned, &spec()).await.unwrap();
    assert!(did(&unassigned, |c| matches!(c, Command::AssignAgentToCurrentDevice { .. })));

    let here = owner(json!({"state":"creating","executionDeviceId":"dev-here","generation":1}), true);
    let error = create_simple_agent(&Elsewhere(&here), &spec()).await.unwrap_err();
    assert_eq!(error.code, ON_ANOTHER_DEVICE);
    assert!(!touched(&here));
}

#[test]
fn only_an_unassigned_or_own_creating_agent_may_be_finished_by_name() {
    use super::agents::may_finish_by_name;
    assert!(may_finish_by_name(&json!({"state":"active"}), None));
    assert!(may_finish_by_name(&json!({"state":"creating","executionDeviceId":""}), Some("d")));
    assert!(may_finish_by_name(&json!({"state":"creating","executionDeviceId":"d"}), Some("d")));
    assert!(!may_finish_by_name(&json!({"state":"creating","executionDeviceId":"d"}), Some("e")));
    assert!(!may_finish_by_name(&json!({"state":"creating","executionDeviceId":"d"}), None));
    assert!(!may_finish_by_name(&json!({"state":"active","executionDeviceId":"d"}), Some("d")));
    assert!(!may_finish_by_name(&json!({"state":"suspended"}), None));
    assert!(!may_finish_by_name(&json!({"state":"retiring"}), None));
}
