use super::*;
use crate::hagency::quick_setup::default_spec;
use serde_json::json;

fn claude_models() -> Value {
    json!({"models":[
        {"model":"sonnet","displayName":"Claude Sonnet","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"low"},{"reasoningEffort":"high"}]},
        {"model":"opus","displayName":"Claude Opus","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"},{"reasoningEffort":"max"}]}]})
}
fn codex_models() -> Value {
    json!({"models":[
        {"model":"gpt-mini","displayName":"","supportedReasoningEfforts":[{"reasoningEffort":"low"}]},
        {"model":"gpt-6.1","displayName":"GPT-6.1","isDefault":true,"defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"}]}]})
}
fn ready(claude: Option<Value>, codex: Option<Value>) -> DialogState {
    let mut state = DialogState::new(|runtime| default_name("ann", runtime));
    let probe = |reply: Option<Value>| Some(reply.map(|r| parse_models(&r)).ok_or_else(|| "local_provider_not_signed_in".to_owned()));
    state.probes = [probe(claude), probe(codex)];
    state
}

#[test]
fn provider_default_model_comes_first_and_labels_fall_back_to_the_id() {
    let models = parse_models(&codex_models());
    assert_eq!(models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["gpt-6.1", "gpt-mini"]);
    assert_eq!(models[1].label, "gpt-mini");
    assert!(parse_models(&json!({})).is_empty());
}
#[test]
fn defaults_are_claude_first_model_and_medium() {
    let spec = ready(Some(claude_models()), Some(codex_models())).spec(default_spec).unwrap();
    assert_eq!(spec.name, "ann-claude");
    assert_eq!(spec.runtime, Runtime::Claude);
    assert_eq!(spec.model.as_deref(), Some("sonnet"));
    assert_eq!(spec.reasoning_effort.as_deref(), Some("medium"));
    // One-click policy defaults are kept.
    assert_eq!(spec.high_risk, ::hagency::simple_agent::HIGH_RISK_ASK_OWNER);
}
#[test]
fn only_harnesses_with_models_are_offered() {
    let state = ready(None, Some(codex_models()));
    assert_eq!(state.available(), vec![1]);
    let spec = state.spec(default_spec).unwrap();
    assert_eq!(spec.runtime, Runtime::Codex);
    assert_eq!(spec.model.as_deref(), Some("gpt-6.1"));
    let none = ready(None, None);
    assert!(none.available().is_empty() && !none.checking());
    assert!(none.spec(default_spec).is_err());
}
#[test]
fn chosen_model_and_thinking_map_to_the_profile() {
    let mut state = ready(Some(claude_models()), Some(codex_models()));
    state.model = 1;
    state.thinking = 2;
    let spec = state.spec(default_spec).unwrap();
    assert_eq!(spec.model.as_deref(), Some("opus"));
    assert_eq!(spec.reasoning_effort.as_deref(), Some("high"));
}
#[test]
fn unsupported_thinking_falls_back_to_the_model_default() {
    let models = parse_models(&claude_models());
    assert_eq!(effort_for(&models[1], "low"), "medium");
    let codex = parse_models(&codex_models());
    assert_eq!(effort_for(&codex[0], "low"), "medium");
    assert_eq!(effort_for(&codex[1], "high"), "low"); // no default listed: first offered
    let open = ModelChoice { model: "m".into(), label: "m".into(), efforts: vec![], default_effort: String::new() };
    assert_eq!(effort_for(&open, "high"), "high");
}
#[test]
fn names_follow_the_server_rule() {
    assert_eq!(validate_name("  ann-claude ").unwrap(), "ann-claude");
    assert!(validate_name("   ").is_err());
    assert!(validate_name(&"a".repeat(65)).is_err());
    assert!(validate_name(&"界".repeat(64)).is_ok());
    assert!(validate_name("two\nlines").is_err());
    let mut state = ready(Some(claude_models()), None);
    state.name = String::new();
    assert!(state.spec(default_spec).is_err());
}
#[test]
fn checking_until_every_probe_answers() {
    let mut state = DialogState::new(|runtime| default_name("ann", runtime));
    assert!(state.checking());
    state.probes[0] = Some(Ok(parse_models(&claude_models())));
    assert!(state.checking());
    assert_eq!(state.available(), vec![0]);
}
#[test]
fn default_names_follow_the_harness() {
    assert_eq!(default_name("ben", &Runtime::Codex), "ben-codex");
    assert_eq!(THINKING[DialogState::new(|_| String::new()).thinking], ::hagency::simple_agent::DEFAULT_REASONING_EFFORT);
}

