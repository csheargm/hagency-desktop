//! Read-only review of unknown work. No command here can send, start or release usage.
use ::hagency::native_owner::{ManagementCommand, ManagementPackage, ManagementPermission};
use makepad_widgets::*;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use serde_json::Value;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OriginalWork {
    pub session: crate::matrix_context::SessionPin,
    pub room: OwnedRoomId,
    pub event: OwnedEventId,
    pub agent: String,
}
#[derive(Clone, Debug)]
pub(crate) enum WorkReviewAction {
    Open(OriginalWork),
    Close,
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Query {
    Groups(Option<String>),
    Records { id: String, after: Option<String> },
}
impl Query {
    fn command(&self) -> ManagementCommand {
        match self {
            Self::Groups(after) => ManagementCommand::AgentWorkList {
                project_id: None,
                after: after.clone(),
                limit: Some(16),
                include_pool_agents: true,
            },
            Self::Records { id, after } => ManagementCommand::AgentWork {
                id: id.clone(),
                after: after.clone(),
                limit: Some(16),
            },
        }
    }
}
#[derive(Debug)]
struct Page {
    rows: Vec<Value>,
    next: Option<String>,
}
// The index has request IDs and display names, but no stable Agent ID.
// Reserve index zero for the prompt when the list is ambiguous.
fn selected_request(groups: &[Value], selected: usize) -> Option<&str> {
    let index = selected.checked_sub(usize::from(groups.len() > 1))?;
    groups.get(index)?["requestId"].as_str().filter(|id| !id.is_empty())
}

fn page(query: &Query, value: &Value) -> Result<Page, String> {
    let group = matches!(query, Query::Groups(_));
    if let Query::Records { id, .. } = query {
        if value["requestId"] != *id {
            return Err("History response does not match the selected request.".into());
        }
    }
    let source = &value[if group { "requests" } else { "work" }];
    let rows = source["items"]
        .as_array()
        .filter(|r| r.len() <= 16)
        .ok_or("History response could not be verified.")?
        .clone();
    let next = match &source["nextAfter"] {
        Value::Null => None,
        Value::String(s) if s.len() <= 128 => Some(s.clone()),
        _ => return Err("History response could not be verified.".into()),
    };
    Ok(Page { rows, next })
}
fn matches_assignment(
    agent: &str,
    id: &str,
    assignment: &Value,
    membership: &Value,
) -> bool {
    let a = &assignment["assignment"];
    let m = &membership["membership"];
    a["requestId"] == id
        && a["agentId"] == agent
        && a["id"].as_str().is_some_and(|id| !id.is_empty())
        && m["requestId"] == id
        && m["agentId"] == agent
        && m["assignmentId"] == a["id"]
}
/// An Agent can work in a room it joined after provisioning. Only the
/// server's reviewable execution for this exact message establishes that room.
fn reviewable_execution(status: &Value, room: &str, event: &str, agent: &str) -> bool {
    status["executions"].as_array().is_some_and(|rows| rows.iter().any(|row| {
        row["roomId"] == room && row["eventId"] == event && row["agentId"] == agent
            && row["viewerCanReview"] == true
            && matches!(row["state"].as_str(), Some("unknown" | "reply_unknown"))
    }))
}

async fn read(query: Query, context: &OriginalWork) -> Result<Page, String> {
    if !context.session.is_current() {
        return Err("History session changed. Reopen the original record.".into());
    }
    let service = super::backend::Service::for_current()?;
    let manager = service
        .management(ManagementPackage {
            digest: blake3::hash(b"hagency-desktop-original-work-read-v1")
                .to_hex()
                .to_string(),
            instance: 1,
            account_epoch: 1,
            permissions: vec![
                ManagementPermission::ReadAgentWork,
                ManagementPermission::ReadAgentStatus,
            ],
        })
        .await?;
    struct Retire(std::sync::Arc<::hagency::daemon::bridge::ManagementClient>);
    impl Drop for Retire {
        fn drop(&mut self) {
            self.0.retire();
        }
    }
    let manager = Retire(manager);
    if !context.session.is_current() {
        return Err("History session changed. Reopen the original record.".into());
    }
    if let Query::Records { id, .. } = &query {
        let assignment = manager
            .0
            .central(ManagementCommand::AgentAssignment { id: id.clone() })
            .await
            .map_err(|_| {
                "Original records could not be read. Check access and connection, then refresh."
                    .to_owned()
            })?;
        if !context.session.is_current() {
            return Err("History session changed. Reopen the original record.".into());
        }
        let membership = manager
            .0
            .central(ManagementCommand::AgentMembership { id: id.clone() })
            .await
            .map_err(|_| {
                "Original records could not be read. Check access and connection, then refresh."
                    .to_owned()
            })?;
        let same_assignment = matches_assignment(&context.agent, id, &assignment, &membership);
        let mut room_matches = membership["membership"]["roomId"] == context.room.as_str();
        if same_assignment && !room_matches {
            let status = service.read_shared_approvals(Some(context.room.to_string()), None, None, true)
                .await.map_err(|_| "Original records could not be read. Check access and connection, then refresh.".to_owned())?;
            room_matches = reviewable_execution(&status, context.room.as_str(), context.event.as_str(), &context.agent);
        }
        if !same_assignment || !room_matches {
            return Err("This request does not match the original Agent and room. Choose another Agent or check the execution device.".into());
        }
    }
    if !context.session.is_current() {
        return Err("History session changed. Reopen the original record.".into());
    }

    let value = manager.0.central(query.command()).await.map_err(|_| {
        "Original records could not be read. Check access and connection, then refresh.".to_owned()
    })?;
    page(&query, &value)
}
fn records(rows: &[Value], event: &str) -> String {
    let mut output = Vec::new();
    for row in rows.iter().filter(|row| row["eventId"] == event) {
        let text = |field: &str| row[field].as_str().unwrap_or("Not confirmed");
        let state = |field: &str| {
            crate::i18n::tr(match row[field].as_str() {
                Some("unknown") => "Unknown",
                Some("queued") => "Queued",
                Some("acknowledged") => "Received by executor",
                Some("started") => "Start recorded",
                Some("completed") => "Response completed",
                Some("failed") => "Agent run failed.",
                Some("cancelled") => "Cancelled",
                Some("sent") => "Sent",
                Some("pending") => "Pending",
                Some("issued") => "Delivery requested",
                Some("blocked") => "Blocked",
                _ => "Not confirmed",
            })
            .to_owned()
        };
        let mut lines = vec![
            crate::i18n::format("Original task: {id}", &[("id", text("id").into())]),
            crate::i18n::format("Execution: {id}", &[("id", text("executionId").into())]),
            crate::i18n::format("Recorded work state: {state}", &[("state", state("state"))]),
            crate::i18n::format(
                "Reply delivery state: {state}",
                &[("state", state("replyState"))],
            ),
        ];
        for (field, label) in [
            ("createdAtMs", "Task recorded at {time}"),
            ("startedAtMs", "Start recorded at {time}"),
            ("completedAtMs", "End recorded at {time}"),
        ] {
            if let Some(time) = row[field].as_i64().and_then(chrono::DateTime::from_timestamp_millis) {
                lines.push(crate::i18n::format(label, &[("time", time.to_rfc3339())]));
            }
        }
        if row["usage"].is_object() {
            let usage = &row["usage"];
            let amount = |key: &str| {
                usage[key]
                    .as_i64()
                    .filter(|n| *n >= 0)
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| crate::i18n::tr("Not confirmed").into())
            };
            lines.push(crate::i18n::format("Known consumed tokens: {known}. Retained accounting total: {retained}. Usage final: {final}.",&[("known",amount("knownConsumedTokens")),("retained",amount("retainedTokens")),("final",crate::i18n::tr(if usage["complete"]==true{"Yes"}else{"No"}).into())]));
        } else {
            lines.push(
                crate::i18n::tr("No usage receipt is available. Do not assume the cost is zero.")
                    .into(),
            );
        }
        output.push(lines.join("\n"));
    }
    if output.is_empty() {
        crate::i18n::tr("No matching original message on this page. Check further pages or the execution device; this does not prove nothing happened.").into()
    } else {
        output.join("\n\n")
    }
}
#[derive(Debug)]
struct ReadResult {
    context: OriginalWork,
    nonce: u64,
    query: Query,
    result: Result<Page, String>,
}
const CAPTION_PADDING: f64 = if cfg!(target_os = "macos") { 28.0 } else { 0.0 };

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.WorkReview = #(WorkReview::register_widget(vm)) {
        ..mod.widgets.RoundedView
        width: Fill {max: 680} height: Fill {max: 680} flow: Down
        margin: Inset{top: mod.widgets.SAFE_INSET_PAD_TOP + #(CAPTION_PADDING) + 12 left: 20 right: 20 bottom: 20}
        padding: 16 spacing: 12
        show_bg: true
        draw_bg +: {color: mod.widgets.RINX_SURFACE border_color: mod.widgets.RINX_BORDER border_size: 1 border_radius: theme.corner_radius}
        View {width: Fill height: Fit flow: Right spacing: 12
            Label {width: Fill height: Fit flow: Flow.Right{wrap:true} text:#(crate::i18n::tr("Review original task records")) i18n_text:"Review original task records" draw_text.color:mod.widgets.RINX_INK}
            close := Button {text:#(crate::i18n::tr("Close")) i18n_text:"Close"}
        }
        Label {width: Fill height: Fit flow: Flow.Right{wrap:true} text:#(crate::i18n::tr("Unknown is not failed. Check tool receipts, files and external systems on the execution device before starting a separate request.")) i18n_text:"Unknown is not failed. Check tool receipts, files and external systems on the execution device before starting a separate request." draw_text.color:mod.widgets.RINX_MUTED}
        ScrollYView {width: Fill height: Fill flow: Down spacing: 12
            source := Label {width: Fill height: Fit flow: Flow.Right{wrap:true} draw_text.color:mod.widgets.RINX_MUTED}
            status := Label {width: Fill height: Fit flow: Flow.Right{wrap:true} draw_text.color:mod.widgets.RINX_MUTED}
            groups := RobrixSettingsDropDown {
                width: Fill height: 40 margin: 0 labels: []
                popup_menu_position: PopupMenuPosition.BelowInput
                popup_max_height: 288.0
            }
            show_group := Button {width: Fill text:#(crate::i18n::tr("Read selected Agent history")) i18n_text:"Read selected Agent history"}
            entries := Label {width: Fill height: Fit flow: Flow.Right{wrap:true} draw_text.color:mod.widgets.RINX_INK}
        }
        View {width: Fill height: Fit flow: Flow.Right{wrap:true} spacing: 8
            source_message := Button {text:#(crate::i18n::tr("Open original message")) i18n_text:"Open original message"}
            refresh := Button {text:#(crate::i18n::tr("Refresh status")) i18n_text:"Refresh status"}
            next := Button {text:#(crate::i18n::tr("Next page")) i18n_text:"Next page"}
            back := Button {text:#(crate::i18n::tr("Choose another Agent")) i18n_text:"Choose another Agent"}
        }
    }
}
#[derive(Script, ScriptHook, Widget)]
pub struct WorkReview {
    #[deref]
    view: View,
    #[rust]
    context: Option<OriginalWork>,
    #[rust]
    query: Option<Query>,
    #[rust]
    groups: Vec<Value>,
    #[rust]
    group_menu_width: f64,
    #[rust]
    groups_after: Option<String>,
    #[rust]
    groups_next: Option<String>,
    #[rust]
    rows: Vec<Value>,
    #[rust]
    next: Option<String>,
    #[rust]
    selected: usize,
    #[rust]
    loading: bool,
    #[rust]
    nonce: u64,
    #[rust]
    error: String,
    #[rust]
    task: Option<tokio::task::JoinHandle<()>>,
}
impl WorkReview {
    fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.nonce = self.nonce.wrapping_add(1);
        self.loading = false;
    }
    fn render(&mut self, cx: &mut Cx) {
        let groups = matches!(self.query, Some(Query::Groups(_)));
        for id in [ids!(groups), ids!(show_group)] {
            self.view.widget(cx, id).set_visible(cx, groups);
        }
        self.view.widget(cx, ids!(back)).set_visible(cx, !groups);
        let mut labels = self
            .groups
            .iter()
            .map(|r| {
                format!(
                    "{} · {}",
                    r["agentName"].as_str().unwrap_or("Agent"),
                    r["projectName"]
                        .as_str()
                        .or(r["poolName"].as_str())
                        .unwrap_or("")
                )
            })
            .collect::<Vec<_>>();
        if labels.len() > 1 {
            labels.insert(0, crate::i18n::tr("Choose an Agent").to_owned());
        }
        let last = labels.len().saturating_sub(1);
        self.view.drop_down(cx, ids!(groups)).set_labels(cx, labels);
        self.view
            .drop_down(cx, ids!(groups))
            .set_selected_item(cx, self.selected.min(last));
        let status = if self.loading {
            crate::i18n::tr("Checking…")
        } else if !self.error.is_empty() {
            crate::i18n::tr(&self.error)
        } else {
            crate::i18n::tr(
                "Records are read-only. Missing records do not mean there were no side effects or charges.",
            )
        };
        self.view.label(cx, ids!(status)).set_text(cx, status);
        if let Some(context) = &self.context {
            self.view.label(cx, ids!(source)).set_text(
                cx,
                &format!("{}\n{}\n{}", context.room, context.event, context.agent),
            );
            let entries = if groups {
                String::new()
            } else {
                records(&self.rows, context.event.as_str())
            };
            self.view.label(cx, ids!(entries)).set_text(cx, &entries);
        }
        for id in [ids!(refresh), ids!(back), ids!(source_message)] {
            self.view.button(cx, id).set_enabled(cx, !self.loading);
        }
        self.view
            .button(cx, ids!(show_group))
            .set_enabled(cx, !self.loading && selected_request(&self.groups, self.selected).is_some());
        self.view
            .button(cx, ids!(next))
            .set_enabled(cx, !self.loading && self.next.is_some());
        self.view.redraw(cx);
    }
    fn load(&mut self, cx: &mut Cx, query: Query) {
        let Some(context) = self.context.clone().filter(|c| c.session.is_current()) else {
            return;
        };
        self.cancel();
        self.loading = true;
        self.error.clear();
        self.rows.clear();
        self.next = None;
        if let Query::Groups(after) = &query {
            self.groups.clear();
            self.groups_after = after.clone();
        }
        self.query = Some(query.clone());
        let nonce = self.nonce;
        self.render(cx);
        self.task = Some(crate::account_session::spawn(async move {
            let result=tokio::time::timeout(std::time::Duration::from_secs(30),read(query.clone(),&context)).await.unwrap_or_else(|_|Err("Original records could not be read. Check access and connection, then refresh.".into()));
            Cx::post_action(ReadResult {
                context,
                nonce,
                query,
                result,
            });
        }));
    }
}
impl Drop for WorkReview {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Widget for WorkReview {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self
            .context
            .as_ref()
            .is_some_and(|c| !c.session.is_current())
        {
            self.cancel();
            self.context = None;
            self.groups.clear();
            self.rows.clear();
            self.view.label(cx, ids!(entries)).set_text(cx, "");
            self.view.label(cx, ids!(source)).set_text(cx, "");
            cx.action(WorkReviewAction::Close);
            return;
        }
        if let Event::Actions(actions) = event {
            for action in actions {
                if let Some(done) = action.downcast_ref::<ReadResult>()
                    && self.loading
                    && done.context.session.is_current()
                    && self.context.as_ref() == Some(&done.context)
                    && done.nonce == self.nonce
                    && self.query.as_ref() == Some(&done.query)
                {
                    self.loading = false;
                    self.task.take();
                    match &done.result {
                        Ok(page) => {
                            self.next = page.next.clone();
                            match &done.query {
                                Query::Groups(_) => {
                                    self.groups = page.rows.clone();
                                    self.groups_next = page.next.clone();
                                    self.selected = 0;
                                }
                                _ => self.rows = page.rows.clone(),
                            }
                        }
                        Err(error) => {
                            self.error = if error
                                == "This request does not match the original Agent and room. Choose another Agent or check the execution device."
                            {
                                error.clone()
                            } else {
                                "Original records could not be read. Check access and connection, then refresh.".into()
                            }
                        }
                    }
                    self.render(cx);
                }
            }
            if self.view.button(cx, ids!(close)).clicked(actions) {
                cx.action(WorkReviewAction::Close);
            }
            if self.loading {
                return;
            }
            if let Some(index) = self.view.drop_down(cx, ids!(groups)).selected(actions) {
                self.selected = index;
                self.view.button(cx, ids!(show_group))
                    .set_enabled(cx, selected_request(&self.groups, index).is_some());
            }
            if self.view.button(cx, ids!(show_group)).clicked(actions)
                && let Some(id) = selected_request(&self.groups, self.selected).map(str::to_owned)
            {
                self.load(cx, Query::Records { id, after: None });
            }
            if self.view.button(cx, ids!(refresh)).clicked(actions)
                && let Some(query) = self.query.clone()
            {
                self.load(cx, query);
            }
            if self.view.button(cx, ids!(back)).clicked(actions) {
                self.query = Some(Query::Groups(self.groups_after.clone()));
                self.next = self.groups_next.clone();
                self.rows.clear();
                self.render(cx);
            }
            if self.view.button(cx, ids!(next)).clicked(actions)
                && let (Some(after), Some(query)) = (self.next.clone(), self.query.clone())
            {
                let next = match query {
                    Query::Groups(_) => Query::Groups(Some(after)),
                    Query::Records { id, .. } => Query::Records {
                        id,
                        after: Some(after),
                    },
                };
                self.load(cx, next);
            }
            if self.view.button(cx, ids!(source_message)).clicked(actions)
                && let Some(context) = &self.context
                && context.session.is_current()
            {
                crate::matrix_links::open(
                    &context
                        .room
                        .matrix_to_event_uri(context.event.clone())
                        .to_string(),
                );
                cx.action(WorkReviewAction::Close);
            }
        }
        if self.context.is_some() && !self.groups.is_empty() {
            let picker = self.view.drop_down(cx, ids!(groups));
            crate::shared::dropdown::fit_agent_menu(cx, picker, &mut self.group_menu_width);
        }
        self.view.handle_event(cx, event, scope);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}
impl WorkReviewRef {
    pub(crate) fn open(&self, cx: &mut Cx, context: OriginalWork) {
        if let Some(mut this) = self.borrow_mut() {
            this.cancel();
            this.context = Some(context);
            this.groups.clear();
            this.groups_next = None;
            this.groups_after = None;
            this.selected = 0;
            this.load(cx, Query::Groups(None));
        }
    }
    pub(crate) fn clear(&self, cx: &mut Cx) {
        if let Some(mut this) = self.borrow_mut() {
            this.cancel();
            this.context = None;
            this.groups.clear();
            this.rows.clear();
            for id in [ids!(source), ids!(entries), ids!(status)] {
                this.view.label(cx, id).set_text(cx, "");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ambiguous_history_requires_selection_and_retains_the_last_request() {
        let rows = [json!({"requestId":"first"}), json!({"requestId":"last"})];
        assert_eq!(selected_request(&[], 0), None);
        assert_eq!(selected_request(&rows[..1], 0), Some("first"));
        assert_eq!(selected_request(&rows, 0), None);
        assert_eq!(selected_request(&rows, 1), Some("first"));
        assert_eq!(selected_request(&rows, 2), Some("last"));
        assert_eq!(selected_request(&rows, 3), None);
    }

    #[test]
    fn every_review_query_is_read_only_and_keeps_its_original_request_and_cursor() {
        let groups = Query::Groups(Some("original-cursor".into())).command();

        assert!(
            matches!(groups,ManagementCommand::AgentWorkList{after:Some(ref cursor),limit:Some(16),include_pool_agents:true,..} if cursor=="original-cursor")
        );
        let records = Query::Records {
            id: "request-original".into(),
            after: Some("work-original".into()),
        }
        .command();

        assert!(
            matches!(records,ManagementCommand::AgentWork{id,after:Some(cursor),limit:Some(16)} if id=="request-original" && cursor=="work-original")
        );
    }
    #[test]
    fn original_agent_room_request_and_assignment_must_all_match_before_reading_history() {
        let a =
            json!({"assignment":{"id":"assignment-a","requestId":"request-a","agentId":"agent-a"}});
        let m = json!({"membership":{"assignmentId":"assignment-a","requestId":"request-a","agentId":"agent-a","roomId":"!a:test"}});
        assert!(matches_assignment("agent-a", "request-a", &a, &m));
        assert!(!matches_assignment("agent-b", "request-a", &a, &m));
        assert!(!matches_assignment("agent-a", "request-b", &a, &m));
        let mut wrong = m.clone();
        wrong["membership"]["assignmentId"] = json!("other");
        assert!(!matches_assignment("agent-a", "request-a", &a, &wrong));
        let mut status = json!({"executions":[{"roomId":"!invited:x","eventId":"$original",
            "agentId":"agent-a","state":"unknown","viewerCanReview":true}]});
        assert!(reviewable_execution(&status,"!invited:x","$original","agent-a"));
        assert!(!reviewable_execution(&status,"!other:x","$original","agent-a"));
        assert!(!reviewable_execution(&status,"!invited:x","$other","agent-a"));
        assert!(!reviewable_execution(&status,"!invited:x","$original","agent-b"));
        status["executions"][0]["viewerCanReview"] = json!(false);
        assert!(!reviewable_execution(&status,"!invited:x","$original","agent-a"));
    }
    #[test]
    fn history_identity_shape_and_allocation_are_checked_before_display() {
        let query = Query::Records {
            id: "original".into(),
            after: None,
        };
        assert!(
            page(
                &query,
                &json!({"requestId":"other","work":{"items":[],"nextAfter":null}})
            )
            .is_err()
        );
        assert!(page(&query,&json!({"requestId":"original","work":{"items":vec![json!({});17],"nextAfter":null}})).is_err());
        assert!(
            page(
                &query,
                &json!({"requestId":"original","work":{"items":[],"nextAfter":"x".repeat(129)}})
            )
            .is_err()
        );
        assert!(
            page(
                &query,
                &json!({"requestId":"original","work":{"items":[],"nextAfter":null}})
            )
            .is_ok()
        );
    }
    #[test]
    fn unknown_with_a_completed_external_effect_and_lost_reply_never_becomes_failed_or_free() {
        // A retained original result, not a command to run the tool again.
        let rows = vec![
            json!({"id":"original-work","executionId":"original-execution","eventId":"$original","state":"unknown","replyState":"unknown","usage":{"knownConsumedTokens":20,"retainedTokens":80,"complete":false}}),
        ];
        let text = records(&rows, "$original");
        for required in ["original-work", "original-execution", "unknown", "20", "80"] {
            assert!(text.to_lowercase().contains(required), "{text}");
        }
        assert!(!text.to_lowercase().contains("send again"));
        assert!(!text.contains("failed"));
        assert!(records(&rows, "$other").contains("does not prove nothing happened"));
        let missing = records(
            &[json!({"eventId":"$original","state":"unknown"})],
            "$original",
        );
        assert!(missing.contains("Do not assume the cost is zero"));
    }
    #[test]
    fn review_shows_only_recorded_stages_of_the_original_event() {
        let row = json!({"eventId":"$original","state":"unknown","createdAtMs":1000,"startedAtMs":2000,"completedAtMs":null});
        let other = json!({"eventId":"$other","completedAtMs":3000});
        let text = records(&[row, other], "$original");
        assert!(text.contains("Task recorded at 1970-01-01T00:00:01+00:00"));
        assert!(text.contains("Start recorded at 1970-01-01T00:00:02+00:00"));
        assert!(!text.contains("End recorded at"));
        assert!(text.contains("Unknown"));
    }
    fn fixture() -> (Cx, WorkReview) {
        fixture_with(crate::theme::Selection::default())
    }
    fn fixture_with(selection: crate::theme::Selection) -> (Cx, WorkReview) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let review = cx.with_vm(|vm| {
            crate::theme::tests::install(vm, selection);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm,{mod.widgets.WorkReview {}});
            let review = WorkReview::script_from_value(vm, value);
            assert!(vm.take_errors().is_empty());
            review
        });
        (cx, review)
    }
    #[test]
    fn history_view_has_only_read_navigation_and_no_automatic_task_creation() {
        let (mut cx, mut view) = fixture();
        view.query = Some(Query::Groups(None));
        view.render(&mut cx);
        assert!(
            !view
                .view
                .button(&mut cx, ids!(show_group))
                .borrow()
                .unwrap()
                .enabled()
        );
        assert!(
            !view
                .view
                .button(&mut cx, ids!(next))
                .borrow()
                .unwrap()
                .enabled()
        );
        for id in [ids!(retry), ids!(send), ids!(approve), ids!(start)] {
            assert!(view.view.widget(&mut cx, id).is_empty());
        }
        let close = view.view.button(&mut cx, ids!(close)).widget_uid();
        let clicked = cx.capture_actions(|cx| {
            cx.widget_action(close, ButtonAction::Clicked(KeyModifiers::default()))
        });
        let actions = cx.capture_actions(|cx| {
            view.handle_event(cx, &Event::Actions(clicked), &mut Scope::empty())
        });
        assert!(actions.iter().any(|a| matches!(
            a.downcast_ref::<WorkReviewAction>(),
            Some(WorkReviewAction::Close)
        )));
        assert!(view.task.is_none());
    }

    /// #428: the modal's own background must be painted. With the bare `DrawQuad` that
    /// `View` starts from, `draws_nothing` is true, the view only records a rect area and
    /// the review text sits straight on the dimmed chat behind it.
    #[test]
    fn the_review_modal_paints_an_opaque_theme_surface_in_light_and_dark() {
        use crate::theme::{Appearance, Selection};
        use makepad_widgets::makepad_draw::cx_draw::CxDraw;
        for appearance in [Appearance::Light, Appearance::Dark] {
            let (mut cx, mut review) = fixture_with(Selection {
                appearance,
                ..Selection::default()
            });
            let surface = cx.with_vm(|vm| crate::theme::snapshot_for_vm(vm)).surface;
            let size = dvec2(680.0, 680.0);
            cx.redraw_all();
            let pass = DrawPass::new(&mut cx);
            pass.set_size(&mut cx, size);
            let mut list = DrawList2d::new(&mut cx);
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(&mut cx, &event);
            let mut cx2d = Cx2d::new(&mut draw);
            cx2d.begin_pass(&pass, None);
            list.begin_always(&mut cx2d);
            cx2d.begin_root_turtle(size, Layout::flow_down());
            review.draw_walk_all(&mut cx2d, &mut Scope::empty(), Walk::fill());
            cx2d.end_pass_sized_turtle();
            list.end(&mut cx2d);
            cx2d.end_pass(&pass);
            assert!(review.view.show_bg, "{appearance:?}");
            assert!(
                review.view.draw_bg.draw_vars.draw_shader_id.is_some(),
                "{appearance:?}"
            );
            assert!(
                !review.view.draw_bg.draws_nothing(&mut cx2d),
                "{appearance:?}: the background must use a shader that paints"
            );
            drop(cx2d);
            drop(draw);
            let area = review.view.area();
            assert!(
                matches!(area, Area::Instance(_)),
                "{appearance:?}: the background must be a drawn instance, not a bare rect: {area:?}"
            );
            let rect = area.rect(&cx);
            assert!(
                rect.size.x > 0.0 && rect.size.y > 0.0,
                "{appearance:?}: {rect:?}"
            );
            let mut color = [0.0f32; 4];
            assert!(
                review.view.draw_bg.draw_vars.get_instance_on_area(
                    &cx,
                    live_id!(color),
                    &mut color
                ),
                "{appearance:?}: the drawn background has a color input"
            );
            let expected = [surface.x, surface.y, surface.z, surface.w];
            assert_eq!(
                expected[3], 1.0,
                "{appearance:?}: the theme surface is opaque"
            );
            for (got, want) in color.iter().zip(expected) {
                assert!(
                    (got - want).abs() < 1e-3,
                    "{appearance:?}: {color:?} != {expected:?}"
                );
            }
        }
    }
}
