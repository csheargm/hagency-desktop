//! Built-in read-only Hagency telemetry collector for the shipped Space Pulse
//! mini-app (`space-pulse-dashboard`).
//!
//! Security boundary:
//! - Only callable when the running package is the compiled built-in
//!   `crate::system_apps::SPACE_PULSE_ID` and its [`Lease`] is valid for the
//!   current Matrix account.
//! - Requests strictly read-only [`ManagementPermission`]s and retires its
//!   temporary [`ManagementClient`] on drop.
//! - Never grants any `octosense_app_contract::hagency::SERVICES` capability or
//!   any mutation permission.
use crate::hagency::backend::{LocalAgentHost, Service};
use ::hagency::daemon::bridge::ManagementClient;
use ::hagency::native_owner::{ManagementCommand, ManagementPackage, ManagementPermission};
use hagency_store::management::{
    ResourceAlertQuery, ResourceQuery, ResourceSummary, StoppedListQuery, ToolApprovalQuery,
};
use rinx_miniapp_core::Lease;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(super) const HAGENCY_SERVICE: &str = "rinx.space_pulse.hagency";
pub(super) const REFRESH_ROOMS_SERVICE: &str = "rinx.space_pulse.refresh_rooms";
pub(super) const CLIPBOARD_COPY_SERVICE: &str = "rinx.clipboard.copy";
pub(super) const MAX_CLIPBOARD_BYTES: usize = 64 * 1024;
const MANAGEMENT_DEADLINE: Duration = Duration::from_secs(12);
const MAX_PAGES: usize = 4;
const MAX_ITEMS: usize = 128;
const MAX_OWNED_RESOURCES: usize = 16;

/// Strictly read-only permissions requested by the Space Pulse telemetry snapshot.
pub(super) fn readonly_permissions() -> Vec<ManagementPermission> {
    vec![
        ManagementPermission::ReadConnections,
        ManagementPermission::ReadCatalog,
        ManagementPermission::ReadAgentRequests,
        ManagementPermission::ReadResources,
        ManagementPermission::ReadAlerts,
        ManagementPermission::ReadStoppedTasks,
        ManagementPermission::ReadToolApprovals,
        ManagementPermission::ReadInbox,
        ManagementPermission::ReadAgentWork,
    ]
}

struct RetireGuard(Arc<ManagementClient>);
impl Drop for RetireGuard {
    fn drop(&mut self) {
        self.0.retire();
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn hosting_label(host: Result<LocalAgentHost, String>) -> &'static str {
    match host {
        Ok(LocalAgentHost::Here) => "here",
        Ok(LocalAgentHost::HostingNotSetUp) => "hosting_setup",
        Ok(LocalAgentHost::OtherAccount) => "other_account",
        Err(_) => "unknown",
    }
}

/// Floating-point millions representation (exact `tokens / 1e6`) so small test
/// pools (e.g. 1,000 or 30,000 tokens) never collapse to 0M.
pub(super) fn tokens_to_m(tokens: u64) -> f64 {
    (tokens as f64) / 1_000_000.0
}

fn unavailable_snapshot(
    account: &str,
    origin: &str,
    local_hosting: &str,
    reason: &str,
) -> Value {
    json!({
        "available": false,
        "reason": reason,
        "observedAtMs": now_ms(),
        "account": account,
        "origin": origin,
        "localHosting": local_hosting,
        "canAdmitResources": false,
        "summary": {
            "poolCount": 0,
            "ownedResourceCount": 0,
            "activeAgentCount": 0,
            "pendingRequestCount": 0,
            "pendingApprovalCount": 0,
            "pendingAdmissionCount": 0,
            "openAlertCount": 0,
            "stoppedTaskCount": 0,
            "totalDrawnTokens": 0,
            "totalCommittedTokens": 0,
            "totalCeilingTokens": 0,
        },
        "pools": [],
        "agents": [],
        "alerts": [],
    })
}

fn verify_lease_current(lease: &Lease) -> Result<String, String> {
    let account = crate::sliding_sync::current_user_id()
        .ok_or_else(|| "Not logged in".to_string())?
        .to_string();
    lease.check(&account)?;
    Ok(account)
}

fn array_items<'a>(value: &'a Value, keys: &[&str]) -> Vec<&'a Value> {
    for key in keys {
        if let Some(arr) = value.get(*key).and_then(Value::as_array) {
            return arr.iter().collect();
        }
    }
    if let Some(arr) = value.as_array() {
        return arr.iter().collect();
    }
    Vec::new()
}

