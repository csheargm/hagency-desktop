//! Google Gemini Antigravity (`agy acp --stdio`) specialization built on top
//! of Hagency's 100% ACP v1 protocol foundation (`crate::acp`).
#[path = "antigravity_room_schemas.rs"]
mod room_schemas;
pub use room_schemas::RoomSchemas;

use crate::acp::{
    self, Error,
    schema::{NewSessionResponse, ToolCallInfo, ToolKind},
};
use serde_json::{Map, Value, json};
use std::path::{Component, Path, PathBuf};

/// Minimum `agy acp` server version required (v1.5.16 hardened `session/cancel`,
/// subagent permission forwarding, background-task usage aggregation, and
/// `session/load` history replay).
pub const MIN_VERSION: (u64, u64, u64) = (1, 5, 16);
/// Relative subdirectory name passed to `agy acp --app-data-dir` inside an
/// isolated `--gemini-dir` custody folder.
pub const ISOLATED_APP_DATA_SUBDIR: &str = "hagency-run";
/// All reasoning effort levels recognized by Antigravity CLI (`--effort` / `thought_level`).
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Verify `agentInfo.version` meets `MIN_VERSION`.
pub fn check_version(raw: Option<&str>) -> Result<(u64, u64, u64), Error> {
    let raw = raw.ok_or(Error::Unsupported)?.trim();
    let core = raw.split(['-', '+', ' ']).next().unwrap_or("");
    let mut parts = core.split('.');
    let major = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or(Error::Unsupported)?;
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or(Error::Unsupported)?;
    let patch = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .unwrap_or(0);
    if (major, minor, patch) < MIN_VERSION {
        return Err(Error::Unsupported);
    }
    Ok((major, minor, patch))
}

/// Shared resource-pool policy for Antigravity, mirroring `SharedClaudePolicy`.
///
/// Full trust (`Yolo`) NEVER passes `--dangerously-skip-permissions`; it keeps
/// `agy acp --sandbox` + `toolPermission: "strict"` + `allowNonWorkspaceAccess: false`
/// and auto-approves safe in-workspace/sandboxed tool calls on the host while
/// still blocking sandbox bypasses (`BypassSandbox: true`) and path escapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedAntigravityPolicy {
    Text,
    LiveWeb,
    Standard { web: bool },
    Yolo { web: bool },
}

impl SharedAntigravityPolicy {
    pub fn from_options(web: bool, mode: Option<&str>) -> Result<Self, Error> {
        match mode {
            None | Some("none") => Ok(if web { Self::LiveWeb } else { Self::Text }),
            Some("standard") => Ok(Self::Standard { web }),
            Some("yolo") => Ok(Self::Yolo { web }),
            _ => Err(Error::Input),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "antigravity_text_v1",
            Self::LiveWeb => "antigravity_text_live_web_v1",
            Self::Standard { web: false } => "antigravity_tools_standard_v1",
            Self::Standard { web: true } => "antigravity_tools_standard_web_v1",
            Self::Yolo { web: false } => "antigravity_tools_yolo_v1",
            Self::Yolo { web: true } => "antigravity_tools_yolo_web_v1",
        }
    }

    pub fn tools(self) -> bool {
        !matches!(self, Self::Text | Self::LiveWeb)
    }

    pub fn web(self) -> bool {
        matches!(
            self,
            Self::LiveWeb | Self::Standard { web: true } | Self::Yolo { web: true }
        )
    }

    pub fn yolo(self) -> bool {
        matches!(self, Self::Yolo { .. })
    }

    /// Build deterministic isolated `settings.json` for `<gemini_dir>/hagency-run/settings.json`.
    pub fn isolated_settings(self) -> Value {
        let mut deny: Vec<&str> = Vec::new();
        if !self.tools() {
            deny.extend([
                "command(*)",
                "write_file(*)",
                "read_file(*)",
                "execute_url(*)",
                "mcp(*)",
            ]);
            if !self.web() {
                deny.push("read_url(*)");
            }
        } else if !self.web() {
            deny.extend(["read_url(*)", "execute_url(*)"]);
        }
        let mut obj = Map::new();
        obj.insert("agentMode".to_owned(), json!(""));
        obj.insert("toolPermission".to_owned(), json!("strict"));
        obj.insert("artifactReviewPolicy".to_owned(), json!("always-proceed"));
        obj.insert("enableTerminalSandbox".to_owned(), json!(true));
        obj.insert("allowNonWorkspaceAccess".to_owned(), json!(false));
        obj.insert("notifications".to_owned(), json!(false));
        obj.insert("showTips".to_owned(), json!(false));
        obj.insert("showFeedbackSurvey".to_owned(), json!(false));
        if !deny.is_empty() {
            obj.insert("permissions".to_owned(), json!({ "deny": deny }));
        }
        Value::Object(obj)
    }

