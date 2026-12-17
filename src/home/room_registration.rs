//! Registers a joined Room under the owner's own Agent space so the owner can
//! add their Agents to it, including a Room hosted on another homeserver
//! (ADR 0001 of hagency-server: any joined member registers a Room under their
//! own Project). The link is an `m.space.child` in the owner's own Space, so it
//! needs no power in the Room itself (an owner who may edit the Room's state
//! also gets an `m.space.parent` backlink there, which its members see); the
//! binding is then created on the owner's own Hagency server.
//!
//! Only adding an Agent registers a Room. The Add agent picker lists read only
//! ([`agents_to_add`]) and registers when the owner confirms the chosen Agent
//! ([`bind_registering`]); a direct chat is never registered.
use std::future::Future;

use serde_json::Value;

use crate::hagency::{backend::Service, model::Command};

/// The lookup error that means "no Project of this owner lists this Room".
pub const REGISTRATION_REQUIRED: &str = "room_project_registration_required";
/// The one error code for "the Room could not be linked under the Space"; the
/// Matrix detail is logged, never shown (the picker translates this code).
pub const SPACE_LINK_FAILED: &str = "room_space_link_failed";

/// A direct chat is not registered under a Space: Agents join group Rooms.
pub const DIRECT_CHAT: &str = "room_direct_chat_not_registrable";

/// The owner's Project to register a Room under: the first active one with a
/// Space, in the server's order. `None` when the owner has none yet.
pub fn project_to_register(projects: &Value) -> Option<(String, String)> {
    projects["projects"].as_array()?.iter().find_map(|row| {
        let id = row["id"].as_str().filter(|id| !id.is_empty())?;
        let space = row["spaceId"].as_str().filter(|id| id.starts_with('!'))?;
        (row["active"] == true).then(|| (id.to_owned(), space.to_owned()))
    })
}

/// Looks up the Room's Agent context; when the Room is not yet registered,
/// links it under the owner's first Project Space, adopts it, and looks again.
/// A failed adoption removes the link again only when this call created it
/// and a second lookup still finds the Room unregistered, so a refused Room
/// does not stay listed, a link the owner made earlier is never deleted, and
/// an adoption whose reply was lost (a timeout after the server committed it)
/// keeps its link: if the Room is listed now it is returned, and if the second
/// lookup fails too the outcome is unknown and the link stays. Every other
/// lookup error is returned unchanged.
/// The closures keep the order testable without a Matrix client or a server;
/// `link(space, add)` adds or removes the child link and returns whether it
/// changed anything (an add of an existing link changes nothing).
pub async fn context_registering<Lk, LkF, Pr, PrF, Ln, LnF, Ad, AdF>(
    room: &str, lookup: Lk, projects: Pr, link: Ln, adopt: Ad,
) -> Result<Value, String>
where
    Lk: Fn() -> LkF, LkF: Future<Output = Result<Value, String>>,
    Pr: FnOnce() -> PrF, PrF: Future<Output = Result<Value, String>>,
    Ln: Fn(String, bool) -> LnF, LnF: Future<Output = Result<bool, String>>,
    Ad: FnOnce(Command) -> AdF, AdF: Future<Output = Result<Value, String>>,
{
    match lookup().await {
        Err(error) if error == REGISTRATION_REQUIRED => {}
        other => return other,
    }
    let (project_id, space) = project_to_register(&projects().await?)
        .ok_or_else(|| REGISTRATION_REQUIRED.to_owned())?;
    let created = link(space.clone(), true).await?;
    if let Err(error) = adopt(Command::AdoptRoom { project_id, room_id: room.to_owned() }).await {
        if !created { return Err(error); }
        match lookup().await {
            Ok(listed) => return Ok(listed),
            Err(again) if again == REGISTRATION_REQUIRED => {}
            Err(_) => return Err(error),
        }
        // Best effort: the adoption error is what the owner must see; a link
        // that cannot be removed is only an extra entry in their own Space.
        if let Err(unlink) = link(space, false).await {
            makepad_widgets::log!("Could not unlink {room} after a failed adoption: {unlink}");
        }
        return Err(error);
    }
    lookup().await
}

