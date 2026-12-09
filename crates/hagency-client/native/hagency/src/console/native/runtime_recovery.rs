//! Restarts only saved startup consent, under the same owner and device fence.
//! Take `calls` before `runtime_recovery`; recovery dispatches only Start with saved consent.
use super::*;
use crate::console::{device_execution::DeviceIdentity, owned_runtime::{RuntimeIntent, ServiceRestart, failure_code}};
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, time::{Duration, Instant}};

type RecoveryGate = Arc<dyn Fn() -> bool + Send + Sync>;
const MAX_STARTUP_RETRIES: u8 = 4;

#[derive(Default)]
struct StartupRetry {
    backoff: ServiceRestart,
    attempts: u8,
}
impl StartupRetry {
    fn due(&mut self, now: Instant) -> bool {
        if self.attempts >= MAX_STARTUP_RETRIES || !self.backoff.due(now) { return false; }
        self.attempts += 1;
        true
    }
    fn can_retry(&self, error: &NativeError) -> bool {
        self.attempts < MAX_STARTUP_RETRIES && retryable_start(error)
    }
}

#[derive(Default)]
pub(super) struct StartupRecovery {
    pin: Option<DeviceIdentity>,
    scan: Option<StartupRetry>,
    pending: VecDeque<(RuntimeIntent, StartupRetry)>,
    failed_services: BTreeMap<String, String>,
    stopped: BTreeSet<(String, Option<String>)>,
}
impl StartupRecovery {
    fn stopped(&self, intent: &RuntimeIntent) -> bool {
        self.stopped.iter().any(|(agent, binding)| agent == &intent.agent_id
            && binding.as_ref().is_none_or(|binding| binding == &intent.binding_id))
    }
    fn stop(&mut self, agent: &str, binding: Option<&str>) {
        self.stopped.insert((agent.into(), binding.map(str::to_owned)));
        if binding.is_none() { self.failed_services.remove(agent); }
        self.pending.retain(|(intent, _)| intent.agent_id != agent
            || binding.is_some_and(|binding| binding != intent.binding_id));
    }
    pub(super) fn explicit_start(&mut self, agent: String, binding: Option<String>) {
        if binding.is_none() { self.failed_services.remove(&agent); }
        self.pending.retain(|(intent, _)| intent.agent_id != agent
            || binding.as_ref().is_some_and(|binding| binding != &intent.binding_id));
        self.stopped.remove(&(agent, binding));
    }
    fn next(&mut self, now: Instant) -> Option<(RuntimeIntent, StartupRetry)> {
        let ready = self.pending.iter_mut().position(|(_, retry)|retry.due(now))?;
        self.pending.remove(ready)
    }
    fn failed(&mut self, intent: RuntimeIntent, retry: StartupRetry, error: &NativeError) -> bool {
        if retry.can_retry(error) {
            self.pending.push_back((intent,retry));
            return true;
        }
        if intent.binding_id == "*" && error.code.len() <= 80 && !error.code.is_empty()
            && error.code.bytes().all(|b|b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            self.failed_services.insert(intent.agent_id,error.code.clone());
        }
        false
    }
    fn show_status(&self, agent: &str, value: &mut Value) {
        if self.pending.iter().any(|(intent,_)|intent.agent_id==agent && intent.binding_id=="*") {
            value["service"]["phase"]="enabled_not_running".into();
        } else if let Some(code) = self.failed_services.get(agent) {
            let field = if code=="agent_retired" {"lastError"} else {"startupFailure"};
            value["service"][field]=code.clone().into();
        }
    }
    fn retain_generation(&mut self, pin: &DeviceIdentity) -> bool {
        if self.pin.as_ref().is_none_or(|expected|expected == pin) { return true; }
        self.scan = None;
        self.pending.clear();
        self.failed_services.clear();
        false
    }
}

fn retryable_start(error: &NativeError) -> bool {
    matches!(error.code.as_str(),
        "matrix_authorization_unavailable" | "storage_unavailable" | "server_unavailable"
        | "device_transport_unavailable" | "agent_lease_busy" | "agent_runtime_intent_busy")
}