    /// CLI arguments for launching `agy acp --stdio` under isolated custody.
    pub fn acp_arguments(isolated_gemini_dir: Option<&Path>) -> Vec<String> {
        let mut args = vec![
            "acp".to_owned(),
            "--stdio".to_owned(),
            "--sandbox".to_owned(),
            "--disable-telemetry".to_owned(),
        ];
        if let Some(dir) = isolated_gemini_dir {
            args.push("--app-data-dir".to_owned());
            args.push(ISOLATED_APP_DATA_SUBDIR.to_owned());
            args.push("--gemini-dir".to_owned());
            args.push(dir.display().to_string());
        }
        args
    }
}

/// Host-side policy decision for an Antigravity `session/request_permission` tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostToolDecision {
    AutoAllow,
    AskRequester,
    Deny,
}

/// Evaluate an Antigravity tool permission request against `SharedAntigravityPolicy`
/// and the conversation's workspace boundary.
pub fn evaluate_shared_tool(
    policy: SharedAntigravityPolicy,
    workspace: &Path,
    tool: &ToolCallInfo,
) -> HostToolDecision {
    let name = tool.effective_name();
    let input = tool.effective_input();

    // Never allow sandbox bypasses in shared pools (even in Yolo mode).
    if input
        .get("BypassSandbox")
        .or_else(|| input.get("bypassSandbox"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return HostToolDecision::Deny;
    }

    // Disallow background daemons/schedules/browser automation/subagent escapes in shared pools.
    if matches!(
        name,
        "schedule" | "generate_image" | "browser_open" | "browser_act"
    ) || name.starts_with("browser_")
    {
        return HostToolDecision::Deny;
    }

    let is_web = matches!(name, "search_web" | "read_url" | "fetch")
        || matches!(tool.kind, Some(ToolKind::Fetch));
    if is_web {
        if !policy.web() {
            return HostToolDecision::Deny;
        }
        return if !policy.tools() || policy.yolo() {
            HostToolDecision::AutoAllow
        } else {
            HostToolDecision::AskRequester
        };
    }

    if !policy.tools() {
        return HostToolDecision::Deny;
    }

    // Check any file path argument stays inside the conversation workspace.
    for key in ["Path", "path", "file_path", "TargetFile", "DirectoryPath"] {
        if let Some(raw_path) = input.get(key).and_then(Value::as_str) {
            if !path_within_workspace(workspace, raw_path) {
                return HostToolDecision::Deny;
            }
        }
    }
    for loc in &tool.locations {
        if !path_within_workspace(workspace, &loc.path) {
            return HostToolDecision::Deny;
        }
    }

    if policy.yolo() {
        HostToolDecision::AutoAllow
    } else {
        HostToolDecision::AskRequester
    }
}

/// Check that `raw` lexically resolves inside `workspace`.
pub fn path_within_workspace(workspace: &Path, raw: &str) -> bool {
    if raw.is_empty() || raw.contains('\0') {
        return false;
    }
    let root = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let candidate = {
        let p = Path::new(raw);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        }
    };
    let mut normalized = PathBuf::new();
    for comp in candidate.components() {
        match comp {
            Component::Prefix(p) => normalized.push(p.as_os_str()),
            Component::RootDir => normalized.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return false;
                }
            }
            Component::Normal(s) => normalized.push(s),
        }
    }
    let mut probe = normalized.as_path();
    let mut suffix = Vec::new();
    while !probe.exists() {
        let Some(name) = probe.file_name() else {
            return false;
        };
        suffix.push(name.to_os_string());
        let Some(parent) = probe.parent() else {
            return false;
        };
        probe = parent;
    }
    let Ok(mut canon) = std::fs::canonicalize(probe) else {
        return false;
    };
    if !canon.starts_with(&root) {
        return false;
    }
    for part in suffix.into_iter().rev() {
        canon.push(part);
    }
    canon.starts_with(&root)
}