#[test]
fn failures_name_the_step_and_say_what_to_do() {
    let message = failure_message("start-service", "invalid_arguments");
    assert!(message.contains("\"start-service\"") && message.contains("invalid_arguments") && message.contains("malformed"), "{message}");
    assert!(failure_message("models", "zzz").contains("Try again"));
}

/// An unconfirmed policy save points the owner at the unfinished request
/// (the save's receipt recovery) instead of suggesting a blind retry.
#[test]
fn an_unconfirmed_policy_save_says_where_to_check_it() {
    let message = failure_message("save-policy", "agent_policy_recovery_required");
    assert!(message.contains("\"save-policy\"") && message.contains("agent_policy_recovery_required"), "{message}");
    assert!(!message.contains("Try again; the Agent may already exist"), "{message}");
    assert!(message.contains(crate::host::hagency::errors::message("agent_policy_recovery_required").unwrap()), "{message}");
}

/// Creation cannot be called back, and each run uses a fresh idempotency key.
/// A closed `Modal` passes no actions to its content, so a creation's result
/// would be lost if Close went through while it runs: Close waits for it, and
/// a second Open (the first-run check) neither wipes a running creation nor
/// what the owner typed in an open dialog.
#[test]
fn closing_or_reopening_while_creating_keeps_the_running_creation() {
    assert!(!dialog::close_allowed(true), "a running creation keeps the dialog open");
    assert!(dialog::close_allowed(false));
    assert!(!dialog::open_resets(true, true), "reopening shows the running creation");
    assert!(!dialog::open_resets(false, true), "an Open of the dialog on screen keeps the form");
    assert!(dialog::open_resets(false, false));
}

/// The default name is the first free one among the owner's Agents, and
/// arriving names never replace a name the owner typed.
#[test]
fn the_default_name_avoids_the_owners_agents() {
    let taken = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(free_name("ann-claude", &taken(&[])), "ann-claude");
    assert_eq!(free_name("ann-claude", &taken(&["ann-claude"])), "ann-claude-2");
    assert_eq!(free_name("ann-claude", &taken(&["ann-claude", "ann-claude-2"])), "ann-claude-3");
    let listed = json!({"agents":[
        {"displayName":"ann-claude","state":"active"},
        {"displayName":"ann-codex","state":"retired"},
        {"displayName":"old","state":"suspended"}]});
    assert_eq!(taken_names(&listed), taken(&["ann-claude", "old"]));

    let mut state = ready(Some(claude_models()), Some(codex_models()));
    assert!(state.names_listed("ann", taken_names(&listed)));
    assert_eq!(state.name, "ann-claude-2");
    assert_eq!(state.default_for("ann", &Runtime::Codex), "ann-codex", "a retired Agent's name is free");

    let mut typed = ready(Some(claude_models()), Some(codex_models()));
    typed.name = "helper".into();
    assert!(!typed.names_listed("ann", taken_names(&listed)));
    assert_eq!(typed.name, "helper");
}

#[test]
fn a_taken_name_says_what_to_do() {
    for code in ["agent_name_taken", "agent_on_another_device"] {
        let message = failure_message("agents", code);
        assert!(message.contains(code) && !message.contains("may already exist"), "{message}");
    }
}
