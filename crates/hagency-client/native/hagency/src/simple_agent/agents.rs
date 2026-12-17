//! Agent lookup and creation.
use super::{CommandExecutor, failure, step, text};
use crate::native_owner::{Command, NativeError};
use serde_json::json;

/// How setup picks an existing Agent to reuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentIdentity<'a> {
    /// The owner's own Agent with this display name (Desktop, `agent up`):
    /// one owner, so the name is theirs alone. Only an Agent no device runs
    /// yet, or one this device was still creating, is finished; any other
    /// Agent of that name fails setup with [`NAME_TAKEN`].
    ByName,
    /// A host serving many people keeps Agent ids itself (the concierge):
    /// reuse exactly this id while it is active, otherwise create one.
    /// A display name never selects an Agent here.
    Known(Option<&'a str>),
}

pub(super) fn is_reusable(agent: &serde_json::Value) -> bool {
    // Reuse by name unless the Agent is clearly gone: a second Create must not duplicate it.
    !matches!(agent["state"].as_str(), Some("retired" | "removed" | "deleted" | "failed" | "cancelled"))
}

/// Create was asked for a name one of the owner's working Agents has.
pub const NAME_TAKEN: &str = "agent_name_taken";
/// The Agent setup made is assigned to another device of the owner.
pub const ON_ANOTHER_DEVICE: &str = "agent_on_another_device";

async fn find_record(
    exec: &dyn CommandExecutor,
    wanted: impl Fn(&serde_json::Value) -> bool,
) -> Result<Option<serde_json::Value>, NativeError> {
    let listed = step(exec, "agents", Command::Agents).await?;
    Ok(listed["agents"].as_array().and_then(|agents| agents.iter().find(|a| wanted(a) && is_reusable(a)).cloned()))
}

async fn find_where(
    exec: &dyn CommandExecutor,
    wanted: impl Fn(&serde_json::Value) -> bool,
) -> Result<Option<(String, String)>, NativeError> {
    Ok(find_record(exec, wanted).await?.map(|a| (text(&a, "id"), text(&a, "puppetMxid"))))
}

/// An existing Agent with this display name, so reruns are idempotent.
pub async fn find_agent(exec: &dyn CommandExecutor, name: &str) -> Result<Option<(String, String)>, NativeError> {
    find_where(exec, |a| a["displayName"] == name).await
}

/// The device an Agent runs on, if any.
pub(super) fn execution_device(agent: &serde_json::Value) -> Option<&str> {
    agent["executionDeviceId"].as_str().filter(|id| !id.is_empty())
}

/// Whether Create may finish setting up `agent`, the owner's Agent with the
/// name asked for: only one no device runs yet (a shell an earlier Create left),
/// or one this device (`current_device`) was still setting up (`creating`).
/// Setup rewrites the model, the policy and the device, so an Agent that runs
/// (here or on another device), is paused or is leaving is the owner's
/// working Agent: the name is taken, and nothing of it is changed.
pub(super) fn may_finish_by_name(agent: &serde_json::Value, current_device: Option<&str>) -> bool {
    match execution_device(agent) {
        None => !matches!(agent["state"].as_str(), Some("suspended" | "retiring")),
        Some(device) => current_device == Some(device) && agent["state"] == "creating",
    }
}

/// The owner's Agent with display name `name` that Create may finish, or
/// none; an Agent setup must not touch fails with [`NAME_TAKEN`].
async fn finishable_by_name(exec: &dyn CommandExecutor, name: &str) -> Result<Option<(String, String)>, NativeError> {
    let Some(agent) = find_record(exec, |a| a["displayName"] == name).await? else { return Ok(None) };
    let current = match execution_device(&agent) {
        Some(_) => step(exec, "devices", Command::Devices).await?["currentDeviceId"].as_str().map(str::to_owned),
        None => None,
    };
    if !may_finish_by_name(&agent, current.as_deref()) {
        return Err(failure(NAME_TAKEN));
    }
    Ok(Some((text(&agent, "id"), text(&agent, "puppetMxid"))))
}

/// `(id, puppet, reused)`: the Agent `identity` selects, or a new one.
pub(super) async fn resolve_agent(
    exec: &dyn CommandExecutor,
    name: &str,
    identity: AgentIdentity<'_>,
) -> Result<(String, String, bool), NativeError> {
    let existing = match identity {
        AgentIdentity::ByName => finishable_by_name(exec, name).await?,
        AgentIdentity::Known(Some(id)) => find_where(exec, |a| a["id"] == id).await?,
        AgentIdentity::Known(None) => None,
    };
    match existing {
        Some((id, puppet)) => Ok((id, puppet, true)),
        None => create_agent(exec, name).await.map(|(id, puppet)| (id, puppet, false)),
    }
}

pub async fn create_agent(exec: &dyn CommandExecutor, name: &str) -> Result<(String, String), NativeError> {
    let input = json!({"displayName":name,"idempotencyKey":crate::daemon::new_request_id()});
    let reply = step(exec, "create-agent", Command::CreateAgent { input }).await?;
    let agent = &reply["creation"]["agent"];
    let id = text(agent, "id");
    if id.is_empty() {
        return Err(failure("invalid_server_response"));
    }
    Ok((id, text(agent, "puppetMxid")))
}