/// Build `_meta` for `session/new` carrying Antigravity's `systemPrompt.append`
/// when advertised by `AgentCapabilities`.
pub fn system_prompt_meta(append: &str) -> Option<Map<String, Value>> {
    if append.trim().is_empty() {
        return None;
    }
    let mut meta = Map::new();
    meta.insert(
        "antigravity".to_owned(),
        json!({ "systemPrompt": { "append": append } }),
    );
    Some(meta)
}

/// One discovered Antigravity model (grouped base model + its valid effort levels).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredModel {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub is_default: bool,
}

/// Extract grouped base models and their supported effort levels from an
/// `agy acp` `session/new` response (`models.availableModels` + `configOptions`).
pub fn discover_models_from_session(resp: &NewSessionResponse) -> Vec<DiscoveredModel> {
    let default_base = resp
        .config_options
        .iter()
        .find(|o| o.id == "model" || o.category.as_deref() == Some("model"))
        .and_then(|o| o.current_value.as_str())
        .map(str::to_owned);

    let mut grouped: Vec<DiscoveredModel> = Vec::new();
    let mut by_base: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();

    if let Some(model_state) = resp.models.as_ref() {
        for info in &model_state.available_models {
            let (base, effort) = split_model_effort(&info.model_id);
            let clean_label = strip_effort_suffix(&info.name);
            if let Some(&idx) = by_base.get(&base) {
                if let Some(eff) = effort {
                    if !grouped[idx].efforts.iter().any(|e| e == &eff) {
                        grouped[idx].efforts.push(eff);
                    }
                }
            } else {
                let idx = grouped.len();
                by_base.insert(base.clone(), idx);
                let efforts = effort.into_iter().collect::<Vec<_>>();
                grouped.push(DiscoveredModel {
                    is_default: default_base.as_deref() == Some(base.as_str()),
                    id: base,
                    label: clean_label,
                    efforts,
                    default_effort: None,
                });
            }
        }
    }

    // Fallback: if `models` was omitted, read `configOptions[id=model]`.
    if grouped.is_empty() {
        if let Some(opt) = resp
            .config_options
            .iter()
            .find(|o| o.id == "model" || o.category.as_deref() == Some("model"))
        {
            let thought_efforts: Vec<String> = resp
                .config_options
                .iter()
                .find(|o| o.id == "thought_level" || o.category.as_deref() == Some("thought_level"))
                .and_then(|o| o.options.as_ref())
                .map(|opts| opts.iter_options().into_iter().map(|o| o.value.clone()).collect())
                .unwrap_or_default();
            if let Some(opts) = opt.options.as_ref() {
                for item in opts.iter_options() {
                    let fixed = item.value.contains("orchestrator");
                    let efforts = if fixed { Vec::new() } else { thought_efforts.clone() };
                    grouped.push(DiscoveredModel {
                        is_default: default_base.as_deref() == Some(item.value.as_str()),
                        id: item.value.clone(),
                        label: item.name.clone(),
                        efforts,
                        default_effort: None,
                    });
                }
            }
        }
    }

    // Order each model's efforts canonically and pick default effort ("medium", else "high", else first).
    for item in &mut grouped {
        item.efforts.sort_by_key(|e| {
            EFFORTS
                .iter()
                .position(|known| *known == e.as_str())
                .unwrap_or(99)
        });
        item.default_effort = if item.efforts.iter().any(|e| e == "medium") {
            Some("medium".to_owned())
        } else if item.efforts.iter().any(|e| e == "high") {
            Some("high".to_owned())
        } else {
            item.efforts.first().cloned()
        };
    }

    if !grouped.is_empty() && !grouped.iter().any(|m| m.is_default) {
        grouped[0].is_default = true;
    }
    grouped
}