/// One registration at a time in this app, so two concurrent ones cannot both
/// see "not linked" and one roll back the link the other is using. (An edit
/// made in another client in between is not covered: Matrix state has no
/// compare-and-set; the window is one state read.)
static REGISTERING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// [`context_registering`] against the signed-in Matrix client and owner.
pub async fn agents_for_room(service: &Service, room: &str) -> Result<Value, String> {
    let _one_at_a_time = REGISTERING.lock().await;
    context_registering(
        room,
        || service.agents_for_registered_room(room),
        || service.execute(Command::Projects),
        |space, add| async move {
            let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
            let parent = matrix_sdk::ruma::OwnedRoomId::try_from(space.as_str()).map_err(|_| "invalid_room_id")?;
            let child = matrix_sdk::ruma::OwnedRoomId::try_from(room).map_err(|_| "invalid_room_id")?;
            let failed = |e: anyhow::Error| {
                makepad_widgets::log!("Linking {child} under {parent} (add: {add}) failed: {e}");
                SPACE_LINK_FAILED.to_owned()
            };
            // An existing link is left as it is: not rewritten, never rolled back.
            if add && crate::home::space_management::has_child(&client, &parent, &child).await.map_err(failed)? {
                return Ok(false);
            }
            // A missing backlink in a Room on another server is only advisory.
            crate::home::space_management::link(&client, &parent, &child, add).await.map(|_| true).map_err(failed)
        },
        |command| service.execute(command),
    ).await
}

/// What the Add agent picker lists, without writing anything: the Room's Agent
/// context when a Project of the owner lists the Room, otherwise the owner's
/// Agents with an empty `projectId`, which means "registered when an Agent is
/// added". A direct chat that no Project lists is refused. The closures keep
/// this testable without a Matrix client or a server.
pub async fn listing<Lk, LkF, Ro, RoF>(room: &str, direct: bool, lookup: Lk, roster: Ro) -> Result<Value, String>
where
    Lk: FnOnce() -> LkF, LkF: Future<Output = Result<Value, String>>,
    Ro: FnOnce() -> RoF, RoF: Future<Output = Result<Value, String>>,
{
    match lookup().await {
        Err(error) if error == REGISTRATION_REQUIRED => {}
        other => return other,
    }
    if direct { return Err(DIRECT_CHAT.to_owned()); }
    let roster = roster().await?;
    Ok(serde_json::json!({"roomId": room, "projectId": "", "agents": roster["agents"]}))
}

/// The Project a just-registered Room is in, provided the chosen Agent is still
/// one this owner may add to it.
pub fn registered_project(context: &Value, room: &str, agent: &str) -> Result<String, String> {
    if context["roomId"] != room { return Err("invalid_server_response".into()); }
    let project = context["projectId"].as_str().filter(|id| !id.is_empty()).ok_or("invalid_server_response")?;
    let rows = context["agents"].as_array().ok_or("invalid_server_response")?;
    if !rows.iter().any(|row| row["id"] == agent && row["state"] == "active") {
        return Err("agent_owner_binding_required".into());
    }
    Ok(project.to_owned())
}

async fn is_direct(room: &str) -> Result<bool, String> {
    let client = crate::sliding_sync::get_client().ok_or("matrix_sign_in_required")?;
    let id = matrix_sdk::ruma::OwnedRoomId::try_from(room).map_err(|_| "invalid_room_id")?;
    let room = client.get_room(&id).ok_or("room_join_required")?;
    // Unknown counts as direct: a Room is registered only when known to be a group.
    Ok(room.is_direct().await.unwrap_or(true))
}

/// [`listing`] for the signed-in owner.
pub async fn agents_to_add(service: &Service, room: &str) -> Result<Value, String> {
    let direct = is_direct(room).await?;
    listing(room, direct, || service.agents_for_registered_room(room), || service.execute(Command::RoomAgents)).await
}