pub(super) fn explicit_runtime_start(command: &Command) -> Option<(String,Option<String>)> {
    let Command::Local {agent_id,action,input,..} = command else {return None;};
    if input.as_ref().is_some_and(|input|!input["recoveryConsentId"].is_null()) {return None;}
    match action {
        LocalAction::StartAgentService => Some((agent_id.clone(),None)),
        LocalAction::RuntimeStart => Some((agent_id.clone(),Some(input.as_ref()?["bindingId"].as_str()?.into()))),
        _ => None,
    }
}

fn runtime_intent_command(intent: &RuntimeIntent, generation: u64) -> Command {
    let mut input = intent.start_input();
    input["recoveryDeviceGeneration"] = generation.into();
    let service = intent.binding_id == "*";
    if service { input.as_object_mut().unwrap().remove("bindingId"); }
    Command::Local {agent_id:intent.agent_id.clone(),
        action:if service {LocalAction::StartAgentService} else {LocalAction::RuntimeStart},
        input:Some(input),binding_id:(!service).then(||intent.binding_id.clone()),requester:None}
}

impl NativeOwner {
    /// Snapshot and start saved consent once. Entries that hit a transient
    /// preflight error remain eligible for the normal service supervisor.
    pub async fn restore_runtime_intents(&self) -> Result<Value, NativeError> {
        let _guard = self.0.calls.lock().await;
        let mut startup = self.0.runtime_recovery.lock().await;
        let weak = Arc::downgrade(&self.0);
        let admitted: RecoveryGate = Arc::new(move ||weak.upgrade().is_some_and(|owner|!NativeOwner(owner).is_retired()));
        if !admitted() { return Err(failure(401,"management_scope_changed")); }
        let (pin, intents) = match self.runtime_recovery_snapshot(&mut startup).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                if retryable_start(&error) { startup.scan=Some(StartupRetry::default()); }
                return Err(error);
            }
        };
        startup.pending.clear();
        startup.failed_services.clear();
        let mut results = Vec::new();
        for intent in intents {
            if startup.stopped(&intent) { continue; }
            let result = self.execute_admitted_locked(runtime_intent_command(&intent,pin.generation),Some(&admitted)).await;
            results.push(match result {
                Ok(value) => json!({"agentId":intent.agent_id,"bindingId":intent.binding_id,"restored":true,"runtime":value["runtime"]}),
                Err(error) => {
                    let mut report = json!({"agentId":intent.agent_id,"bindingId":intent.binding_id,"restored":false,"error":error.code});
                    report["retrying"]=startup.failed(intent,StartupRetry::default(),&error).into();
                    report
                }
            });
        }
        Ok(json!({"recoveries":results}))
    }

    async fn runtime_recovery_snapshot(&self, startup: &mut StartupRecovery) -> Result<(DeviceIdentity,Vec<RuntimeIntent>),NativeError> {
        let pin = configuration::pin(self).await?;
        if !startup.retain_generation(&pin) { return Err(failure(409,"agent_execution_device_required")); }
        startup.pin = Some(pin.clone());
        let console = &self.0.host.console;
        let intents = console.0.owned_runtime.recovery_intents(console).await
            .map_err(|error|failure(503,failure_code(&Err(error)).unwrap_or("runtime_recovery_state_unavailable")))?;
        if configuration::pin(self).await? != pin { return Err(failure(409,"agent_execution_device_required")); }
        startup.scan = None;
        Ok((pin,intents))
    }

    pub(super) async fn fence_pending_runtime_stop(&self, command: &Command) {
        match command {
            Command::Local {agent_id,action:LocalAction::StopAgentService,..} => self.0.runtime_recovery.lock().await.stop(agent_id,None),
            Command::Local {agent_id,action:LocalAction::RuntimeStop,input:Some(input),..} => {
                if let Some(binding) = input["bindingId"].as_str() {
                    self.0.runtime_recovery.lock().await.stop(agent_id,Some(binding));
                }
            }
            _ => {}
        }
    }

    pub(super) async fn show_queued_startup_recovery(&self, agent: &str, value: &mut Value) {
        if value["service"]["phase"]!="restart_required" || value["service"]["lastError"]!="agent_service_not_running" {return;}
        let startup = self.0.runtime_recovery.lock().await;
        startup.show_status(agent,value);
    }

    async fn reconcile_startup_locked(&self, admitted: &RecoveryGate) -> Result<(),NativeError> {
        let mut startup = self.0.runtime_recovery.lock().await;
        if startup.scan.as_mut().is_some_and(|retry|retry.due(Instant::now())) {
            match self.runtime_recovery_snapshot(&mut startup).await {
                Ok((_,intents)) => {
                    for intent in intents {
                        if !startup.stopped(&intent) { startup.pending.push_back((intent,StartupRetry::default())); }
                    }
                }
                Err(error) => {
                    if startup.scan.as_ref().is_some_and(|retry|!retry.can_retry(&error)) { startup.scan=None; }
                    return Err(error);
                }
            }
        }
        let Some((intent,retry)) = startup.next(Instant::now()) else {return Ok(());};
        let result = async {
            let current = configuration::pin(self).await?;
            if !startup.retain_generation(&current) {return Ok(Value::Null);}
            let console = &self.0.host.console;
            // Recheck the durable intent under the command lock even if an
            // older snapshot contained it. Stop and a newer start supersede it.
            let current_intents = console.0.owned_runtime.recovery_intents(console).await
                .map_err(|error|failure(503,failure_code(&Err(error)).unwrap_or("runtime_recovery_state_unavailable")))?;
            if !current_intents.contains(&intent) {return Ok(Value::Null);}
            self.execute_admitted_locked(runtime_intent_command(&intent,current.generation),Some(admitted)).await
        }.await;
        if let Err(error) = result {
            let queued = retry.can_retry(&error);
            tracing::warn!(stage="agent_service_startup_recovery",agent_id=%intent.agent_id,binding_id=%intent.binding_id,code=%error.code,queued,
                "Agent startup reconciliation could not start an intent");
            startup.failed(intent,retry,&error);
        }
        Ok(())
    }

    pub(crate) async fn reconcile_agent_service(&self, admitted: &RecoveryGate) -> Result<(),NativeError> {
        let Ok(_guard) = self.0.calls.try_lock() else {return Ok(());};
        if !admitted() || self.is_retired() {return Ok(());}
        let startup = self.reconcile_startup_locked(admitted).await;
        if !admitted() || self.is_retired() {return startup;}
        let console = &self.0.host.console;
        let watcher = console.0.owned_runtime.claim_service_recovery(console).await
            .map_err(|error|failure(503,failure_code(&Err(error)).unwrap_or("runtime_stopped")))?;
        if let Some((intent,generation)) = watcher {
            match self.execute_admitted_locked(runtime_intent_command(&intent,generation),Some(admitted)).await {
                Ok(_) => tracing::info!(stage="agent_service_recovery",agent=%intent.agent_id,"Agent service watcher restarted"),
                Err(error) => tracing::warn!(stage="agent_service_recovery",agent=%intent.agent_id,code=%error.code,"Agent service watcher restart failed"),
            }
        }
        startup
    }

    /// Both custody hosts use the same paced recovery loop and command fence.
    pub async fn watch_runtime_recovery(&self, admitted: Arc<dyn Fn() -> bool + Send + Sync>) {
        let period = Duration::from_secs(5);
        let mut delay = period;
        while !self.is_retired() {
            tokio::time::sleep(delay).await;
            if !admitted() || self.is_retired() { continue; }
            match self.reconcile_agent_service(&admitted).await {
                Ok(()) => delay = period,
                Err(error) => {
                    delay = (delay * 2).min(Duration::from_secs(60));
                    tracing::warn!(stage="agent_service_recovery",code=%error.code,retry_in_s=delay.as_secs(),
                        "Agent service reconciliation unavailable");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(agent:&str)->RuntimeIntent {
        RuntimeIntent {agent_id:agent.into(),binding_id:"*".into(),device_id:"fixture_device".into(),
            consent_id:"a".repeat(64),effort:"low".into(),host_files:false,shared_workspace:false,shared_workspace_pin:None}
    }

    #[test]
    fn startup_retry_keeps_other_agents_and_fences_stop_retirement_and_generation() {
        let origin = "https://fixture.test/";
        let (a,_) = crate::console::server_login::fixture_device(origin,"a","@a:test");
        let (b,_) = crate::console::server_login::fixture_device(origin,"b","@b:test");
        let pin_a = DeviceIdentity::from(&a);
        let pin_b = DeviceIdentity::from(&b);
        let mut previous_a = StartupRecovery {pin:Some(pin_a.clone()),..Default::default()};
        previous_a.pending.push_back((intent("old"),StartupRetry::default()));
        assert!(!previous_a.retain_generation(&pin_b));
        assert!(previous_a.pending.is_empty());
        assert!(!previous_a.retain_generation(&pin_b));

        let mut reopened_a = StartupRecovery {pin:Some(pin_a.clone()),..Default::default()};
        for agent in ["unavailable","eligible","stopped"] {
            reopened_a.pending.push_back((intent(agent),StartupRetry::default()));
        }
        reopened_a.stop("stopped",None);
        assert!(reopened_a.stopped(&intent("stopped")));
        let now = Instant::now();
        assert!(reopened_a.next(now).is_none());
        let (failed,retry) = reopened_a.next(now+Duration::from_secs(2)).unwrap();
        assert_eq!(failed.agent_id,"unavailable");
        assert!(retryable_start(&failure(503,"storage_unavailable")));
        assert!(!retryable_start(&failure(410,"agent_retired")));
        reopened_a.pending.push_back((failed,retry));
        assert_eq!(reopened_a.next(now+Duration::from_secs(2)).unwrap().0.agent_id,"eligible");
        let mut changed = pin_a;
        changed.generation+=1;
        assert!(!reopened_a.retain_generation(&changed));
        assert!(reopened_a.pending.is_empty());
    }

    fn stopped_status() -> Value {
        json!({"service":{"phase":"restart_required","lastError":"agent_service_not_running"}})
    }

    #[test]
    fn permanent_startup_errors_never_enter_the_recovery_queue() {
        for code in ["agent_runtime_ledger_unavailable", "agent_runtime_executable_changed", "codex_binary_unavailable",
            "provider_unavailable", "provider_authorization_lost", "unrecognized_503"] {
            let mut startup = StartupRecovery::default();
            assert!(!startup.failed(intent("agent"),StartupRetry::default(),&failure(503,code)));
            assert!(startup.pending.is_empty());
            let mut value = stopped_status();
            startup.show_status("agent",&mut value);
            assert_eq!(value["service"]["phase"],"restart_required");
            assert_eq!(value["service"]["startupFailure"],code);
        }
    }

    #[test]
    fn exhausted_startup_retries_preserve_restart_status_and_last_failure() {
        let error = failure(503,"storage_unavailable");
        let mut startup = StartupRecovery::default();
        assert!(startup.failed(intent("agent"),StartupRetry::default(),&error));
        let mut now = Instant::now();
        assert!(startup.next(now).is_none());
        for (index,seconds) in [2,4,8,16].into_iter().enumerate() {
            let mut value = stopped_status();
            startup.show_status("agent",&mut value);
            assert_eq!(value["service"]["phase"],"enabled_not_running");
            now += Duration::from_secs(seconds);
            let (intent,retry) = startup.next(now).unwrap();
            assert_eq!(retry.attempts as usize,index+1);
            assert_eq!(startup.failed(intent,retry,&error),index+1<MAX_STARTUP_RETRIES as usize);
        }
        assert!(startup.next(now+Duration::from_secs(60)).is_none());
        let mut value = stopped_status();
        startup.show_status("agent",&mut value);
        assert_eq!(value["service"]["phase"],"restart_required");
        assert_eq!(value["service"]["startupFailure"],error.code);
    }

    #[test]
    fn explicit_start_clears_only_its_stop_fence() {
        let mut startup = StartupRecovery::default();
        startup.stop("agent",None);
        startup.stop("other",None);
        let saved = intent("agent");
        assert!(explicit_runtime_start(&runtime_intent_command(&saved,1)).is_none());
        let command = Command::Local {agent_id:"agent".into(),action:LocalAction::StartAgentService,input:Some(json!({})),
            binding_id:None,requester:None};
        let (agent,binding) = explicit_runtime_start(&command).unwrap();
        startup.explicit_start(agent,binding);
        assert!(!startup.stopped(&saved));
        assert!(startup.stopped(&intent("other")));

        let mut room = intent("agent");
        room.binding_id="room-a".into();
        startup.stop("agent",Some("room-a"));
        startup.stop("agent",Some("room-b"));
        let command = Command::Local {agent_id:"agent".into(),action:LocalAction::RuntimeStart,input:Some(json!({"bindingId":"room-a"})),
            binding_id:None,requester:None};
        let (agent,binding) = explicit_runtime_start(&command).unwrap();
        startup.explicit_start(agent,binding);
        assert!(!startup.stopped(&room));
        room.binding_id="room-b".into();
        assert!(startup.stopped(&room));
    }
}