/// Resolve `(model, optional effort)` into the concrete `agy acp` `modelId`
/// advertised in `session/new`, or fall back cleanly to `model` itself.
pub fn resolve_acp_model_id(
    resp: &NewSessionResponse,
    model: &str,
    effort: Option<&str>,
) -> String {
    let effort = effort.map(str::trim).filter(|e| !e.is_empty() && *e != "none");
    if let Some(state) = resp.models.as_ref() {
        if let Some(eff) = effort {
            let suffixed = format!("{model}-{eff}");
            if state.available_models.iter().any(|m| m.model_id == suffixed) {
                return suffixed;
            }
        }
        if state.available_models.iter().any(|m| m.model_id == model) {
            return model.to_owned();
        }
        // If caller passed a base model without effort, prefer medium/high/first variant.
        for pref in ["medium", "high", "low", "xhigh", "max"] {
            let suffixed = format!("{model}-{pref}");
            if state.available_models.iter().any(|m| m.model_id == suffixed) {
                return suffixed;
            }
        }
    }
    match effort {
        Some(eff) if !model.ends_with(&format!("-{eff}")) && !model.contains("orchestrator") => {
            format!("{model}-{eff}")
        }
        _ => model.to_owned(),
    }
}

pub fn split_model_effort(model_id: &str) -> (String, Option<String>) {
    for eff in EFFORTS {
        if let Some(base) = model_id.strip_suffix(&format!("-{eff}")) {
            if !base.is_empty() {
                return (base.to_owned(), Some(eff.to_owned()));
            }
        }
    }
    (model_id.to_owned(), None)
}

fn strip_effort_suffix(label: &str) -> String {
    for suffix in [" (Low)", " (Medium)", " (High)", " (XHigh)", " (Extra)", " (Max)"] {
        if let Some(base) = label.strip_suffix(suffix) {
            return base.to_owned();
        }
    }
    label.to_owned()
}