/// Adds `agent` to the Room after the owner confirmed it. `project` is the
/// Project the picker listed; empty when no Project listed the Room, which is
/// then registered first (never a direct chat).
pub async fn bind_registering(service: &Service, room: &str, agent: &str, project: &str, key: &str) -> Result<Value, String> {
    let project = if project.is_empty() {
        if is_direct(room).await? { return Err(DIRECT_CHAT.to_owned()); }
        registered_project(&agents_for_room(service, room).await?, room, agent)?
    } else {
        project.to_owned()
    };
    service.bind_agent_to_room(Command::BindAgent {
        agent_id: agent.to_owned(),
        input: serde_json::json!({"projectId": project, "roomId": room, "idempotencyKey": key}),
    }).await
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;

    const ROOM: &str = "!ctbLMBDnHvJKrhmRRF:localhost:8450";

    fn projects() -> Value {
        json!({"projects":[
            {"id":"prj_off","spaceId":"!off:localhost:8452","active":false},
            {"id":"prj_ben","spaceId":"!ben:localhost:8452","active":true}]})
    }

    #[test]
    fn picks_the_first_active_project_with_a_space() {
        assert_eq!(project_to_register(&projects()), Some(("prj_ben".into(), "!ben:localhost:8452".into())));
        assert_eq!(project_to_register(&json!({"projects":[]})), None);
        assert_eq!(project_to_register(&json!({})), None);
    }

    /// User flow: Ben, on beta, opens Add agent in a Room hosted on alpha that
    /// none of his Projects lists. The Room is linked under his own Space,
    /// adopted on his own server, and the picker gets his Agents.
    #[tokio::test]
    async fn a_remote_room_is_registered_under_the_owners_space_then_listed() {
        let calls = RefCell::new(Vec::new());
        let registered = RefCell::new(false);
        let result = context_registering(ROOM,
            || { let done = *registered.borrow(); async move {
                if done { Ok(json!({"roomId":ROOM,"projectId":"prj_ben","agents":[{"id":"agt_ben"}]})) }
                else { Err(REGISTRATION_REQUIRED.to_owned()) } } },
            || async { Ok(projects()) },
            |space, _| { calls.borrow_mut().push(format!("link {space}")); async { Ok(true) } },
            |command| {
                let Command::AdoptRoom { project_id, room_id } = command else { panic!("only adopt") };
                calls.borrow_mut().push(format!("adopt {project_id} {room_id}"));
                *registered.borrow_mut() = true;
                async { Ok(json!({})) }
            },
        ).await.unwrap();
        assert_eq!(result["projectId"], "prj_ben");
        assert_eq!(result["agents"][0]["id"], "agt_ben");
        assert_eq!(*calls.borrow(), vec![
            "link !ben:localhost:8452".to_owned(), format!("adopt prj_ben {ROOM}")]);
    }

    #[tokio::test]
    async fn no_project_keeps_the_create_an_agent_error_and_touches_nothing() {
        let result = context_registering(ROOM,
            || async { Err(REGISTRATION_REQUIRED.to_owned()) },
            || async { Ok(json!({"projects":[]})) },
            |_, _| async { panic!("no link without a Project") },
            |_| async { panic!("no adopt without a Project") },
        ).await;
        assert_eq!(result.unwrap_err(), REGISTRATION_REQUIRED);
    }

    #[tokio::test]
    async fn other_lookup_errors_and_link_failures_are_not_hidden() {
        let lookup = context_registering(ROOM,
            || async { Err("room_join_required".to_owned()) },
            || async { panic!("no project read") },
            |_, _| async { panic!("no link") }, |_| async { panic!("no adopt") },
        ).await;
        assert_eq!(lookup.unwrap_err(), "room_join_required");
        let link = context_registering(ROOM,
            || async { Err(REGISTRATION_REQUIRED.to_owned()) },
            || async { Ok(projects()) },
            |_, _| async { Err(SPACE_LINK_FAILED.to_owned()) },
            |_| async { panic!("no adopt after a failed link") },
        ).await;
        assert_eq!(link.unwrap_err(), SPACE_LINK_FAILED);
        assert_ne!(crate::home::mobile_chat_info::agent_binding_error(SPACE_LINK_FAILED),
            crate::home::mobile_chat_info::agent_binding_error("some_other_code"), "the picker names the link failure");
    }

    /// Regression: a refused adoption left the Room listed in the owner's Space.
    #[tokio::test]
    async fn a_refused_adoption_removes_the_link_again() {
        let calls = RefCell::new(Vec::new());
        let result = context_registering(ROOM,
            || async { Err(REGISTRATION_REQUIRED.to_owned()) },
            || async { Ok(projects()) },
            |space, add| { calls.borrow_mut().push(format!("{} {space}", if add { "link" } else { "unlink" })); async { Ok(true) } },
            |_| async { Err("agent_creation_denied".to_owned()) },
        ).await;
        assert_eq!(result.unwrap_err(), "agent_creation_denied");
        assert_eq!(*calls.borrow(), vec!["link !ben:localhost:8452".to_owned(), "unlink !ben:localhost:8452".to_owned()]);
    }

    /// Review fix: a Room the owner had already linked under the Space keeps
    /// that link when adoption is refused; only a link this call made is removed.
    #[tokio::test]
    async fn a_refused_adoption_keeps_a_link_that_existed_before() {
        let calls = RefCell::new(Vec::new());
        let result = context_registering(ROOM,
            || async { Err(REGISTRATION_REQUIRED.to_owned()) },
            || async { Ok(projects()) },
            |space, add| { calls.borrow_mut().push(format!("{} {space}", if add { "link" } else { "unlink" })); async { Ok(false) } },
            |_| async { Err("agent_creation_denied".to_owned()) },
        ).await;
        assert_eq!(result.unwrap_err(), "agent_creation_denied");
        assert_eq!(*calls.borrow(), vec!["link !ben:localhost:8452".to_owned()], "no unlink of a pre-existing link");
    }

    /// Review fix: an adoption the server committed whose reply was lost (a
    /// timeout) keeps the new link and lists the Room; one whose outcome stays
    /// unknown keeps the link and reports the adoption error.
    #[tokio::test]
    async fn an_adoption_with_an_unknown_outcome_keeps_the_link() {
        for (after, listed) in [(Ok(json!({"roomId":ROOM,"agents":[]})), true), (Err("owner_daemon_unavailable".to_owned()), false)] {
            let calls = RefCell::new(Vec::new());
            let adopted = RefCell::new(false);
            let result = context_registering(ROOM,
                || { let after = if *adopted.borrow() { after.clone() } else { Err(REGISTRATION_REQUIRED.to_owned()) }; async move { after } },
                || async { Ok(projects()) },
                |space, add| { calls.borrow_mut().push(format!("{} {space}", if add { "link" } else { "unlink" })); async { Ok(true) } },
                |_| { *adopted.borrow_mut() = true; async { Err("native_request_timeout".to_owned()) } },
            ).await;
            if listed { assert_eq!(result.unwrap()["roomId"], ROOM); } else { assert_eq!(result.unwrap_err(), "native_request_timeout"); }
            assert_eq!(*calls.borrow(), vec!["link !ben:localhost:8452".to_owned()], "no unlink when the adoption may have landed");
        }
    }

    /// Regression (#121 S1): opening Add agent in a Room no Project lists
    /// linked it under the owner's Space and adopted it, even when the owner
    /// only looked. Listing now reads only; registration waits for Add.
    #[tokio::test]
    async fn listing_reads_only_and_never_registers_a_direct_chat() {
        let unlisted = || async { Err(REGISTRATION_REQUIRED.to_owned()) };
        let roster = || async { Ok(json!({"agents":[{"id":"a1","state":"active"}]})) };
        let listed = listing(ROOM, false, unlisted, roster).await.unwrap();
        assert_eq!(listed, json!({"roomId":ROOM,"projectId":"","agents":[{"id":"a1","state":"active"}]}));
        assert_eq!(listing(ROOM, true, unlisted, roster).await.unwrap_err(), DIRECT_CHAT);

        let context = json!({"roomId":ROOM,"projectId":"prj_ben","agents":[]});
        let registered = || async { Ok(json!({"roomId":ROOM,"projectId":"prj_ben","agents":[]})) };
        let unread = || async { Err::<Value, String>("roster read".into()) };
        assert_eq!(listing(ROOM, true, registered, unread).await.unwrap(), context, "a listed Room needs no roster");
        let down = || async { Err("room_discovery_unavailable".to_owned()) };
        assert_eq!(listing(ROOM, false, down, roster).await.unwrap_err(), "room_discovery_unavailable");
    }

    #[test]
    fn a_registered_room_binds_only_an_active_agent_of_the_owner() {
        let context = json!({"roomId":ROOM,"projectId":"prj_ben","agents":[
            {"id":"a1","state":"active"},{"id":"a2","state":"retired"}]});
        assert_eq!(registered_project(&context, ROOM, "a1").unwrap(), "prj_ben");
        assert_eq!(registered_project(&context, ROOM, "a2").unwrap_err(), "agent_owner_binding_required");
        assert_eq!(registered_project(&context, ROOM, "zz").unwrap_err(), "agent_owner_binding_required");
        assert_eq!(registered_project(&context, "!other:x", "a1").unwrap_err(), "invalid_server_response");
        assert_eq!(registered_project(&json!({"roomId":ROOM,"agents":[]}), ROOM, "a1").unwrap_err(), "invalid_server_response");
    }
}