fn u64_field(value: &Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(v) = value.get(*key) {
            if let Some(n) = v.as_u64() {
                return Some(n);
            }
            if let Some(f) = v.as_f64()
                && f >= 0.0
            {
                return Some(f.round() as u64);
            }
        }
    }
    None
}

fn str_field<'a>(value: &'a Value, keys: &[&str]) -> &'a str {
    for key in keys {
        if let Some(s) = value.get(*key).and_then(Value::as_str)
            && !s.is_empty()
        {
            return s;
        }
    }
    ""
}

async fn collect_central_pages(
    manager: &ManagementClient,
    mut build_cmd: impl FnMut(Option<String>) -> ManagementCommand,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let page = manager
            .central(build_cmd(after.clone()))
            .await
            .map_err(|e| e.code)?;
        for item in array_items(&page, &["items", "pools", "connections", "requests"]) {
            if out.len() >= MAX_ITEMS {
                return Ok(out);
            }
            out.push(item.clone());
        }
        let next = page
            .get("nextAfter")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if next.is_none() || next == after {
            break;
        }
        after = next;
    }
    Ok(out)
}

fn pool_status(drawn: u64, committed: u64, ceiling: u64, open_alerts: usize, state: &str) -> &'static str {
    if open_alerts > 0 || matches!(state, "revoked" | "rejected" | "error" | "degraded") {
        return "danger";
    }
    if ceiling > 0 {
        let peak = drawn.max(committed);
        if peak >= ceiling {
            return "danger";
        }
        if peak.saturating_mul(100) >= ceiling.saturating_mul(80) {
            return "warn";
        }
    }
    if matches!(state, "pending_admission" | "pending" | "paused") {
        return "warn";
    }
    "ok"
}

fn agent_stage_and_risk(state: &str, period_state: &str, needs_action: bool) -> (&'static str, &'static str) {
    if needs_action || state == "pending_approval" {
        return ("Pending approval", "warn");
    }
    if matches!(state, "cancelled" | "revoked" | "rejected") || period_state == "revoked" {
        return ("Stopped", "done");
    }
    if state == "expired" || period_state == "expired" {
        return ("Expired", "done");
    }
    if matches!(state, "error" | "blocked" | "suspended") {
        return ("Blocked", "danger");
    }
    ("Active", "ok")
}