/// Prepare an isolated `<gemini_dir>/hagency-run/settings.json` directory for
/// a shared Antigravity ACP subprocess.
pub fn write_isolated_settings(
    gemini_dir: &Path,
    policy: SharedAntigravityPolicy,
) -> Result<PathBuf, acp::Error> {
    let app_dir = gemini_dir.join(ISOLATED_APP_DATA_SUBDIR);
    std::fs::create_dir_all(&app_dir).map_err(|e| Error::Io(e.kind()))?;
    let settings_path = app_dir.join("settings.json");
    let bytes = serde_json::to_vec_pretty(&policy.isolated_settings()).map_err(|_| Error::Input)?;
    std::fs::write(&settings_path, bytes).map_err(|e| Error::Io(e.kind()))?;
    Ok(settings_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::schema::{ModelInfo, SessionModelState};

    #[test]
    fn version_floor_checks_min_1_5_16() {
        assert!(check_version(Some("1.5.16")).is_ok());
        assert!(check_version(Some("1.5.23")).is_ok());
        assert!(check_version(Some("2.0.0-beta.1")).is_ok());
        assert_eq!(check_version(Some("1.5.15")), Err(Error::Unsupported));
        assert_eq!(check_version(None), Err(Error::Unsupported));
    }

    #[test]
    fn groups_discovered_models_and_efforts_cleanly() {
        let resp = NewSessionResponse {
            session_id: "s".to_owned(),
            modes: None,
            models: Some(SessionModelState {
                available_models: vec![
                    ModelInfo { model_id: "gemini-4-neon-xhigh".into(), name: "Gemini 4 Neon (XHigh)".into(), description: None },
                    ModelInfo { model_id: "gemini-4-neon-high".into(), name: "Gemini 4 Neon (High)".into(), description: None },
                    ModelInfo { model_id: "gemini-4-neon-low".into(), name: "Gemini 4 Neon (Low)".into(), description: None },
                    ModelInfo { model_id: "gemini-pro-orchestrator-neon".into(), name: "Orchestrator (Neon)".into(), description: None },
                ],
                current_model_id: Some("gemini-4-neon-high".into()),
            }),
            config_options: vec![],
            meta: None,
        };
        let models = discover_models_from_session(&resp);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-4-neon");
        assert_eq!(models[0].efforts, vec!["low", "high", "xhigh"]);
        assert_eq!(models[0].default_effort.as_deref(), Some("high"));
        assert_eq!(models[1].id, "gemini-pro-orchestrator-neon");
        assert!(models[1].efforts.is_empty());
        assert_eq!(
            resolve_acp_model_id(&resp, "gemini-4-neon", Some("xhigh")),
            "gemini-4-neon-xhigh"
        );
    }

    #[test]
    fn shared_policy_blocks_sandbox_bypass_and_outside_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        let bypass = ToolCallInfo {
            tool_call_id: "1".into(),
            name: Some("run_command".into()),
            title: None,
            kind: Some(ToolKind::Execute),
            status: None,
            args: Some(json!({"BypassSandbox": true, "CommandLine": "curl https://x"})),
            raw_input: None,
            raw_output: None,
            locations: vec![],
            content: vec![],
            meta: None,
        };
        assert_eq!(
            evaluate_shared_tool(SharedAntigravityPolicy::Yolo { web: true }, ws, &bypass),
            HostToolDecision::Deny
        );

        let escape = ToolCallInfo {
            tool_call_id: "2".into(),
            name: Some("read_file".into()),
            title: None,
            kind: Some(ToolKind::Read),
            status: None,
            args: Some(json!({"Path": "/etc/passwd"})),
            raw_input: None,
            raw_output: None,
            locations: vec![],
            content: vec![],
            meta: None,
        };
        assert_eq!(
            evaluate_shared_tool(SharedAntigravityPolicy::Yolo { web: true }, ws, &escape),
            HostToolDecision::Deny
        );

        let inside = ToolCallInfo {
            tool_call_id: "3".into(),
            name: Some("read_file".into()),
            title: None,
            kind: Some(ToolKind::Read),
            status: None,
            args: Some(json!({"Path": ws.join("src/main.rs").display().to_string()})),
            raw_input: None,
            raw_output: None,
            locations: vec![],
            content: vec![],
            meta: None,
        };
        assert_eq!(
            evaluate_shared_tool(SharedAntigravityPolicy::Yolo { web: false }, ws, &inside),
            HostToolDecision::AutoAllow
        );
        assert_eq!(
            evaluate_shared_tool(SharedAntigravityPolicy::Standard { web: false }, ws, &inside),
            HostToolDecision::AskRequester
        );
        assert_eq!(
            evaluate_shared_tool(SharedAntigravityPolicy::Text, ws, &inside),
            HostToolDecision::Deny
        );
    }

    #[test]
    fn parses_real_agy_1_5_23_initialize_with_dual_camel_and_snake_capabilities() {
        let raw = json!({
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": true,
                "load_session": true,
                "promptCapabilities": { "image": true, "audio": false, "embeddedContext": true },
                "sessionCapabilities": { "resume": {}, "close": {}, "load": {}, "list": {}, "additionalDirectories": {}, "fork": {} },
                "session_capabilities": { "resume": {}, "close": {}, "load": {}, "list": {}, "additionalDirectories": {}, "fork": {} },
                "auth": { "logout": {} },
                "_meta": { "antigravity": { "tier": true, "systemPrompt": { "append": true } } }
            },
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.23" },
            "authMethods": [{ "id": "oauth-personal", "name": "Log in with Google" }]
        });
        let parsed: crate::acp::schema::InitializeResponse =
            serde_json::from_value(raw).expect("dual camelCase+snake_case keys must parse");
        assert_eq!(parsed.protocol_version, 1);
        assert!(parsed.agent_capabilities.supports_load());
        assert!(parsed.agent_capabilities.supports_resume());
        assert!(parsed.agent_capabilities.supports_close());
        assert!(parsed.agent_capabilities.supports_antigravity_system_prompt_append());
        assert_eq!(
            check_version(parsed.agent_info.as_ref().map(|i| i.version.as_str())).unwrap(),
            (1, 5, 23)
        );
    }

    #[tokio::test]
    async fn live_agy_acp_e2e_turn_and_tool_permission() {
        if std::env::var("HAGENCY_LIVE_AGY_TEST").as_deref() != Ok("1") {
            return;
        }
        use crate::acp::{
            schema::{
                ContentBlock, ImplementationInfo, NewSessionRequest, RequestPermissionOutcome,
                SessionUpdate, StopReason,
            },
            session::{ClientHostHandlers, Limits, SessionDriver, SessionEvent},
        };
        let binary = std::env::var_os("HAGENCY_AGY_BINARY")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/bin/agy")
            });
        assert!(binary.is_file(), "agy binary missing at {}", binary.display());
        let workspace = tempfile::tempdir().unwrap();
        let gdir = tempfile::tempdir().unwrap();
        let policy = SharedAntigravityPolicy::Standard { web: false };
        write_isolated_settings(gdir.path(), policy).unwrap();
        let args = SharedAntigravityPolicy::acp_arguments(Some(gdir.path()));
        let mut child = tokio::process::Command::new(&binary)
            .args(&args)
            .current_dir(workspace.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let mut driver = SessionDriver::new(
            stdout,
            stdin,
            stderr,
            Limits::default(),
            ClientHostHandlers::default(),
        )
        .unwrap();

        let init = driver
            .initialize(ImplementationInfo {
                name: "hagency-live-test".into(),
                title: Some("Hagency Live Test".into()),
                version: "0.1.0".into(),
            })
            .await
            .expect("live agy initialize must succeed");
        check_version(init.agent_info.as_ref().map(|i| i.version.as_str())).unwrap();

        let cwd = workspace
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let sess = driver
            .session_new(NewSessionRequest {
                cwd: cwd.clone(),
                additional_directories: Vec::new(),
                mcp_servers: Vec::new(),
                system_prompt: None,
                meta: None,
            })
            .await
            .expect("live agy session/new must succeed");
        let models = discover_models_from_session(&sess);
        assert!(!models.is_empty(), "live agy must advertise models");

        driver
            .session_set_model("gemini-4-carbon-medium")
            .await
            .expect("live agy session/set_model must succeed");

        // Turn 1: pure text reply + normalized token usage
        driver
            .start_prompt(vec![ContentBlock::text(
                "Reply with exactly: RUST_ACP_LIVE_OK",
            )])
            .await
            .unwrap();
        let mut reply = String::new();
        let completed = loop {
            match driver.next_event().await.unwrap() {
                SessionEvent::Update {
                    update: SessionUpdate::AgentMessageChunk { content, .. },
                    ..
                } => {
                    if let Some(chunk) = content.as_text() {
                        reply.push_str(chunk);
                    }
                }
                SessionEvent::PromptCompleted(resp) => break resp,
                _ => {}
            }
        };
        assert_eq!(completed.stop_reason, StopReason::EndTurn);
        assert!(
            reply.contains("RUST_ACP_LIVE_OK"),
            "unexpected reply: {reply:?}"
        );
        let usage = completed
            .usage
            .expect("live agy must return usage")
            .normalize()
            .expect("usage must normalize cleanly");
        assert!(usage.total > 0 && usage.output > 0);

        // Turn 2: workspace file write gated by real session/request_permission
        driver
            .start_prompt(vec![ContentBlock::text(
                "Create a file named live_test.txt in the workspace containing RUST_TOOL_OK, then reply DONE.",
            )])
            .await
            .unwrap();
        let mut saw_permission = false;
        let completed2 = loop {
            match driver.next_event().await.unwrap() {
                SessionEvent::PermissionRequest {
                    request_id,
                    request,
                } => {
                    saw_permission = true;
                    assert_eq!(
                        evaluate_shared_tool(policy, workspace.path(), &request.tool_call),
                        HostToolDecision::AskRequester
                    );
                    let opt = request.pick_allow_option().expect("allow option");
                    driver
                        .respond_permission(
                            &request_id,
                            RequestPermissionOutcome::Selected { option_id: opt },
                        )
                        .await
                        .unwrap();
                }
                SessionEvent::PromptCompleted(resp) => break resp,
                _ => {}
            }
        };
        assert_eq!(completed2.stop_reason, StopReason::EndTurn);
        assert!(saw_permission, "expected live session/request_permission");
        let written = std::fs::read_to_string(workspace.path().join("live_test.txt")).unwrap();
        assert!(written.contains("RUST_TOOL_OK"), "got: {written:?}");

        let _ = child.start_kill();
    }
}