/// Collect a read-only Hagency snapshot for the currently signed-in account.
/// Returns structured `available: false` rather than a hard error when the
/// local hosting daemon is stopped or Hagency management is not configured on
/// this server.
pub(super) async fn fetch_hagency_snapshot(lease: Lease) -> Result<Value, String> {
    let account_from_lease = verify_lease_current(&lease)?;
    let service = match Service::for_current() {
        Ok(service) => service,
        Err(reason) => {
            return Ok(unavailable_snapshot(&account_from_lease, "", "unknown", &reason));
        }
    };
    let (account, origin) = match service.account() {
        Ok(info) => (info.owner, info.origin),
        Err(reason) => {
            return Ok(unavailable_snapshot(&account_from_lease, "", "unknown", &reason));
        }
    };
    let local_hosting = hosting_label(service.local_agent_host());
    verify_lease_current(&lease)?;

    let package = ManagementPackage {
        digest: blake3::hash(b"rinx-space-pulse-readonly-v2")
            .to_hex()
            .to_string(),
        instance: lease.identity().generation,
        account_epoch: 1,
        permissions: readonly_permissions(),
    };
    let manager = match service
        .management_until(package, Instant::now() + MANAGEMENT_DEADLINE)
        .await
    {
        Ok(client) => RetireGuard(client),
        Err(reason) => {
            return Ok(unavailable_snapshot(&account, &origin, local_hosting, &reason));
        }
    };
    verify_lease_current(&lease)?;

    let session = match manager.0.central(ManagementCommand::Session {}).await {
        Ok(value) => value,
        Err(err) => {
            return Ok(unavailable_snapshot(&account, &origin, local_hosting, &err.code));
        }
    };
    verify_lease_current(&lease)?;

    let can_admit = session["canAdmitResources"] == true;
    let pools_raw = collect_central_pages(&manager.0, |after| ManagementCommand::Pools {
        after,
        capability: None,
    })
    .await
    .unwrap_or_default();
    let connections_raw =
        collect_central_pages(&manager.0, |after| ManagementCommand::Connections { after })
            .await
            .unwrap_or_default();
    let owned_resources: Vec<ResourceSummary> = manager
        .0
        .resources(ResourceQuery {
            after: String::new(),
            limit: MAX_OWNED_RESOURCES,
            framework: None,
            capability: None,
            published: None,
        })
        .await
        .map(|page| page.resources)
        .unwrap_or_default();

    let agents_all_raw =
        collect_central_pages(&manager.0, |after| ManagementCommand::PoolAgents {
            after,
            pool_id: None,
            needs_my_action: false,
        })
        .await
        .unwrap_or_default();
    let agents_pending_raw = manager
        .0
        .central(ManagementCommand::PoolAgents {
            after: None,
            pool_id: None,
            needs_my_action: true,
        })
        .await
        .map(|v| {
            array_items(&v, &["items"])
                .into_iter()
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let shared_approvals_raw = manager
        .0
        .central(ManagementCommand::SharedApprovals {
            room_id: None,
            execution_thread: None,
            room_allowance_after: None,
        })
        .await
        .ok();
    let inbox_raw = if can_admit {
        manager
            .0
            .central(ManagementCommand::Inbox {
                after: None,
                needs_my_action: true,
                include_projects: false,
                include_allocations: false,
            })
            .await
            .ok()
    } else {
        None
    };

    // Per-owned-resource alerts, stopped tasks, and local tool approvals.
    let mut resource_open_alerts: BTreeMap<String, usize> = BTreeMap::new();
    let mut resource_stopped: BTreeMap<String, usize> = BTreeMap::new();
    let mut resource_pending_tools: BTreeMap<String, usize> = BTreeMap::new();
    let mut alerts_out: Vec<Value> = Vec::new();
    let mut total_open_alerts: usize = 0;
    let mut total_stopped_tasks: usize = 0;
    let mut total_local_tool_approvals: usize = 0;

    for res in owned_resources.iter().take(MAX_OWNED_RESOURCES) {
        if let Ok(page) = manager
            .0
            .resource_alerts(ResourceAlertQuery {
                resource_id: res.id.clone(),
                after: String::new(),
                status: Some("open".into()),
            })
            .await
        {
            let mut open_count = 0usize;
            for alert in &page.alerts {
                if !alert.resolved && alert.status == "open" {
                    open_count += 1;
                    let level = match alert.severity.as_str() {
                        "critical" | "error" => "danger",
                        "warning" | "warn" => "warn",
                        _ => "info",
                    };
                    alerts_out.push(json!({
                        "level": level,
                        "text": if alert.summary.is_empty() { alert.kind.clone() } else { alert.summary.clone() },
                        "resourceId": res.id,
                        "kind": alert.kind,
                    }));
                }
            }
            total_open_alerts += open_count;
            resource_open_alerts.insert(res.id.clone(), open_count);
        }
        if let Ok(page) = manager
            .0
            .stopped_tasks(StoppedListQuery {
                resource_id: res.id.clone(),
                workspace_id: String::new(),
                after: String::new(),
            })
            .await
        {
            let count = page.dispatches.len();
            total_stopped_tasks += count;
            resource_stopped.insert(res.id.clone(), count);
        }
        if let Ok(page) = manager
            .0
            .tool_approvals(ToolApprovalQuery {
                resource_id: res.id.clone(),
                engagement_id: String::new(),
                after: String::new(),
            })
            .await
        {
            let pending = page
                .approvals
                .iter()
                .filter(|row| row.state == "pending" && row.expires_at > page.observed_at_ms)
                .count();
            total_local_tool_approvals += pending;
            resource_pending_tools.insert(res.id.clone(), pending);
        }
    }

    verify_lease_current(&lease)?;

    // Index owned connections by resourceId and connection id.
    let mut conn_by_resource: BTreeMap<String, &Value> = BTreeMap::new();
    let mut conn_by_id: BTreeMap<String, &Value> = BTreeMap::new();
    for conn in &connections_raw {
        let rid = str_field(conn, &["resourceId"]);
        if !rid.is_empty() {
            conn_by_resource.insert(rid.to_owned(), conn);
        }
        let cid = str_field(conn, &["id"]);
        if !cid.is_empty() {
            conn_by_id.insert(cid.to_owned(), conn);
        }
    }

    // Build unified pools list (owned resources first with exact ledger telemetry, then remaining visible shared pools).
    let mut pools_out: Vec<Value> = Vec::new();
    let mut seen_pool_ids: BTreeSet<String> = BTreeSet::new();
    let mut total_drawn: u64 = 0;
    let mut total_committed: u64 = 0;
    let mut total_ceiling: u64 = 0;

    let mut shared_by_id: BTreeMap<String, &Value> = BTreeMap::new();
    for p in &pools_raw {
        let pid = str_field(p, &["id"]);
        if !pid.is_empty() {
            shared_by_id.insert(pid.to_owned(), p);
        }
    }

    for res in &owned_resources {
        let conn = conn_by_resource.get(&res.id).copied();
        let conn_id = conn.map(|c| str_field(c, &["id"])).unwrap_or("");
        let shared = if !conn_id.is_empty() {
            shared_by_id.get(conn_id).copied()
        } else {
            None
        };
        if !conn_id.is_empty() {
            seen_pool_ids.insert(conn_id.to_owned());
        }
        seen_pool_ids.insert(res.id.clone());

        let name = res
            .local_name
            .as_ref()
            .map(|n| n.name.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| conn.map(|c| str_field(c, &["label"])).filter(|s| !s.is_empty()))
            .or_else(|| shared.map(|p| str_field(p, &["label", "name"])).filter(|s| !s.is_empty()))
            .unwrap_or(res.id.as_str());
        let drawn = res.usage.spent.unwrap_or(res.usage.drawn);
        let committed = res.usage.reserved;
        let ceiling = res
            .usage
            .ceiling_tokens
            .or_else(|| shared.and_then(|p| u64_field(p, &["publishedTokens", "ceilingTokens"])))
            .unwrap_or(0);
        let state = conn
            .map(|c| str_field(c, &["state"]))
            .filter(|s| !s.is_empty())
            .unwrap_or(if res.published { "published" } else { "local" });
        let open_alerts = *resource_open_alerts.get(&res.id).unwrap_or(&0);
        let stopped = *resource_stopped.get(&res.id).unwrap_or(&0);
        let pending_tools = *resource_pending_tools.get(&res.id).unwrap_or(&0);
        let status = pool_status(drawn, committed, ceiling, open_alerts, state);

        total_drawn = total_drawn.saturating_add(drawn);
        total_committed = total_committed.saturating_add(committed);
        total_ceiling = total_ceiling.saturating_add(ceiling);

        let mut notes = Vec::new();
        if !res.framework.is_empty() || !res.model.is_empty() {
            notes.push(format!("{} / {}", res.framework, res.model));
        }
        if open_alerts > 0 {
            notes.push(format!("{open_alerts} open alert(s)"));
        }
        if stopped > 0 {
            notes.push(format!("{stopped} stopped task(s)"));
        }
        if pending_tools > 0 {
            notes.push(format!("{pending_tools} pending tool approval(s)"));
        }

        pools_out.push(json!({
            "id": if !conn_id.is_empty() { conn_id } else { res.id.as_str() },
            "resourceId": res.id,
            "name": name,
            "owner": account,
            "owned": true,
            "framework": res.framework,
            "model": res.model,
            "state": state,
            "status": status,
            "drawnTokens": drawn,
            "committedTokens": committed,
            "ceilingTokens": ceiling,
            "drawn_m": tokens_to_m(drawn),
            "committed_m": tokens_to_m(committed),
            "ceiling_m": tokens_to_m(ceiling),
            "openAlerts": open_alerts,
            "stoppedTasks": stopped,
            "pendingApprovals": pending_tools,
            "note": notes.join(" · "),
        }));
    }

    for p in &pools_raw {
        let pid = str_field(p, &["id"]);
        if pid.is_empty() || seen_pool_ids.contains(pid) {
            continue;
        }
        seen_pool_ids.insert(pid.to_owned());
        let name = str_field(p, &["label", "name", "id"]);
        let owner = str_field(p, &["ownerMxid", "owner"]);
        let framework = str_field(p, &["framework"]);
        let model = str_field(p, &["model"]);
        let ceiling = u64_field(p, &["publishedTokens", "ceilingTokens", "allocatedTokens"]).unwrap_or(0);
        let drawn = u64_field(p, &["drawnTokens", "usedTokens", "consumedTokens"]).unwrap_or(0);
        let committed = u64_field(p, &["committedTokens", "reservedTokens"]).unwrap_or(drawn);
        let state = str_field(p, &["state"]);
        let status = pool_status(drawn, committed, ceiling, 0, state);

        total_drawn = total_drawn.saturating_add(drawn);
        total_committed = total_committed.saturating_add(committed);
        total_ceiling = total_ceiling.saturating_add(ceiling);

        let per_req = u64_field(p, &["perRequestTokens"]);
        let mut notes = Vec::new();
        if !framework.is_empty() || !model.is_empty() {
            notes.push(format!("{framework} / {model}"));
        }
        if !owner.is_empty() {
            notes.push(owner.to_owned());
        }
        if let Some(cap) = per_req {
            notes.push(format!("cap {cap} tok/req"));
        }

        pools_out.push(json!({
            "id": pid,
            "resourceId": "",
            "name": name,
            "owner": owner,
            "owned": owner == account,
            "framework": framework,
            "model": model,
            "state": if state.is_empty() { "shared" } else { state },
            "status": status,
            "drawnTokens": drawn,
            "committedTokens": committed,
            "ceilingTokens": ceiling,
            "drawn_m": tokens_to_m(drawn),
            "committed_m": tokens_to_m(committed),
            "ceiling_m": tokens_to_m(ceiling),
            "openAlerts": 0,
            "stoppedTasks": 0,
            "pendingApprovals": 0,
            "note": notes.join(" · "),
        }));
    }

    // Build Pool Agents list.
    let pending_agent_ids: BTreeSet<String> = agents_pending_raw
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(ToOwned::to_owned))
        .collect();

    let mut agents_out: Vec<Value> = Vec::new();
    let mut active_agent_count: usize = 0;
    let mut pending_request_count: usize = 0;

    for row in &agents_all_raw {
        let id = str_field(row, &["id"]);
        let name = row
            .get("definition")
            .and_then(|d| d.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let s = str_field(row, &["displayName", "name", "id"]);
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or("Agent");
        let pool_id = str_field(row, &["poolId"]);
        let pool_name = {
            let direct = str_field(row, &["poolLabel"]);
            if !direct.is_empty() {
                direct
            } else if let Some(c) = conn_by_id.get(pool_id) {
                str_field(c, &["label"])
            } else {
                pool_id
            }
        };
        let state = str_field(row, &["state"]);
        let period = row.get("period");
        let period_state = period
            .and_then(|p| p.get("state").and_then(Value::as_str))
            .unwrap_or("");
        let needs_action =
            pending_agent_ids.contains(id) || row.get("canDecide") == Some(&Value::Bool(true)) && state == "pending_approval";
        let (stage, risk) = agent_stage_and_risk(state, period_state, needs_action);
        if risk == "ok" {
            active_agent_count += 1;
        }
        if needs_action || state == "pending_approval" {
            pending_request_count += 1;
        }
        let quota = period
            .and_then(|p| u64_field(p, &["allocatedTokens", "quotaTokens", "limitTokens"]))
            .or_else(|| u64_field(row, &["allocatedTokens", "requestedTokens", "quotaTokens"]))
            .unwrap_or(0);
        let used = period
            .and_then(|p| u64_field(p, &["usedTokens", "consumedTokens", "drawnTokens"]))
            .or_else(|| u64_field(row, &["usedTokens", "consumedTokens", "drawnTokens"]))
            .unwrap_or(0);
        let owner = str_field(row, &["resourceOwnerMxid"]);
        let manager_mxid = str_field(row, &["managerMxid"]);
        let room = str_field(row, &["roomId"]);
        let summary = if !pool_name.is_empty() {
            format!("Pool: {pool_name} · {state}")
        } else {
            state.to_owned()
        };
        let next_action = if needs_action {
            "Review and approve/decline in Hagency"
        } else if risk == "danger" {
            "Inspect pool alerts and agent status in Hagency"
        } else {
            ""
        };
        agents_out.push(json!({
            "id": id,
            "name": name,
            "poolId": pool_id,
            "poolName": pool_name,
            "state": state,
            "stage": stage,
            "risk": risk,
            "owner": if !manager_mxid.is_empty() { manager_mxid } else { owner },
            "manager": manager_mxid,
            "resourceOwner": owner,
            "room": room,
            "usedTokens": used,
            "quotaTokens": quota,
            "used_m": tokens_to_m(used),
            "quota_m": tokens_to_m(quota),
            "needsMyAction": needs_action,
            "summary": summary,
            "nextAction": next_action,
        }));
    }

    let pending_shared_approvals = shared_approvals_raw
        .as_ref()
        .map(|v| {
            array_items(v, &["approvals"])
                .into_iter()
                .filter(|row| row.get("canDecide") == Some(&Value::Bool(true)))
                .count()
        })
        .unwrap_or(0);
    let pending_approval_count = pending_shared_approvals + total_local_tool_approvals;
    let pending_admission_count = inbox_raw
        .as_ref()
        .map(|v| array_items(v, &["items", "requests"]).len())
        .unwrap_or(0);

    if pending_request_count > 0 {
        alerts_out.push(json!({
            "level": "warn",
            "text": format!("{pending_request_count} Pool Agent request(s) awaiting review"),
            "resourceId": "",
            "kind": "pending_agent_requests",
        }));
    }
    if pending_approval_count > 0 {
        alerts_out.push(json!({
            "level": "warn",
            "text": format!("{pending_approval_count} tool permission approval(s) awaiting decision"),
            "resourceId": "",
            "kind": "pending_tool_approvals",
        }));
    }
    if pending_admission_count > 0 {
        alerts_out.push(json!({
            "level": "info",
            "text": format!("{pending_admission_count} resource pool admission(s) in admin inbox"),
            "resourceId": "",
            "kind": "pending_admissions",
        }));
    }
    if total_stopped_tasks > 0 {
        alerts_out.push(json!({
            "level": "warn",
            "text": format!("{total_stopped_tasks} interrupted task(s) need attention"),
            "resourceId": "",
            "kind": "stopped_tasks",
        }));
    }

    rinx_miniapp_core::bounded_reply(json!({
        "available": true,
        "reason": "",
        "observedAtMs": now_ms(),
        "account": account,
        "origin": origin,
        "localHosting": local_hosting,
        "canAdmitResources": can_admit,
        "summary": {
            "poolCount": pools_out.len(),
            "ownedResourceCount": owned_resources.len(),
            "activeAgentCount": active_agent_count,
            "pendingRequestCount": pending_request_count,
            "pendingApprovalCount": pending_approval_count,
            "pendingAdmissionCount": pending_admission_count,
            "openAlertCount": total_open_alerts,
            "stoppedTaskCount": total_stopped_tasks,
            "totalDrawnTokens": total_drawn,
            "totalCommittedTokens": total_committed,
            "totalCeilingTokens": total_ceiling,
        },
        "pools": pools_out,
        "agents": agents_out,
        "alerts": alerts_out,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readonly_permissions_contain_no_write_or_decision_rights() {
        let perms = readonly_permissions();
        assert!(perms.contains(&ManagementPermission::ReadConnections));
        assert!(perms.contains(&ManagementPermission::ReadCatalog));
        assert!(perms.contains(&ManagementPermission::ReadAgentRequests));
        assert!(perms.contains(&ManagementPermission::ReadResources));
        assert!(perms.contains(&ManagementPermission::ReadAlerts));
        assert!(perms.contains(&ManagementPermission::ReadStoppedTasks));
        assert!(perms.contains(&ManagementPermission::ReadToolApprovals));
        assert!(perms.contains(&ManagementPermission::ReadInbox));
        assert!(perms.contains(&ManagementPermission::ReadAgentWork));
        for perm in &perms {
            let debug = format!("{perm:?}");
            assert!(
                debug.starts_with("Read"),
                "Space Pulse must only request read-only permissions, found {debug}"
            );
        }
    }

    #[test]
    fn tokens_to_m_preserves_small_test_pool_precision() {
        assert!((tokens_to_m(1_000) - 0.001).abs() < 1e-9);
        assert!((tokens_to_m(30_000) - 0.03).abs() < 1e-9);
        assert!((tokens_to_m(1_500_000) - 1.5).abs() < 1e-9);
        assert_eq!(tokens_to_m(0), 0.0);
    }

    #[test]
    fn unavailable_snapshot_is_structured_and_graceful() {
        let value = unavailable_snapshot(
            "@alice:example.org",
            "https://example.org",
            "hosting_setup",
            "owner_daemon_unavailable",
        );
        assert_eq!(value["available"], false);
        assert_eq!(value["reason"], "owner_daemon_unavailable");
        assert_eq!(value["localHosting"], "hosting_setup");
        assert_eq!(value["account"], "@alice:example.org");
        assert_eq!(value["pools"].as_array().unwrap().len(), 0);
        assert_eq!(value["agents"].as_array().unwrap().len(), 0);
    }
}
