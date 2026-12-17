//! Permission cards read through authenticated Hagency management, never chat text.
use makepad_widgets::*;
use serde_json::Value;
use std::time::{Duration, Instant};
use super::permission_retry::PermissionRetry;
use crate::hagency::backend::Service;
use crate::hagency::permission_failure::{PermissionFailure, Recovery};
use crate::hagency::addressing;
use crate::hagency::resend_offers::{self, Resend, SENT_AGAIN_BY, UNPROCESSED_BY, row_agent};

/// The account session a read belongs to. An answer from another one is dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PermissionScope {
    epoch: u64,
    revision: u64,
}
impl PermissionScope {
    fn capture() -> Self {
        Self {
            epoch: crate::account_session::epoch(),
            revision: crate::sliding_sync::client_revision(),
        }
    }
    fn is_current(self) -> bool {
        self == Self::capture()
            && !crate::account_session::is_closing()
            && !crate::sliding_sync::account_changing()
            && !crate::logout::logout_state_machine::is_logout_in_progress()
    }
}

#[derive(Debug)]
struct PermissionResult {scope:PermissionScope,identity:String,room:String,thread:String,nonce:u64,value:Result<Value,PermissionFailure>}
#[derive(Default)]
struct RoomAllowances {
    supported: bool,
    requested: bool,
    cursor: String,
    next: Option<String>,
    checked: Option<std::time::Instant>,
    /// Each Agent's Matrix ID with its notice, shown with the Agent's room name once known.
    rows: Vec<(String,&'static str)>,
    text: String,
}
impl RoomAllowances {
    fn request(&mut self) -> Option<String> {
        self.requested=self.supported && self.checked.is_none_or(|t| t.elapsed()>=std::time::Duration::from_secs(30));
        self.requested.then(|| self.cursor.clone())
    }
    fn receive(&mut self, value:&Value) {
        if value["roomAllowanceSupported"]!=true { *self=Self::default(); return; }
        self.supported=true;
        if !self.requested { return; }
        self.requested=false;
        self.checked=Some(std::time::Instant::now());
        let page=&value["roomAllowancePage"];
        self.next=page["next"].as_str().filter(|s| !s.is_empty() && s.len()<=255).map(str::to_owned);
        let rows=page["items"].as_array().into_iter().flatten();
        self.rows=rows.filter_map(|r|{
            let agent=r["agentMxid"].as_str().filter(|id| id.starts_with('@') && id.len()<=255 && !id.chars().any(char::is_control))?;
            let msg=match r["state"].as_str()? {
                "exhausted"=>"{agent}: allowance used up.",
                "usage_unresolved"=>"{agent}: waiting for usage to settle.",
                "renewal_waiting_capacity"=>"{agent}: waiting for pool capacity to renew.",
                "unavailable"=>"{agent}: allowance currently unavailable.",
                _=>return None,
            };
            Some((agent.to_owned(),msg))
        }).take(8).collect();
        self.name(|_| None);
        if self.next.is_none() && self.text.is_empty() { self.cursor.clear(); }
    }
    /// Words the lines with each Agent's name where `name` knows it, its Matrix ID otherwise.
    fn name(&mut self, mut name: impl FnMut(&str)->Option<String>) {
        self.text=self.rows.iter().map(|(agent,msg)| {
            let shown=name(agent).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| agent.clone());
            crate::i18n::format(msg,&[("agent",shown)])
        }).collect::<Vec<_>>().join("\n");
    }
    fn turn_page(&mut self) {
        self.cursor=self.next.take().unwrap_or_default();
        self.rows.clear();
        self.text.clear();
        self.checked=None;
    }
}
#[cfg(test)]
fn execution_row<'a>(value:&'a Value,room:&str,thread:&str)->Option<&'a Value> {
    value["executions"].as_array()?.iter().find(|r|
        r["roomId"]==room && (thread.is_empty() || r["threadRoot"]==thread))
}
/// Whether the server that wrote this row describes each Agent of a message:
/// it names the Agent and says whether the message can be sent again.
fn per_agent(row:&Value)->bool {row["canSendAgain"].is_boolean()}
/// The rows a read lists for this room or thread, newest message first.
fn scope_rows(value:&Value,room:&str,thread:&str)->Vec<Value> {
    value["executions"].as_array().into_iter().flatten().filter(|r|
        r["roomId"]==room && (thread.is_empty() || r["threadRoot"]==thread)).cloned().collect()
}
/// The newest message of `rows`, the rows of a room's or thread's messages,
/// that this client says something of: one row for each Agent it was
/// addressed to, as this client reads them (`addressing::shown`). A message
/// whose rows are all for Agents it is not for, as one that mentions no
/// Agent, says nothing, and the message before it is the newest. A server
/// that does not describe each Agent is read as it always was: by its first
/// row.
fn newest_message(rows:&[Value],room:&str)->Vec<Value> {
    let Some(first)=rows.first() else {return Vec::new()};
    if first["eventId"].as_str().filter(|_| per_agent(first)).is_none() {return vec![first.clone()];}
    let mut events:Vec<&str>=Vec::new();
    for event in rows.iter().filter_map(|r|r["eventId"].as_str()) {
        if !events.contains(&event) {events.push(event);}
    }
    events.into_iter()
        .map(|event|addressing::shown(room,&rows.iter().filter(|r|r["eventId"]==event).collect::<Vec<_>>()))
        .find(|shown|!shown.is_empty())
        .unwrap_or_default()
}
/// The rows of the newest message of this room or thread that this client
/// says something of (`newest_message`).
#[cfg(test)]
fn execution_rows(value:&Value,room:&str,thread:&str)->Vec<Value> {
    newest_message(&scope_rows(value,room,thread),room)
}
/// The message ended for this Agent and was not processed. A message that
/// is still waiting (for the owner's service, for allowance) and a run whose
/// outcome is unknown are not such an end.
fn row_unprocessed(row:&Value)->bool {
    // A message its sender can send again ended without a turn, whatever
    // state it ended in: one that arrived while the Agent was stopped reads
    // "paused" long after the Agent runs again.
    if row["canSendAgain"]==true {return true;}
    match row["state"].as_str() {
        Some("cancelled"|"expired")=>true,
        // The Agent's process changed under the message, or every start
        // failed: the message is lost to it. A server that does not describe
        // each Agent keeps the text this state always had.
        Some("blocked")=>per_agent(row) && row["reason"]=="head_changed",
        _=>false,
    }
}
/// One line of the notice: what happened, and for which Agent when the line
/// would otherwise not say.
#[derive(Clone,Debug,Default,PartialEq)]
struct ExecutionLine {
    /// The Agent's Matrix ID.
    agent:Option<String>,
    /// The Agent's name in this room, once it is known.
    name:Option<String>,
    text:&'static str,
}
impl ExecutionLine {
    fn shown(&self)->String {
        use crate::i18n::{format,tr};
        match (self.name.as_deref().or(self.agent.as_deref()),named(self.text)) {
            (Some(agent),Some(by))=>format(by,&[("agent",agent.to_owned())]),
            (Some(agent),None)=>format("{agent}: {status}",&[("agent",agent.to_owned()),("status",tr(self.text).to_owned())]),
            (None,_)=>tr(self.text).to_owned(),
        }
    }
}
const UNPROCESSED:&str="This message was not processed; it will not retry automatically.";
/// A message its sender sent again to its Agent (`sentAgain`), from any of
/// the sender's devices: the new message is a message of its own.
const SENT_AGAIN:&str="This message was sent again.";
/// A message that ended without a turn and is not offered to its sender,
/// because its Agent is stopped (`notOfferedBecause: agent_stopped`).
const STOPPED:&str="This message was not processed. Its Agent is stopped; it can be sent again once the Agent runs again.";
const STOPPED_BY:&str="{agent} did not process this message and is stopped. It can be sent again once {agent} runs again.";
/// The same, for an Agent that runs but cannot take a new message in this
/// room now (`agent_unavailable`).
const UNAVAILABLE:&str="This message was not processed. Its Agent is not available now; it can be sent again once the Agent can take messages in this room again.";
const UNAVAILABLE_BY:&str="{agent} did not process this message and is not available now. It can be sent again once {agent} can take messages in this room again.";
/// The same, for an Agent whose allowance a copy would wait for as this
/// message did: it is still used up, or the budget that held the message is
/// still the one applied (`allowance_spent`).
const ALLOWANCE_SPENT:&str="This message was not processed. Its Agent's allowance is used up; it can be sent again once the allowance period turns or a budget is applied.";
const ALLOWANCE_SPENT_BY:&str="{agent} did not process this message and its allowance is used up. It can be sent again once the allowance period turns or a budget is applied.";
/// The same, for an Agent whose allowance has no periods, which only a
/// budget applied to it lifts (`allowance_spent_no_period`).
const ALLOWANCE_SPENT_NO_PERIOD:&str="This message was not processed. Its Agent's allowance is used up; it can be sent again once a budget is applied to the Agent.";
const ALLOWANCE_SPENT_NO_PERIOD_BY:&str="{agent} did not process this message and its allowance is used up. It can be sent again once a budget is applied to {agent}.";
/// The same, for an Agent that cannot take a new message in this room
/// (`agent_retired`): its reservation has ended. The server offers the
/// message again if the Agent is reserved again.
const RETIRED:&str="This message was not processed. Its Agent cannot take messages in this room now; it can be sent again if the Agent is reserved again.";
const RETIRED_BY:&str="{agent} did not process this message and cannot take messages in this room now. It can be sent again if {agent} is reserved again.";
/// A message that ended at once because its Agent's earlier usage could not
/// be counted (`endReason: usage_unrepresentable`), in the period a copy
/// would run in too.
const USAGE_ENDED:&str="This message ended without a turn: the Agent's earlier usage could not be counted, so a copy sent now would end the same way.";
/// A run whose outcome is unknown (`unknown`): it may have acted or cost
/// something, and has the review of its original task records.
const OUTCOME_UNKNOWN:&str="Run outcome is unknown. External actions or charges may already exist. Review the original message and task records before starting a separate request.";
/// A reply whose delivery is unknown (`reply_unknown`).
const REPLY_UNKNOWN:&str="Answer delivery could not be confirmed.";
/// The line that names its Agent in its sentence, for a text that does.
fn named(text:&str)->Option<&'static str> {
    match text {
        UNPROCESSED=>Some(UNPROCESSED_BY),
        SENT_AGAIN=>Some(SENT_AGAIN_BY),
        STOPPED=>Some(STOPPED_BY),
        UNAVAILABLE=>Some(UNAVAILABLE_BY),
        ALLOWANCE_SPENT=>Some(ALLOWANCE_SPENT_BY),
        ALLOWANCE_SPENT_NO_PERIOD=>Some(ALLOWANCE_SPENT_NO_PERIOD_BY),
        RETIRED=>Some(RETIRED_BY),
        _=>None,
    }
}
/// What the notice offers for a run whose outcome is unknown, from its row.
#[derive(Clone,Copy,Debug,PartialEq)]
enum Review {
    /// "Review original task records": the reader may read them, or the
    /// server does not say (`viewerCanReview` absent), as before it did.
    Offered,
    /// The review would list nothing for the reader: only a line says who
    /// can read the records.
    ByOwner,
}
/// The line for a reader who cannot review the records: who can
/// (`viewerCanReview`). The owner of the computer that runs the Agent may
/// read it too, and is not one of them.
const OWNER_REVIEWS:&str="The Agent's manager, or the administrator of its project or pool, can review the original task records.";
fn review_of(row:&Value)->Option<Review> {
    if !matches!(row["state"].as_str(),Some("unknown"|"reply_unknown")) {return None;}
    match row["viewerCanReview"].as_bool() {
        Some(false)=>Some(Review::ByOwner),
        _ if row["eventId"].as_str().is_some() && row["agentId"].as_str().is_some()=>Some(Review::Offered),
        _=>None,
    }
}
/// What "Send again" would send for the newest message.
#[cfg(test)]
fn execution_resend(value:&Value,room:&str,thread:&str)->Option<Resend> {
    resend_offers::of_message(&execution_rows(value,room,thread).iter().collect::<Vec<_>>())
}
fn pool_request(row: &Value) -> Option<(String, String)> {
    if row["reason"] != "budget_blocked" { return None; }
    let link = &row["resourceRecovery"];
    let id = link["requestId"].as_str()?;
    let role = link["role"].as_str()?;
    if id.is_empty() || id.len() > 256 || !matches!(role, "manager" | "owner") { return None; }
    Some((id.to_owned(), role.to_owned()))
}
/// Whether one of the Agents of a message, by its rows, works on it.
fn busy(rows:&[&Value])->bool {
    rows.iter().any(|row|
        row["reason"]!="budget_blocked" && matches!(row["state"].as_str(),Some("started"|"pending"|"queued"|"acknowledged"|"bound"|"reply_pending")))
}
#[cfg(test)]
fn execution_busy(value:&Value,room:&str,thread:&str)->bool {
    busy(&execution_rows(value,room,thread).iter().collect::<Vec<_>>())
}
/// What the notice says about a message, by its rows: one line for each
/// Agent that has something to say. An Agent is named when the message went
/// to more than one, and when it did not process the message.
/// `stopped` says whether the run card for a message shows its run stopped.
fn lines_of(rows:&[&Value],stopped:&impl Fn(&str)->bool)->Vec<ExecutionLine> {
    let several=rows.len()>1;
    rows.iter().filter_map(|row| {
        let text=row_notice(row,stopped)?;
        let agent=row_agent(row).filter(|_| several || named(text).is_some()).map(str::to_owned);
        Some(ExecutionLine {agent,name:None,text})
    }).collect()
}
#[cfg(test)]
fn execution_lines(value:&Value,room:&str,thread:&str,stopped:impl Fn(&str)->bool)->Vec<ExecutionLine> {
    lines_of(&execution_rows(value,room,thread).iter().collect::<Vec<_>>(),&stopped)
}
#[cfg(test)]
fn execution_notice(value:&Value,room:&str,thread:&str,stopped:impl Fn(&str)->bool)->Option<&'static str> {
    row_notice(execution_row(value,room,thread)?,&stopped)
}
fn row_notice(row:&Value,stopped:&impl Fn(&str)->bool)->Option<&'static str> {
    // Sent again: whatever state it ended in, its sender reads that, and is
    // offered nothing for it.
    if row["sentAgain"]==true {return Some(SENT_AGAIN);}
    // A message its sender can send again has ended, whatever it waited for:
    // one held by the allowance ends when the allowance period turns.
    if row["canSendAgain"]==true {return Some(UNPROCESSED);}
    if row["reason"]=="owner_daemon_update_required" {
        return Some("Message has not started. The resource owner needs to update Hagency and start its service; the same message can then continue.");
    }
    if row["reason"]=="owner_daemon_unavailable" {
        return Some("Message has not started. Waiting for the resource owner's Hagency service to reconnect.");
    }
    if row["reason"]=="budget_blocked" {
        return Some(match row["budgetState"].as_str() {
            Some("usage_unresolved") => "The previous call has not been settled. Its reserved allowance is unavailable until usage is confirmed.",
            Some("exhausted") => "The Agent's allowance has been used. Check its next renewal period with the resource owner.",
            _ => "No allowance is currently available for this message. Check the Agent's allowance and unsettled calls.",
        });
    }
    // Ended without a turn and not offered to its sender: the server says
    // why there is no "Send again". It says so only when no Agent a copy is
    // sent to could run it, when a copy sent now would wait for the same
    // allowance, or when it could run but for its Agent. An Agent it does
    // not name, and a server that does not say, keep the lines below.
    match row["notOfferedBecause"].as_str() {
        Some("agent_stopped")=>return Some(STOPPED),
        Some("agent_unavailable")=>return Some(UNAVAILABLE),
        Some("agent_retired")=>return Some(RETIRED),
        Some("allowance_spent")=>return Some(ALLOWANCE_SPENT),
        Some("allowance_spent_no_period")=>return Some(ALLOWANCE_SPENT_NO_PERIOD),
        _=>{},
    }
    // A block on usage: nothing settles the Agent's uncounted usage within its
    // period, and an Agent with an applied budget has no periods. A server that
    // ends such a message at once says so (`endReason`). Once the Agent's next
    // period has begun it offers "Send again" (above), or says why not (just
    // above).
    if row["endReason"]=="usage_unrepresentable" {return Some(USAGE_ENDED);}
    // Otherwise (an older server) it waits out its time.
    if row["reason"]=="usage_unrepresentable" {return Some("This message cannot start: the Agent's earlier usage could not be counted. It ends after waiting at most a day.");}
    match row["state"].as_str()? {
        "started"=>Some("Agent is working…"),
        "pending"|"queued"|"acknowledged"|"bound"=>Some("Message queued; waiting for Agent."),
        "unknown"=>Some(OUTCOME_UNKNOWN),
        // The Agent records a stopped run as failed; its run card tells them apart.
        "failed" if row["eventId"].as_str().is_some_and(stopped)=>Some("Run stopped."),
        "failed"=>Some("Agent run failed."),
        "blocked"|"paused" if row_unprocessed(row)=>Some(UNPROCESSED),
        "blocked"=>Some("Message could not start. Check the resource and Agent connection."),
        "paused"=>Some("Agent is paused."),
        "cancelled"|"expired"=>Some(UNPROCESSED),
        "reply_pending"=>Some("Answer generated; waiting for delivery."),
        "reply_unknown"=>Some(REPLY_UNKNOWN),
        _=>None,
    }
}
/// Opens the review of the original task records of the run of `row`, a row
/// of a message of `room`, for the account signed in now.
fn open_review(cx:&mut Cx,room:&str,row:&Value) {
    if let Some(client)=crate::sliding_sync::get_client()
        && let (Ok(room),Some(event),Some(agent),Some(session))=(room.parse(),row["eventId"].as_str().and_then(|e|e.parse().ok()),row["agentId"].as_str(),crate::matrix_context::SessionPin::capture(&client))
        && session.is_current() {
        cx.action(crate::hagency::work_review::WorkReviewAction::Open(crate::hagency::work_review::OriginalWork{session,room,event,agent:agent.into()}));
    }
}
/// The line the notice has for `row`, a row of the reader's own message,
/// that the card on the message shows too: the message ended without a turn
/// and is not offered for its Agent, and why (`notOfferedBecause`), or a
/// copy sent now would end the same way (`endReason`); or the outcome of its
/// run, or of its reply's delivery, is unknown. So an older message still
/// says it once a newer one has the notice.
#[cfg(feature="agent_chat")]
fn own_line(row:&Value)->Option<&'static str> {
    row_notice(row,&|_:&str| false).filter(|text| matches!(*text,
        STOPPED|UNAVAILABLE|RETIRED|ALLOWANCE_SPENT|ALLOWANCE_SPENT_NO_PERIOD|USAGE_ENDED|OUTCOME_UNKNOWN|REPLY_UNKNOWN))
}
/// `text`, a line of the notice, as the notice shows it for the Agent named
/// `agent`, in the sentence that names it or after its name; or, for an
/// Agent the status does not name, as it is.
#[cfg(feature="agent_chat")]
fn line_for(text:&'static str,agent:Option<&str>)->String {
    ExecutionLine{agent:agent.map(str::to_owned),name:None,text}.shown()
}
/// The action of the card's review button.
#[cfg(feature="agent_chat")]
pub(crate) const REVIEW_RECORDS:&str="review_records";
/// What the card on a message says and offers, besides an approval request.
#[cfg(feature="agent_chat")]
#[derive(Clone,Debug,Default,PartialEq)]
pub(crate) struct MessageCard {
    /// A line for each Agent that has something to say: its Matrix ID, when
    /// the status gives it, and the notice's text (`line_for`).
    lines:Vec<(Option<String>,&'static str)>,
    /// "Send again" is offered.
    send_again:bool,
    /// The row of the run whose outcome is unknown, when the reader may
    /// review its original task records (`Review::Offered`).
    review:Option<Value>,
    /// Only others may review them: a line says who (`OWNER_REVIEWS`).
    others_review:bool,
}
/// What the card on a message says and offers, from `rows`, its rows in the
/// newest read of the status that lists it, for the Agents it is for
/// (`resend_offers::shown_rows`); `offer`, what "Send again" offers for it
/// here now (`resend_offers::for_event`); and `own`, whether the reader sent
/// it. Every message says for which Agents it is offered, and was sent
/// again. The reader's own message also has the notice's line for each
/// Agent that it is not offered for, or whose outcome is unknown, with the
/// review of the first such run or who can review it, as the notice has
/// them for the newest message (`own_line`, `review_of`): only its sender is
/// offered a message or told why not, and the review is the sender's to
/// make. None: there is nothing to say.
#[cfg(feature="agent_chat")]
pub(crate) fn message_card(rows:&[Value],offer:Option<&Resend>,own:bool)->Option<MessageCard> {
    let mut card=MessageCard{send_again:offer.is_some(),..MessageCard::default()};
    card.lines.extend(offer.into_iter().flat_map(|offer|&offer.agents).map(|agent|(Some(agent.clone()),UNPROCESSED)));
    card.lines.extend(rows.iter().filter(|row|row["sentAgain"]==true)
        .filter_map(|row|Some((Some(row_agent(row)?.to_owned()),SENT_AGAIN))));
    if own {
        card.lines.extend(rows.iter().filter_map(|row|Some((row_agent(row).map(str::to_owned),own_line(row)?))));
        let unknown=rows.iter().find(|row|matches!(row["state"].as_str(),Some("unknown"|"reply_unknown")));
        match unknown.and_then(|row|Some((row,review_of(row)?))) {
            Some((row,Review::Offered))=>card.review=Some(row.clone()),
            Some((_,Review::ByOwner))=>card.others_review=true,
            None=>{},
        }
    }
    (!card.lines.is_empty()).then_some(card)
}
/// The card's state for `card`: its lines, with each Agent named by `name`;
/// its title and badge; and its buttons, "Send again" and the review of
/// original task records (`REVIEW_RECORDS`). The badge says what the reader
/// can do: send it again, review what an unknown outcome may have done, or
/// nothing now, as it was sent again or is not offered.
#[cfg(feature="agent_chat")]
pub(crate) fn card_state(card:&MessageCard,mut name:impl FnMut(&str)->String)->crate::agent_chat::approval_card::ApprovalCardState {
    use crate::agent_chat::approval::{ActionStyle,ApprovalAction,ApprovalDecisionState};
    use crate::i18n::tr;
    let mut summary=Vec::new();
    for (agent,text) in &card.lines {
        let agent=agent.as_deref().map(&mut name);
        summary.push(line_for(*text,agent.as_deref()));
    }
    if card.others_review {summary.push(tr(OWNER_REVIEWS).to_owned());}
    let unknown=card.lines.iter().any(|(_,text)|matches!(*text,OUTCOME_UNKNOWN|REPLY_UNKNOWN));
    let mut actions=Vec::new();
    if card.send_again {
        actions.push(ApprovalAction{id:"send_again".into(),label:"Send again".into(),style:ActionStyle::Primary});
    }
    if card.review.is_some() {
        actions.push(ApprovalAction{id:REVIEW_RECORDS.into(),label:"Review original task records".into(),style:ActionStyle::Secondary});
    }
    let badge=if card.send_again {"Can be sent again"}
        else if unknown {"Review needed"}
        else if card.lines.iter().any(|(_,text)|*text==SENT_AGAIN) {"Sent again"}
        else {"Cannot be sent again now"};
    crate::agent_chat::approval_card::ApprovalCardState {
        title:tr(if unknown {"Outcome unknown"} else {"Not processed"}).to_owned(),
        summary:summary.join("\n"),
        decision:if actions.is_empty() {ApprovalDecisionState::Confirmed(badge.into())} else {ApprovalDecisionState::Offered(badge.into())},
        actions,
    }
}
/// Opens the review that the card on `event` of `room` offers, for a
/// message the reader sent (`card_review`).
#[cfg(feature="agent_chat")]
pub(crate) fn review_from_card(cx:&mut Cx,room:&str,event:&str,own:bool) {
    if let Some(row)=card_review(room,event,own) {
        open_review(cx,room,&row);
    }
}
/// The row of the run whose review the card on `event` of `room` offers, as
/// the newest read that lists the message has its rows
/// (`resend_offers::shown_rows`): for a message the reader sent (`own`)
/// whose outcome is unknown, and that the reader may review (`message_card`).
#[cfg(feature="agent_chat")]
fn card_review(room:&str,event:&str,own:bool)->Option<Value> {
    message_card(&resend_offers::shown_rows(room,event),None,own).and_then(|card|card.review)
}
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.SharedPermissionNotice = #(SharedPermissionNotice::register_widget(vm)) {
        ..mod.widgets.View
        width: Fill height: Fit flow: Down spacing: 8 padding: 12
        visible: false show_bg: true draw_bg.color: mod.widgets.RINX_HOVER
        status := View {width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}
            activity_spinner := PacedLoadingSpinner {width: 20 height: 20 visible: false draw_bg +: {color: mod.widgets.RINX_ACCENT stroke_width: 2.0}}
            title := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_INK}
        }
        context := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_MUTED}
        room_allowances := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_INK visible: false}
        allowance_page := Button {text: #(crate::i18n::tr("Other room Agents")) i18n_text: "Other room Agents" visible: false}
        request_details := ScrollYView {width: Fill height: Fit{max: FitBound.Abs(260.0)}
            details := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_INK}
        }
        hint := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_MUTED}
        actions := View {width: Fill height: Fit flow: Down spacing: 4
            once := Button {width: Fill text: #(crate::i18n::tr("Approve once")) i18n_text: "Approve once"}
            session := Button {width: Fill text: #(crate::i18n::tr("Always approve for this session")) i18n_text: "Always approve for this session"}
            deny := Button {width: Fill text: #(crate::i18n::tr("Deny")) i18n_text: "Deny"}
        }
        review_actions := View {visible: false width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 8
            execution_review := Button {visible:false width:Fit height:36 text:#(crate::i18n::tr("Review original task records")) i18n_text:"Review original task records"}
            dismiss_unknown := Button {visible:false width:Fit height:36 text:#(crate::i18n::tr("Dismiss")) i18n_text:"Dismiss"}
        }
        execution_resend := Button {visible:false width:Fill text:#(crate::i18n::tr("Send again")) i18n_text:"Send again"}
        recovery := View {width: Fill height: Fit flow: Down spacing: 6 visible: false
            recovery_hint := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_MUTED}
            last_checked := Label {width: Fill height: Fit flow: Flow.Right{wrap: true} draw_text.color: mod.widgets.RINX_MUTED}
            refresh := Button {width: Fill text: #(crate::i18n::tr("Refresh status")) i18n_text: "Refresh status"}
            recover := Button {width: Fill text: #(crate::i18n::tr("My Agents")) i18n_text: "My Agents"}
        }
        allowance := Button {text: #(crate::i18n::tr("View original pool request")) i18n_text: "View original pool request" visible: false}
        next := Button {text: #(crate::i18n::tr("Next request")) i18n_text: "Next request" visible: false}
    }
}
/// What the notice shows, worked out from the room's requests and from this
/// client's own decisions (shared with the card on the message itself).
#[derive(Debug,Default,PartialEq)]
struct Display {
    visible:bool,
    /// The spinner beside the title: the Agent works, or a decision is on its way.
    waiting:bool,
    title:String,
    /// Which request this is, after an earlier one; empty hides it.
    context:String,
    /// The command, file or address the request is about; empty hides it.
    details:String,
    hint:String,
    once:bool,
    session:bool,
    deny:bool,
    next:bool,
}
#[derive(Script,ScriptHook,Widget)]
pub struct SharedPermissionNotice {
    #[deref] view:View,
    #[rust] identity:String,
    #[rust] room:String,
    #[rust] thread:String,
    #[rust] error:String,
    /// Why the last read failed, kept with its transport status to choose the way out.
    #[rust] failure:Option<PermissionFailure>,
    /// When the next automatic read is due. Failed reads back off or pause.
    #[rust] retry:PermissionRetry,
    /// The account session this room was bound under.
    #[rust] account_scope:PermissionScope,
    /// The read in flight, stopped when the notice is hidden or bound again.
    #[rust] task:Option<tokio::task::JoinHandle<()>>,
    #[rust] nonce:u64,
    /// A management read is in flight. It never blocks the buttons: a click
    /// during a read is sent at once.
    #[rust] loading:bool,
    #[rust] timer:Timer,
    #[rust] active:bool,
    #[rust] execution_thread_filter:bool,
    /// This room or thread has reported Agent work during this visit.
    #[rust] tracked:bool,
    #[rust] rows:Vec<Value>,
    #[rust] selected:usize,
    #[rust] room_allowances:RoomAllowances,
    #[rust] original_request:Option<(String,String)>,
    /// The run's row of the last read, for the review of a run whose outcome is unknown.
    #[rust] execution_source:Option<Value>,
    /// The rows of this room or thread as this notice's last read lists them.
    #[rust] listed:Vec<Value>,
    /// The rows of the newest message this client says something of, as
    /// this notice's last read lists them (`newest_message`).
    #[rust] message:Vec<Value>,
    #[rust] dismissed_unknown:std::collections::BTreeSet<(String,String)>,
    #[rust] execution_lines:Vec<ExecutionLine>,
    /// The newest message ended without a turn for some Agents and its sender
    /// is looking: what "Send again" would send.
    #[rust] resend:Option<Resend>,
    #[rust] execution_busy:bool,
    #[rust] waiting:bool,
    /// Request ids shown in this room or thread, in order, to number them.
    #[rust] seen:Vec<String>,
    /// The last request this client decided here, and how.
    #[rust] last_decision:Option<(String,String)>,
}
impl SharedPermissionNotice {
    /// Send the newest message again to the Agents that did not process it.
    /// It goes out as a new message of the same account, so it is taken in
    /// and counted like any other; the first one stays as it ended.
    fn send_again(&mut self,cx:&mut Cx,resend:Resend) {
        if !resend_offers::send(&self.room,&resend) {
            crate::shared::popup_list::enqueue_popup_notification(crate::i18n::tr("This message can no longer be sent again."),crate::shared::popup_list::PopupKind::Error,Some(5.0));
            // What the server named cannot be addressed: it never will be.
            self.render(cx);
            return;
        }
        cx.action(resend_offers::ResendOffersChanged);
        self.render(cx);
        // The new message has rows of its own: read them soon.
        if self.active {self.retry.sooner(Instant::now()+Duration::from_millis(500));self.arm_timer(cx);}
    }
    /// What "Send again" would send from here. The room's timeline does not
    /// show a reply in a thread and cannot send it again: its thread can.
    fn resend_here(&self)->Option<&Resend> {
        self.resend.as_ref().filter(|r|r.thread.is_none() || !self.thread.is_empty())
    }
    /// What the notice offers for the run whose outcome is unknown, if any.
    fn unknown_key(row:&Value)->Option<(String,String)> {
        review_of(row)?;
        Some((row["eventId"].as_str()?.to_owned(),row["agentId"].as_str()?.to_owned()))
    }
    fn review(&self)->Option<Review> {
        self.execution_source.as_ref().and_then(review_of)
    }
    /// What "Send again" offers from here now, as the card on the message
    /// would: what the newest read of the status that lists the message
    /// offers (`describe_message`), once the timeline its copy would stand in
    /// has read the copies it holds on this client.
    fn resend_offered(&self)->Option<Resend> {
        self.resend_here().and_then(|r|resend_offers::offered(&self.room,r.clone()))
    }
    /// Shows the spinner while the Agent works or a decision is on its way.
    /// The spinner updates its retained draw call without re-running the draw
    /// of the timeline that contains it.
    fn sync_animation(&mut self,cx:&mut Cx) {
        self.view.widget(cx,ids!(activity_spinner)).set_visible(cx,self.active && self.waiting);
    }
    /// This room or thread has something that depends on the status.
    fn concerned(&self)->bool {
        self.tracked || self.request_waiting()
    }
    /// A request is waiting in this room or thread: one read here, or one the
    /// account-wide list knows.
    fn request_waiting(&self)->bool {
        !self.rows.is_empty()
            || !self.identity.is_empty()
                && crate::hagency::pending_approvals::has_pending_in_scope(&self.identity,&self.room,&self.thread)
    }
    /// A failed read is shown only where something depends on it: this room or
    /// thread reported Agent work during this visit, or a request is waiting.
    /// A server without Agent management is mentioned only for a waiting request.
    fn shows_error(&self)->bool {
        !self.error.is_empty() && match self.failure.as_ref().map(PermissionFailure::recovery) {
            Some(Recovery::ManagementNotConfigured)=>self.request_waiting(),
            _=>self.concerned(),
        }
    }
    fn display(&mut self)->Display {
        use crate::hagency::pending_approvals::{self as approvals,LocalDecision};
        use crate::i18n::{format,tr};
        let shows_error=self.shows_error();
        let Some(row)=self.rows.get(self.selected) else {
            // No request: the run's state, and what was last decided here.
            let hint=match &self.last_decision {
                Some((_,decision)) if self.execution_busy && self.error.is_empty() =>
                    format("Last request: {result}. The Agent is continuing.",&[("result",tr(approvals::decided_label(decision)).to_owned())]),
                _ if self.resend.is_some() && self.resend_here().is_none() && !shows_error =>
                    tr("Open its thread to send it again.").to_owned(),
                _=>String::new(),
            };
            let hint=match self.review() {
                Some(Review::ByOwner) if !shows_error && hint.is_empty()=>tr(OWNER_REVIEWS).to_owned(),
                Some(Review::ByOwner) if !shows_error=>format!("{hint}\n{}",tr(OWNER_REVIEWS)),
                _=>hint,
            };
            return Display {
                visible:!self.execution_lines.is_empty() || shows_error,
                waiting:self.execution_busy && self.error.is_empty(),
                title:if shows_error{tr(&self.error).to_owned()}
                    else{self.execution_lines.iter().map(ExecutionLine::shown).collect::<Vec<_>>().join("\n")},
                hint,
                ..Display::default()
            };
        };
        let a=&row["approval"];
        let id=a["id"].as_str().unwrap_or_default().to_owned();
        if !self.seen.contains(&id) {self.seen.push(id.clone());}
        let number=self.seen.iter().position(|seen|*seen==id).map_or(1,|i|i+1);
        let local=approvals::local_decision(&id);
        let (asked,details)=approvals::describe_for_review(row);
        let recorded=row["decision"].as_str();
        let open=recorded.is_none() && matches!(local,LocalDecision::None|LocalDecision::Failed(..));
        let can=open && row["canDecide"]==true && row["encryptedPending"]!=true && self.error.is_empty();
        // Once answered, the title says so at once; the Agent's next request
        // then replaces it and is marked as a new one.
        let title=match (&local,recorded) {
            (LocalDecision::Sending(decision),_)=>format("Sending: {decision}…",&[("decision",tr(approvals::decision_label(decision)).to_owned())]),
            (LocalDecision::Sent(decision),_)=>tr(approvals::sent_status(decision)).to_owned(),
            (_,Some(decision))=>tr(approvals::sent_status(decision)).to_owned(),
            _=>asked,
        };
        let mut context=Vec::new();
        match self.last_decision.as_ref().filter(|(previous,_)|*previous!=id) {
            Some((_,decision))=>context.push(format("Previous request: {result}. This is a new request ({n}).",
                &[("result",tr(approvals::decided_label(decision)).to_owned()),("n",number.to_string())])),
            None if number>1=>context.push(format("Request {n}",&[("n",number.to_string())])),
            None=>{},
        }
        // When the owner decides for someone else, say who asked.
        if let Some(requester)=a["requesterMxid"].as_str() && a["deciderMxid"].as_str()!=Some(requester) {
            context.push(format("Requested by {requester}",&[("requester",requester.to_owned())]));
        }
        let hint=if shows_error {tr(&self.error).to_owned()}
            else if matches!(local,LocalDecision::Failed(..)) {tr("Could not send the decision. Try again.").to_owned()}
            else if !open {String::new()}
            else if row["encryptedPending"]==true {tr("Approval becomes available after the encrypted details arrive.").to_owned()}
            else if row["canDecide"]!=true {format("Waiting for resource owner {owner}",&[("owner",a["ownerMxid"].as_str().unwrap_or("").to_owned())])}
            else if matches!(a["request"]["method"].as_str(),Some("claude/can_use_tool"|"octos/can_use_tool"|"antigravity/can_use_tool")) {tr("Each approval covers this one tool call.").to_owned()}
            else {tr("Session approval covers this Codex session only. It ends when this run stops.").to_owned()};
        Display {
            visible:true,
            waiting:!open && !matches!(local,LocalDecision::Failed(..)),
            title,
            context:context.join("\n"),
            details,
            hint,
            once:can,
            session:can && a["request"]["sessionAllowed"]==true,
            deny:can,
            next:self.rows.len()>1,
        }
    }
    /// The way out of a failed read: when the next automatic read is due, a
    /// manual refresh, and where to go when waiting cannot fix it.
    fn render_recovery(&mut self,cx:&mut Cx) {
        use crate::i18n::{format,tr};
        let recovery=self.failure.as_ref().map(PermissionFailure::recovery);
        self.view.widget(cx,ids!(recovery)).set_visible(cx,self.shows_error());
        self.view.button(cx,ids!(refresh)).set_enabled(cx,self.active && !self.loading);
        let destination=matches!(recovery,Some(Recovery::SignIn|Recovery::Access|Recovery::Service|Recovery::Unsupported|Recovery::Manual));
        self.view.widget(cx,ids!(recover)).set_visible(cx,destination);
        self.view.button(cx,ids!(recover)).set_enabled(cx,self.active && !self.loading);
        self.view.button(cx,ids!(recover)).set_text(cx,tr(if recovery==Some(Recovery::SignIn){"Sign in again"}else{"My Agents"}));
        let hint=if self.loading {tr("Checking…").to_owned()}
            else if let Some(at)=self.retry.next {
                let seconds=at.saturating_duration_since(Instant::now()).as_secs_f64().ceil().max(1.0);
                format("Automatic status retry after {seconds} seconds.",&[("seconds",seconds.to_string())])
            }
            else {tr("Automatic retries are paused. Refresh status after addressing the problem.").to_owned()};
        self.view.label(cx,ids!(recovery_hint)).set_text(cx,&hint);
        let checked=self.retry.last_success.map(|at|chrono::DateTime::<chrono::Utc>::from(at).format("%Y-%m-%d %H:%M:%S").to_string());
        self.view.widget(cx,ids!(last_checked)).set_visible(cx,checked.is_some());
        if let Some(checked)=checked {
            self.view.label(cx,ids!(last_checked)).set_text(cx,&std::format!("{}: {}",tr("Last checked (UTC)"),checked));
        }
    }
    /// Look up the room names of the Agents the lines are about. A name not
    /// yet known is asked for, and the next render has it.
    fn name_agents(&mut self,cx:&mut Cx) {
        use crate::profile::user_profile_cache::get_user_display_name_for_room;
        let Ok(room)=matrix_sdk::ruma::OwnedRoomId::try_from(self.room.as_str()) else {return};
        for line in &mut self.execution_lines {
            let Some(Ok(agent))=line.agent.as_deref().map(matrix_sdk::ruma::OwnedUserId::try_from) else {continue};
            if let Some(name)=get_user_display_name_for_room(cx,agent,Some(&room),true).into_option().filter(|n|!n.trim().is_empty()) {
                line.name=Some(name);
            }
        }
        self.room_allowances.name(|agent| {
            let agent=matrix_sdk::ruma::OwnedUserId::try_from(agent).ok()?;
            get_user_display_name_for_room(cx,agent,Some(&room),true).into_option()
        });
    }
    fn render(&mut self,cx:&mut Cx) {
        self.name_agents(cx);
        let shown=self.display();
        self.waiting=shown.waiting;
        self.sync_animation(cx);
        self.render_recovery(cx);
        let dismiss=self.rows.is_empty() && !self.shows_error() && self.execution_source.as_ref().and_then(Self::unknown_key).is_some();
        self.view.widget(cx,ids!(dismiss_unknown)).set_visible(cx,dismiss);
        let review=self.review()==Some(Review::Offered);
        self.view.widget(cx,ids!(review_actions)).set_visible(cx,review || dismiss);
        self.view.widget(cx,ids!(execution_review)).set_visible(cx,review);
        self.view.button(cx,ids!(execution_review)).set_enabled(cx,self.active && !self.loading);
        // Offered with the run's state only: a waiting request or a failed
        // read has the notice, and the state it would act on is not shown.
        let resend=self.resend_offered().is_some() && self.rows.is_empty() && !self.shows_error();
        self.view.widget(cx,ids!(execution_resend)).set_visible(cx,resend);
        self.view.button(cx,ids!(execution_resend)).set_enabled(cx,self.active);
        let notices=&self.room_allowances;
        let has_page=notices.next.is_some() || !notices.cursor.is_empty();
        self.view.set_visible(cx,shown.visible || !notices.text.is_empty() || has_page);
        self.view.label(cx,ids!(room_allowances)).set_text(cx,&notices.text);
        self.view.widget(cx,ids!(room_allowances)).set_visible(cx,!notices.text.is_empty());
        self.view.widget(cx,ids!(allowance_page)).set_visible(cx,has_page);
        self.view.label(cx,ids!(title)).set_text(cx,&shown.title);
        for (id,text) in [(ids!(context),&shown.context),(ids!(details),&shown.details),(ids!(hint),&shown.hint)] {
            self.view.label(cx,id).set_text(cx,text);
            self.view.widget(cx,id).set_visible(cx,!text.is_empty());
        }
        self.view.widget(cx,ids!(request_details)).set_visible(cx,!shown.details.is_empty());
        // Buttons that cannot be used are hidden, not merely disabled: the two
        // look alike here.
        for (id,offered) in [(ids!(once),shown.once),(ids!(session),shown.session),(ids!(deny),shown.deny)] {
            let button=self.view.button(cx,id);
            if offered && !self.view.widget(cx,id).visible() {button.reset_hover(cx);}
            button.set_visible(cx,offered);
            button.set_enabled(cx,offered);
        }
        self.view.widget(cx,ids!(actions)).set_visible(cx,shown.once || shown.session || shown.deny);
        self.view.widget(cx,ids!(allowance)).set_visible(cx,self.original_request.is_some() && self.rows.is_empty() && self.error.is_empty());
        self.view.widget(cx,ids!(next)).set_visible(cx,shown.next);
        self.view.redraw(cx);
    }
    /// Take in one read of the room's requests and the run's state. `stopped`
    /// says whether a message's run card shows its run stopped.
    fn read_status(&mut self,value:&Value,stopped:impl Fn(&str)->bool) {
        self.error.clear();
        self.failure=None;
        if self.active {self.room_allowances.receive(value);}
        self.execution_thread_filter = value["executionThreadFilter"] == true;
        self.listed=scope_rows(value,&self.room,&self.thread);
        self.describe_message(stopped);
        self.rows=value["approvals"].as_array().cloned().unwrap_or_default().into_iter().filter(|r|r["approval"]["roomId"]==self.room && (self.thread.is_empty() || r["approval"]["threadRoot"]==self.thread)).take(16).collect();
        self.tracked |= !self.rows.is_empty() || !self.room_allowances.text.is_empty();
        if self.selected>=self.rows.len(){self.selected=0;}
    }
    /// What the notice says of the newest message and offers for it, from the
    /// newest read of the status that lists it: this notice's own read, or a
    /// newer one of the room or of one of its threads, which the card on the
    /// message reads too. Its lines, the hint and "Send again" so come from
    /// one read. A server that does not describe each Agent is read from this
    /// notice's own read. Which message is the newest, and what is said of
    /// it, follow how this client's timelines read the messages whose
    /// addressing the server does not know (`addressing::shown`), as the card
    /// on the message does.
    fn describe_message(&mut self,stopped:impl Fn(&str)->bool) {
        self.message=newest_message(&self.listed,&self.room);
        // A message's rows for Agents it is not for are no work of this
        // room's.
        self.tracked |= !self.message.is_empty();
        let newer=self.message.first().filter(|row|per_agent(row)).and_then(|row|row["eventId"].as_str())
            .and_then(|event|resend_offers::newest_rows(&self.room,event))
            .map(|rows|addressing::shown(&self.room,&rows.iter().collect::<Vec<_>>()));
        let rows:Vec<&Value>=newer.as_ref().unwrap_or(&self.message).iter().collect();
        // The review is of the run whose outcome is unknown, and the request
        // for allowance of the Agent that lacks it, whichever Agent's it is.
        self.original_request=rows.iter().find_map(|r|pool_request(r));
        let visible_rows:Vec<_>=rows.iter().copied().filter(|r| !Self::unknown_key(r).is_some_and(|key|self.dismissed_unknown.contains(&key))).collect();
        self.execution_source=visible_rows.iter().find(|r|matches!(r["state"].as_str(),Some("unknown"|"reply_unknown")))
            .or(visible_rows.first()).map(|r|(*r).clone());
        self.execution_busy=busy(&rows);
        // The run the last decision belonged to has ended: a later run must
        // not show it as its own last or previous request.
        if !self.execution_busy {self.last_decision=None;}
        let mut lines=lines_of(&visible_rows,&stopped);
        // A name found earlier stays until the next look-up replaces it.
        for line in &mut lines {
            line.name=self.execution_lines.iter().find(|old|old.agent.is_some() && old.agent==line.agent).and_then(|old|old.name.clone());
        }
        self.execution_lines=lines;
        self.resend=resend_offers::of_message(&rows).and_then(|r|resend_offers::unsent(&self.room,r));
    }
    /// A read failed: what depended on a fresh answer is forgotten, the reason
    /// is kept. Whether it is shown is decided by `shows_error`.
    fn read_failed(&mut self,error:PermissionFailure) {
        self.room_allowances=RoomAllowances::default();
        self.execution_thread_filter=false;
        self.error=error.message().into();
        self.failure=Some(error);
    }
    /// Start the timer for the next automatic read, if one is due.
    fn arm_timer(&mut self,cx:&mut Cx) {
        cx.stop_timer(self.timer);
        self.timer=Timer::default();
        if self.active && let Some(at)=self.retry.next {
            self.timer=cx.start_timeout(at.saturating_duration_since(Instant::now()).as_secs_f64().max(0.05));
        }
    }
    fn failed(&mut self,cx:&mut Cx,error:PermissionFailure) {
        self.loading=false;
        self.retry.failed(error.recovery(),Instant::now(),rand::random::<f64>());
        self.read_failed(error);
        self.render(cx);
        self.arm_timer(cx);
    }
    /// Stop the timer and the read in flight. A read that was cut off is due
    /// again at once; its late answer is dropped.
    fn interrupt(&mut self,cx:&mut Cx) {
        cx.stop_timer(self.timer);
        self.timer=Timer::default();
        self.nonce=self.nonce.wrapping_add(1);
        if let Some(task)=self.task.take(){task.abort();}
        if self.loading{self.retry.interrupted(Instant::now());}
        self.loading=false;
    }

    /// Read the room's requests and the run's state again. An automatic read
    /// waits until it is due; `manual` (a button) reads now.
    fn poll(&mut self,cx:&mut Cx,manual:bool) {
        if self.loading || !self.active || self.room.is_empty() || !self.account_scope.is_current(){return;}
        if !manual && !self.retry.due(Instant::now()) {
            if self.timer.is_empty(){self.arm_timer(cx);}
            return;
        }
        let service=match Service::for_current() {
            Ok(service)=>service,
            Err(code)=>{
                // Nothing here depends on the service yet: wait for it without
                // a warning and read once it is there.
                if !manual && !self.concerned(){return;}
                let error=if crate::sliding_sync::token_expired(){PermissionFailure::from("matrix_authorization_required")}else{code.into()};
                self.failed(cx,error);
                return;
            },
        };
        cx.stop_timer(self.timer);
        self.timer=Timer::default();
        self.identity=service.identity();
        self.loading=true;
        self.retry.begin();
        self.nonce=self.nonce.wrapping_add(1);
        // The recovery rows say that a check is running.
        if manual || self.shows_error(){self.render(cx);}
        let identity=self.identity.clone();let room=self.room.clone();let thread=self.thread.clone();let nonce=self.nonce;
        let scope=self.account_scope;
        let room_allowance_after=self.room_allowances.request();
        let execution_thread = (self.execution_thread_filter && !thread.is_empty()).then(|| thread.clone());
        self.task=Some(crate::account_session::spawn(async move {
            let value=tokio::time::timeout(Duration::from_secs(30),
                service.read_shared_approvals(Some(room.clone()),execution_thread,room_allowance_after,manual))
                .await.unwrap_or_else(|_|Err(PermissionFailure::from("permission_query_timeout")));
            Cx::post_action(PermissionResult{scope,identity,room,thread,nonce,value});
        }));
    }
    /// Take in the answer of the read in flight. An answer for another account
    /// session, room, thread or read is dropped.
    fn accept_result(&mut self,cx:&mut Cx,done:&PermissionResult) {
        if !self.active || !self.loading || !self.account_scope.is_current() || done.scope!=self.account_scope
            || done.identity!=self.identity || done.room!=self.room || done.thread!=self.thread || done.nonce!=self.nonce {return;}
        self.task.take();
        self.loading=false;
        match &done.value {
            // A missing or malformed list is not a fresh empty one.
            Ok(value) if value["approvals"].is_array()=>{
                self.retry.success(Instant::now());
                // The cards on the messages offer each message that can be
                // sent again, and the notice says what the newest read that
                // lists its message says: this read is kept first.
                let changed=resend_offers::merge_read(&self.identity,&self.room,&self.thread,value);
                let room=self.room.clone();
                self.read_status(value,|event|crate::hagency::run_controls::stopped(&room,event));
                if changed {cx.action(resend_offers::ResendOffersChanged);}
                if self.thread.is_empty() {resend_offers::read_own_scopes(&self.room);}
                // The cards on the messages read the same requests.
                if crate::hagency::pending_approvals::merge_room(&self.identity,&self.room,value,self.active){
                    cx.action(crate::hagency::pending_approvals::PendingApprovalsChanged);
                }
                self.render(cx);
                self.arm_timer(cx);
            },
            Ok(_)=>self.failed(cx,"invalid_permission_status".into()),
            Err(error)=>self.failed(cx,error.clone()),
        }
    }
    fn set_active_state(&mut self,cx:&mut Cx,active:bool) {
        if self.active!=active {
            self.active=active;
            if !active {self.interrupt(cx);}
            else if self.retry.due(Instant::now()) {self.poll(cx,false);}
            else {self.arm_timer(cx);}
            self.sync_animation(cx);
        }
        if !active {self.room_allowances=RoomAllowances::default();self.render(cx);}
    }
    /// What some message offers changed. When the card on the message sent
    /// this notice's message again, this offer is gone too; when a newer read
    /// of a thread says something else of the message, so does the notice;
    /// when a timeline has read its copies, the offer may show.
    fn offers_changed(&mut self,cx:&mut Cx) {
        let room=self.room.clone();
        self.describe_message(|event|crate::hagency::run_controls::stopped(&room,event));
        self.render(cx);
    }
    /// Send the decision for the request on screen, through the same store as
    /// the card on the message, so both show it.
    fn decide(&mut self,cx:&mut Cx,decision:&str) {
        if !self.active || !self.error.is_empty() {return;}
        let Some(row)=self.rows.get(self.selected) else {return};
        let id=row["approval"]["id"].as_str().unwrap_or_default().to_owned();
        if crate::hagency::pending_approvals::decide(row,decision) {
            self.last_decision=Some((id,decision.to_owned()));
            cx.action(crate::hagency::pending_approvals::PendingApprovalsChanged);
            self.render(cx);
        }
    }
}
impl Drop for SharedPermissionNotice {
    fn drop(&mut self) {
        if let Some(task)=self.task.take(){task.abort();}
    }
}
impl Widget for SharedPermissionNotice {
    fn handle_event(&mut self,cx:&mut Cx,event:&Event,scope:&mut Scope) {
        use crate::hagency::pending_approvals::{PendingApprovalDecided,PendingApprovalsChanged};
        if !self.account_scope.is_current(){self.interrupt(cx);self.execution_busy=false;self.waiting=false;self.sync_animation(cx);self.room_allowances=RoomAllowances::default();self.view.set_visible(cx,false);self.rows.clear();return;}
        if self.timer.is_event(event).is_some(){self.timer=Timer::default();self.poll(cx,false);}
        if let Event::Actions(actions)=event {
            for action in actions {
                if let Some(done)=action.downcast_ref::<PermissionResult>() {self.accept_result(cx,done);}
                // A decision from either card: show its outcome now, and read
                // again soon for the Agent's next request.
                if let Some(decided)=action.downcast_ref::<PendingApprovalDecided>()
                    && (self.rows.iter().any(|r|r["approval"]["id"]==decided.id.as_str()) || self.last_decision.as_ref().is_some_and(|(id,_)|*id==decided.id)) {
                    self.render(cx);
                    // A failed read keeps its own schedule.
                    if self.active && !self.loading {self.retry.sooner(Instant::now()+Duration::from_millis(500));self.arm_timer(cx);}
                }
                if action.downcast_ref::<PendingApprovalsChanged>().is_some(){self.render(cx);}
                if action.downcast_ref::<resend_offers::ResendOffersChanged>().is_some(){
                    self.offers_changed(cx);
                    // A timeline here may have read a message for an Agent
                    // that the room's read leaves out: its own scope is read.
                    if self.active && self.thread.is_empty() {resend_offers::read_own_scopes(&self.room);}
                }
                // Nothing went out: read again whether the message can still be sent again.
                if let Some(failed)=action.downcast_ref::<crate::sliding_sync::SendAgainFailed>()
                    && failed.room_id.as_str()==self.room && self.active && !self.loading {
                    self.retry.sooner(Instant::now());self.arm_timer(cx);
                }
            }
            for (id,decision) in [(ids!(once),"approve_once"),(ids!(session),"approve_session"),(ids!(deny),"deny")] {
                if self.view.button(cx,id).clicked(actions){self.decide(cx,decision);}
            }
            if self.view.button(cx,ids!(refresh)).clicked(actions){self.poll(cx,true);}
            if self.view.button(cx,ids!(dismiss_unknown)).clicked(actions) && self.rows.is_empty() && !self.shows_error() {
                if let Some(key)=self.execution_source.as_ref().and_then(Self::unknown_key) {
                    self.dismissed_unknown.insert(key);
                    self.offers_changed(cx);
                }
            }
            if self.view.button(cx,ids!(execution_review)).clicked(actions) && !self.loading
                && self.review()==Some(Review::Offered)
                && let Some(row)=self.execution_source.as_ref() {
                open_review(cx,&self.room,row);
            }
            if self.view.button(cx,ids!(execution_resend)).clicked(actions) && self.active && self.rows.is_empty() && !self.shows_error()
                && let Some(resend)=self.resend_offered() {
                self.resend=None;
                self.send_again(cx,resend);
            }
            if self.view.button(cx,ids!(recover)).clicked(actions) && !self.loading {
                match self.failure.as_ref().map(PermissionFailure::recovery) {
                    Some(Recovery::SignIn)=>cx.action(crate::accounts::AccountAction::Reauthenticate),
                    Some(Recovery::Access|Recovery::Service|Recovery::Unsupported|Recovery::Manual)=>cx.action(crate::hagency::ui::HagencyAction::OpenAgents),
                    _=>{},
                }
            }
            if self.view.button(cx,ids!(allowance_page)).clicked(actions) && self.active && !self.loading {
                self.room_allowances.turn_page();self.render(cx);self.poll(cx,true);
            }
            if self.view.button(cx,ids!(allowance)).clicked(actions) && self.active && self.error.is_empty() && self.rows.is_empty()
                && let Some((request_id,role))=&self.original_request
                && let Some(account)=crate::sliding_sync::current_user_id() {
                cx.action(crate::miniapps::MiniAppsAction::ReviewPoolRequest {
                    owner:account.to_string(), request_id:request_id.clone(), role:role.clone(),
                });
            }
            if self.view.button(cx,ids!(next)).clicked(actions) && !self.rows.is_empty(){self.selected=(self.selected+1)%self.rows.len();self.render(cx);}
        }
        self.view.handle_event(cx,event,scope);
    }
    fn draw_walk(&mut self,cx:&mut Cx2d,scope:&mut Scope,walk:Walk)->DrawStep{self.view.draw_walk(cx,scope,walk)}
}
impl SharedPermissionNoticeRef {
    pub fn set_active(&self,cx:&mut Cx,active:bool){if let Some(mut this)=self.borrow_mut(){this.set_active_state(cx,active);}}
    pub fn set_room(&self,cx:&mut Cx,room:&str,thread:&str){
        let Some(mut this)=self.borrow_mut()else{return};
        let account=PermissionScope::capture();
        if this.account_scope!=account || this.room!=room || this.thread!=thread {
            this.interrupt(cx);this.execution_busy=false;this.waiting=false;this.sync_animation(cx);this.room_allowances=RoomAllowances::default();this.original_request=None;this.execution_source=None;this.execution_thread_filter=false;this.tracked=false;this.identity.clear();this.account_scope=account;this.room=room.into();this.thread=thread.into();this.error.clear();this.failure=None;this.retry=PermissionRetry::default();this.dismissed_unknown.clear();this.execution_lines.clear();this.listed.clear();this.message.clear();this.resend=None;this.rows.clear();this.selected=0;this.seen.clear();this.last_decision=None;this.active=true;this.view.set_visible(cx,false);this.poll(cx,false);
        }else if this.active && !this.loading {this.poll(cx,false);}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn permission_read_failures_follow_work_in_the_selected_room() {
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        n.room="!room".into();
        n.read_status(&json!({"executions":[{"roomId":"!other","state":"started"}]}), |_|false);
        n.read_failed("permission_query_timeout".into());
        assert!(!n.display().visible);
        n.read_status(&json!({"executions":[{"roomId":"!room","state":"started"}]}), |_|false);
        n.read_failed("permission_query_timeout".into());
        assert!(!n.error.is_empty() && n.display().visible);
        n.read_status(&json!({"approvals":[]}), |_|false);
        assert!(n.error.is_empty());
    }

    #[test]
    fn room_allowance_updates_are_optional_scoped_and_replaced_on_refresh() {
        let mut state=super::RoomAllowances::default();
        assert!(state.request().is_none());
        state.receive(&serde_json::json!({"roomAllowanceSupported":true}));
        assert_eq!(state.request().as_deref(),Some(""));
        state.receive(&serde_json::json!({"roomAllowanceSupported":true,"roomAllowancePage":{
            "items":[{"agentMxid":"@agent:example","state":"exhausted"}],"next":"next_page"}}));
        assert!(state.text.contains("@agent:example"));
        // Once the room knows the Agent's name, the line shows it instead of its Matrix ID.
        state.name(|agent| (agent=="@agent:example").then(|| "QA Codex".to_owned()));
        assert_eq!(state.text,"QA Codex: allowance used up.");
        state.name(|_| Some(" ".into()));
        assert_eq!(state.text,"@agent:example: allowance used up.");
        assert!(state.request().is_none());
        state.turn_page();
        assert_eq!(state.request().as_deref(),Some("next_page"));
        state.receive(&serde_json::json!({"roomAllowanceSupported":true,"roomAllowancePage":{"items":[],"next":null}}));
        assert!(state.text.is_empty() && state.cursor.is_empty());
        state.receive(&serde_json::json!({}));
        assert!(!state.supported && state.next.is_none());
    }
    #[test]
    fn original_pool_request_requires_a_current_block_and_a_known_role() {
        let mut row = serde_json::json!({"reason":"budget_blocked","resourceRecovery":{"requestId":"request_1","role":"manager"}});
        assert_eq!(super::pool_request(&row), Some(("request_1".into(), "manager".into())));
        row["resourceRecovery"]["role"] = "admin".into();
        assert!(super::pool_request(&row).is_none());
        row["resourceRecovery"]["role"] = "owner".into();
        row["reason"] = serde_json::Value::Null;
        assert!(super::pool_request(&row).is_none());
    }

    use super::*;
    use serde_json::json;
    #[test]
    fn shared_protocol_blocked_notice_keeps_the_original_message_and_stops_activity() {
        for (reason, explanation) in [
            ("owner_daemon_update_required", "update Hagency and start its service"),
            ("owner_daemon_unavailable", "service to reconnect"),
        ] {
            let value = json!({"executions":[
                {"roomId":"!other","threadRoot":"$thread","state":"started"},
                {"roomId":"!room","threadRoot":"$thread","eventId":"$original","state":"blocked","reason":reason}
            ]});
            let notice = execution_notice(&value, "!room", "$thread", |_| false).unwrap();
            assert!(notice.starts_with("Message has not started."));
            assert!(notice.contains(explanation));
            assert!(!notice.contains("Send the message again"));
            assert!(!execution_busy(&value, "!room", "$thread"));
            assert!(execution_notice(&value, "!room", "$unrelated", |_| false).is_none());
            assert!(!execution_busy(&value, "!room", "$unrelated"));
        }
        // The same retained event can become eligible when its daemon returns.
        let current = json!({"executions":[{"roomId":"!room","threadRoot":"$thread","eventId":"$original","state":"pending","reason":null}]});
        assert_eq!(execution_notice(&current, "!room", "$thread", |_| false), Some("Message queued; waiting for Agent."));
        assert!(execution_busy(&current, "!room", "$thread"));
    }

    #[test]
    fn shared_execution_notice_tracks_latest_message_and_exact_room_thread() {
        let v=json!({"executions":[
            {"roomId":"!room","threadRoot":"$new","state":"blocked","reason":"budget_blocked"},
            {"roomId":"!room","threadRoot":"$old","state":"unknown"},
            {"roomId":"!room","threadRoot":"$done","state":"replied"}
        ]});
        let never=|_:&str|false;
        assert!(execution_notice(&v,"!room","",never).unwrap().contains("unsettled calls"));
        assert!(execution_notice(&v,"!room","$old",never).unwrap().contains("unknown"));
        assert!(execution_notice(&v,"!room","$done",never).is_none());
        assert!(execution_notice(&v,"!room","$foreign",never).is_none());
        assert!(execution_notice(&v,"!foreign","",never).is_none());
        for (state, expected) in [("usage_unresolved","previous call"),("exhausted","used")] {
            let v=json!({"executions":[{"roomId":"!room","state":"blocked","reason":"budget_blocked","budgetState":state}]});
            assert!(execution_notice(&v,"!room","",never).unwrap().contains(expected));
            assert!(!execution_busy(&v,"!room",""));
        }
        // A block on usage that the server ended says so, and why a copy would
        // not run now, without promising a period an Agent with an applied
        // budget does not have; once offered, it reads as unprocessed.
        let ended=json!({"executions":[{"roomId":"!room","state":"blocked","reason":"usage_unrepresentable","endReason":"usage_unrepresentable"}]});
        let notice=execution_notice(&ended,"!room","",never).unwrap();
        assert!(notice.contains("ended without a turn") && notice.contains("the same way") && !notice.contains("period"), "{notice}");
        assert!(!execution_busy(&ended,"!room",""));
        let offered=json!({"executions":[{"roomId":"!room","state":"blocked","reason":"usage_unrepresentable","endReason":"usage_unrepresentable","canSendAgain":true}]});
        assert_eq!(execution_notice(&offered,"!room","",never),Some(UNPROCESSED));
        // One that still waits (no end: an older server) says it cannot start
        // and when it ends at the latest, never that it ended.
        let waiting=json!({"executions":[{"roomId":"!room","state":"blocked","reason":"usage_unrepresentable"}]});
        let notice=execution_notice(&waiting,"!room","",never).unwrap();
        assert!(notice.contains("cannot start") && notice.contains("at most a day") && !notice.contains("ended"), "{notice}");
        assert!(!execution_busy(&waiting,"!room",""));
    }

    /// The Agent records a stopped run as failed. When the run card for that
    /// message shows it stopped, the person who sent it reads that, not a failure.
    #[test]
    fn a_stopped_run_reads_as_stopped_not_failed() {
        let v=json!({"executions":[{"roomId":"!room","threadRoot":"$thread","eventId":"$message","state":"failed"}]});
        assert_eq!(execution_notice(&v,"!room","$thread",|event|event=="$message"),Some("Run stopped."));
        assert_eq!(execution_notice(&v,"!room","$thread",|event|event=="$other"),Some("Agent run failed."));
        // Without its message, a row cannot be matched to a run card.
        let v=json!({"executions":[{"roomId":"!room","threadRoot":"$thread","state":"failed"}]});
        assert_eq!(execution_notice(&v,"!room","$thread",|_|true),Some("Agent run failed."));
        // Other states keep their own text.
        let v=json!({"executions":[{"roomId":"!room","eventId":"$message","state":"unknown"}]});
        assert!(execution_notice(&v,"!room","",|_|true).unwrap().contains("unknown"));
    }

    /// A run whose card says it is stopping when the status says it failed
    /// was stopped, as its card shows it then: the notice, which reads the
    /// run cards (`run_controls::stopped`), says so too. One whose card says
    /// it goes on failed.
    #[test]
    fn a_run_that_failed_while_its_card_says_it_is_stopping_reads_as_stopped() {
        use ::hagency::agent_run_controls::State;
        let room="!stopping-notice:x";
        let _cards=crate::hagency::run_controls::test_cards(&[(room,"$stopping",State::Stopping),(room,"$running",State::Running)]);
        let stopped=|event:&str|crate::hagency::run_controls::stopped(room,event);
        for (event,text) in [("$stopping","Run stopped."),("$running","Agent run failed.")] {
            let v=json!({"executions":[{"roomId":room,"eventId":event,"state":"failed"}]});
            assert_eq!(execution_notice(&v,room,"",stopped),Some(text),"{event}");
        }
    }

    /// The last decision belongs to its run. Once that run ends, a later run
    /// shows neither its "last request" hint nor "previous request" context.
    #[test]
    fn the_last_decision_is_forgotten_when_its_run_ends() {
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        (n.active,n.room)=(true,"!room".into());
        let working=json!({"executions":[{"roomId":"!room","state":"started"}],"approvals":[]});
        n.read_status(&working,|_|false);
        n.last_decision=Some(("sap_1".into(),"approve_once".into()));
        n.read_status(&working,|_|false);
        assert_eq!(n.display().hint,"Last request: Approved once. The Agent is continuing.");
        n.read_status(&json!({"executions":[{"roomId":"!room","state":"replied"}],"approvals":[]}),|_|false);
        assert!(n.last_decision.is_none());
        n.read_status(&working,|_|false);
        let next=n.display();
        assert_eq!(next.title,"Agent is working…");
        assert!(next.hint.is_empty(),"a new run shows no earlier decision: {}",next.hint);
    }

    #[test]
    fn shared_activity_animation_stops_on_terminal_permission_and_scope_changes() {
        for state in ["pending","queued","bound","started","reply_pending"] {
            let v=json!({"executions":[{"roomId":"!room","threadRoot":"$thread","state":state}]});
            assert!(execution_busy(&v,"!room","$thread"));
            assert!(!execution_busy(&v,"!room","$other"));
            assert!(!execution_busy(&v,"!other",""));
        }
        for state in ["unknown","failed","blocked","paused","expired","cancelled","replied","reply_unknown"] {
            let v=json!({"executions":[{"roomId":"!room","threadRoot":"$thread","state":state}]});
            assert!(!execution_busy(&v,"!room","$thread"));
        }
        assert!(!execution_busy(&json!({"executions":[{"roomId":"!room","state":"pending","reason":"budget_blocked"}]}),"!room",""));
        // Latest delivered reply must not resurrect an older interrupted run.
        assert!(!execution_busy(&json!({"executions":[{"roomId":"!room","state":"replied"},{"roomId":"!room","state":"started"}]}),"!room",""));
    }

    #[test]
    fn unknown_guidance_requires_original_record_review_instead_of_resending() {
        let value=json!({"executions":[{"roomId":"!original:test","eventId":"$original","agentId":"original-agent","state":"unknown"}]});
        let text=execution_notice(&value,"!original:test","",|_|false).unwrap();
        assert!(text.contains("External actions or charges may already exist"));
        assert!(text.contains("original message and task records"));assert!(!text.contains("Send the message again"));
        assert!(!execution_busy(&value,"!original:test",""));
    }

    #[test]
    fn the_review_of_original_records_is_offered_to_who_can_read_them_and_a_line_tells_anyone_else() {
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        (n.active,n.room)=(true,"!review:x".into());
        let read=|n:&mut SharedPermissionNotice,cx:&mut Cx,state:&str,can:Option<bool>|{
            let mut row=json!({"roomId":"!review:x","eventId":"$review","threadRoot":"$review","agentId":"agent-a","agentMxid":"@a:x","state":state});
            if let Some(can)=can {row["viewerCanReview"]=json!(can);}
            n.read_status(&json!({"executions":[row]}),|_|false);
            n.render(cx);
        };
        for state in ["unknown","reply_unknown"] {
            // The Agent's manager, or the administrator of its project or pool.
            read(&mut *n,&mut cx,state,Some(true));
            assert!(n.view.widget(&mut cx,ids!(execution_review)).visible(),"{state}");
            assert!(n.display().hint.is_empty(),"{state}");
            // Anyone else: the review would list nothing for them.
            read(&mut *n,&mut cx,state,Some(false));
            assert!(!n.view.widget(&mut cx,ids!(execution_review)).visible(),"{state}");
            assert_eq!(n.display().hint,"The Agent's manager, or the administrator of its project or pool, can review the original task records.","{state}");
            assert!(n.view.widget(&mut cx,ids!(hint)).visible(),"{state}");
            // A server that does not say: the button, as before.
            read(&mut *n,&mut cx,state,None);
            assert!(n.view.widget(&mut cx,ids!(execution_review)).visible(),"{state}");
            assert!(n.display().hint.is_empty(),"{state}");
        }
        n.dismissed_unknown.insert(("$review".into(),"agent-a".into()));
        read(&mut *n,&mut cx,"unknown",Some(true));
        assert!(!n.display().visible);
        assert!(!n.view.widget(&mut cx,ids!(execution_review)).visible());
        // A run whose outcome is known has neither.
        read(&mut *n,&mut cx,"failed",Some(false));
        assert!(!n.view.widget(&mut cx,ids!(execution_review)).visible());
        assert!(n.display().hint.is_empty());
        assert_ne!(crate::i18n::text_for(crate::i18n::Language::Chinese,OWNER_REVIEWS),OWNER_REVIEWS);
    }

    /// How many timers `f` starts: `Cx` hands out timer ids in sequence.
    pub(super) fn timers_started(cx:&mut Cx,f:impl FnOnce(&mut Cx))->u64 {
        let probe=|cx:&mut Cx|{let t=cx.start_timeout(60.0);cx.stop_timer(t);t.0};
        let before=probe(cx);f(cx);probe(cx)-before-1
    }

    fn notice(cx:&mut Cx)->SharedPermissionNoticeRef {
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors=Some(Vec::new());
            let value=script_eval!(vm,{mod.widgets.SharedPermissionNotice {}});
            let widget=WidgetRef::script_from_value(vm,value);
            widget.register_as_ui_root(vm);
            assert!(vm.take_errors().is_empty());
            widget.as_shared_permission_notice()
        })
    }

    /// A row as a server that describes each Agent writes it.
    fn row(event:&str,agent:&str,state:&str,reason:Option<&str>,again:bool)->Value {
        json!({"roomId":"!room:x","eventId":event,"threadRoot":event,"agentMxid":agent,"agentId":agent,"state":state,"reason":reason,"canSendAgain":again})
    }
    /// Take in `value` as a read of the notice's room or thread is taken in:
    /// by the store of what the room's reads say, which the cards on the
    /// messages read too, and by the notice. Its callers take `test_turn`.
    fn take_in(n:&mut SharedPermissionNotice,value:&Value) {
        resend_offers::merge_read(resend_offers::TEST_READER,&n.room,&n.thread,value);
        n.read_status(value,|_|false);
    }
    /// The same row as a server before that writes it.
    fn old_row(event:&str,state:&str,reason:Option<&str>)->Value {
        json!({"roomId":"!room:x","eventId":event,"threadRoot":event,"agentId":"agt_1","state":state,"reason":reason})
    }
    #[test]
    fn a_message_to_two_agents_says_which_one_did_not_process_it() {
        let value=json!({"executions":[
            row("$two","@first:x","cancelled",Some("never_started"),true),
            row("$two","@second:x","replied",None,false),
            row("$older","@second:x","cancelled",Some("never_started"),true),
        ]});
        let lines=execution_lines(&value,"!room:x","",|_|false);
        // The Agent that answered has nothing to say; the older message is not this one.
        assert_eq!(lines,vec![ExecutionLine{agent:Some("@first:x".into()),name:None,text:UNPROCESSED}]);
        assert!(lines[0].shown().starts_with("@first:x did not process this message."));
        assert!(!execution_busy(&value,"!room:x",""));
        assert_eq!(execution_resend(&value,"!room:x",""),
            Some(Resend{event:"$two".into(),thread:None,agents:vec!["@first:x".into()]}));
        // A name found for the room replaces the Matrix ID.
        let named=ExecutionLine{name:Some("First".into()),..lines[0].clone()};
        assert!(named.shown().starts_with("First did not process this message."));
    }
    #[test]
    fn a_message_is_busy_while_any_of_its_agents_works_and_each_line_is_named() {
        let value=json!({"executions":[
            row("$two","@first:x","cancelled",Some("never_started"),true),
            row("$two","@second:x","started",None,false),
        ]});
        assert!(execution_busy(&value,"!room:x",""));
        let shown=execution_lines(&value,"!room:x","",|_|false).iter().map(ExecutionLine::shown).collect::<Vec<_>>();
        assert_eq!(shown.len(),2);
        assert!(shown[0].starts_with("@first:x did not process this message."));
        assert_eq!(shown[1],"@second:x: Agent is working…");
        // The one that did not process it can be asked again while the other works.
        assert_eq!(execution_resend(&value,"!room:x","").unwrap().agents,vec!["@first:x".to_owned()]);
    }
    #[test]
    fn send_again_is_offered_where_the_server_says_so_and_names_the_agent() {
        let offered=|r:Value|execution_resend(&json!({"executions":[r]}),"!room:x","");
        // The server decides: the same state is offered to its sender and not
        // to the resource's owner, and not while the Agent is stopped.
        for (state,reason) in [("cancelled",Some("never_started")),("expired",None),("blocked",Some("head_changed"))] {
            assert!(offered(row("$e","@a:x",state,reason,true)).is_some(),"{state} {reason:?}");
            assert!(offered(row("$e","@a:x",state,reason,false)).is_none(),"{state} {reason:?}: not offered");
        }
        // Nothing is worked out here from a state alone.
        for (state,reason) in [("cancelled",None),("cancelled",Some("explicit_stop")),("unknown",None),("failed",None),("blocked",None)] {
            assert!(offered(row("$e","@a:x",state,reason,false)).is_none(),"{state} {reason:?}");
        }
        // A message that arrived while the Agent was stopped says so while
        // that is all there is to say, and is offered once the Agent runs.
        let line=|r:Value|execution_lines(&json!({"executions":[r]}),"!room:x","",|_|false).remove(0);
        assert_eq!(line(row("$e","@a:x","paused",Some("paused_at_receipt"),false)).text,"Agent is paused.");
        let resumed=row("$e","@a:x","paused",Some("paused_at_receipt"),true);
        assert_eq!(line(resumed.clone()),ExecutionLine{agent:Some("@a:x".into()),name:None,text:UNPROCESSED});
        assert!(offered(resumed).is_some());
        // Whatever reason a start failed for good with, an offer names the Agent.
        assert_eq!(line(row("$e","@a:x","blocked",Some("retry_exhausted"),true)).text,UNPROCESSED);
        // Without an Agent to address there is nothing to send.
        let mut unnamed=row("$e","@a:x","expired",None,true);
        unnamed["agentMxid"]=Value::Null;
        assert!(offered(unnamed).is_none());
        // A message of a thread goes back to its thread.
        let mut threaded=row("$reply","@a:x","expired",None,true);
        threaded["threadRoot"]=json!("$root");
        assert_eq!(offered(threaded).unwrap().thread.as_deref(),Some("$root"));
    }
    #[test]
    fn a_message_held_by_the_allowance_is_offered_once_it_has_ended() {
        let line=|r:Value|execution_lines(&json!({"executions":[r]}),"!room:x","",|_|false).remove(0);
        let offered=|r:Value|execution_resend(&json!({"executions":[r]}),"!room:x","");
        // While it waits for allowance, it says so and is not offered.
        let mut waiting=row("$held","@a:x","blocked",Some("budget_blocked"),false);
        waiting["budgetState"]=json!("exhausted");
        assert_eq!(line(waiting.clone()).text,"The Agent's allowance has been used. Check its next renewal period with the resource owner.");
        assert!(offered(waiting.clone()).is_none());
        // The allowance period turned first: the server offers it to its
        // sender, and it reads as not processed, with the Agent named.
        let mut ended=waiting;
        ended["canSendAgain"]=json!(true);
        assert_eq!(line(ended.clone()),ExecutionLine{agent:Some("@a:x".into()),name:None,text:UNPROCESSED});
        assert_eq!(offered(ended).unwrap().agents,vec!["@a:x".to_owned()]);
    }
    #[test]
    fn a_reply_in_a_thread_is_offered_in_its_thread_and_the_room_says_where() {
        let _turn=resend_offers::test_turn();
        crate::sliding_sync::test_read_copies("!threads:x",Some("$thread_root"));
        crate::sliding_sync::test_read_copies("!threads:x",None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        let in_threads=|mut r:Value,root:&str|{r["roomId"]=json!("!threads:x");r["threadRoot"]=json!(root);r};
        let reply=json!({"executions":[in_threads(row("$thread_reply","@first:x","expired",None,true),"$thread_root")]});
        // The room's timeline does not show the reply and cannot send it
        // again: the room's notice names the Agent and says where it can be.
        (n.active,n.room)=(true,"!threads:x".into());
        take_in(&mut n,&reply);
        n.render(&mut cx);
        let shown=n.display();
        assert!(shown.title.starts_with("@first:x did not process this message."),"{}",shown.title);
        assert_eq!(shown.hint,"Open its thread to send it again.");
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // Its thread offers it, to be sent there.
        n.thread="$thread_root".into();
        take_in(&mut n,&reply);
        n.render(&mut cx);
        assert!(n.display().hint.is_empty());
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        assert_eq!(n.resend_here().and_then(|r|r.thread.as_deref()),Some("$thread_root"));
        // A message of the room's own timeline is offered in the room.
        n.thread.clear();
        let message=json!({"executions":[in_threads(row("$room_message","@first:x","expired",None,true),"$room_message")]});
        take_in(&mut n,&message);
        n.render(&mut cx);
        assert!(n.display().hint.is_empty());
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        assert_eq!(n.resend_here().map(|r|r.event.as_str()),Some("$room_message"));
    }
    #[test]
    fn a_server_that_does_not_describe_each_agent_is_read_as_before() {
        let text=|rows:Vec<Value>|execution_lines(&json!({"executions":rows}),"!room:x","",|_|false);
        // One unnamed line, from the first row, with the text each state always had.
        assert_eq!(text(vec![old_row("$e","cancelled",None)]),vec![ExecutionLine{agent:None,name:None,text:UNPROCESSED}]);
        assert_eq!(text(vec![old_row("$e","expired",Some("event_expired"))]),vec![ExecutionLine{agent:None,name:None,text:UNPROCESSED}]);
        assert_eq!(text(vec![old_row("$e","blocked",Some("head_changed"))]),
            vec![ExecutionLine{agent:None,name:None,text:"Message could not start. Check the resource and Agent connection."}]);
        let two=vec![old_row("$e","failed",None),old_row("$e","started",None)];
        assert_eq!(text(two.clone()),vec![ExecutionLine{agent:None,name:None,text:"Agent run failed."}]);
        // The second row neither spins nor is offered.
        let value=json!({"executions":two});
        assert!(!execution_busy(&value,"!room:x",""));
        assert_eq!(execution_rows(&value,"!room:x","").len(),1);
        assert!(execution_resend(&json!({"executions":[old_row("$e","cancelled",None)]}),"!room:x","").is_none());
        // A server that describes each Agent says the same state by name.
        assert_eq!(text(vec![row("$e","@a:x","blocked",Some("head_changed"),false)]),
            vec![ExecutionLine{agent:Some("@a:x".into()),name:None,text:UNPROCESSED}]);
    }
    #[test]
    fn the_allowance_request_is_found_on_whichever_agent_lacks_allowance() {
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        n.room="!room:x".into();
        let mut blocked=row("$e","@second:x","blocked",Some("budget_blocked"),false);
        blocked["resourceRecovery"]=json!({"requestId":"req_1","role":"owner"});
        n.read_status(&json!({"executions":[row("$e","@first:x","replied",None,false),blocked]}),|_|false);
        assert_eq!(n.original_request,Some(("req_1".into(),"owner".into())));
    }
    #[test]
    fn a_message_whose_addressing_is_unknown_is_described_only_for_the_agents_it_mentions() {
        use crate::hagency::addressing::{test_read,server_rows::{self,ENDED,WAITING}};
        // A row as the server writes it, for the message `event` to `agent`.
        let unknown_row=|room:&str,event:&str,agent:&str,shape:Value|server_rows::of(shape,room,event,Some(agent));
        let ended=||server_rows::parsed(ENDED);
        let _turn=resend_offers::test_turn();
        let room="!addressing:x";
        crate::sliding_sync::test_read_copies(room,None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        (n.active,n.room)=(true,room.into());
        // "Bob, lunch?" after a message for the first Agent: the server lists
        // both for both Agents of the room, newest first.
        let value=json!({"executions":[
            unknown_row(room,"$lunch","@first:x",ended()),
            unknown_row(room,"$lunch","@second:x",ended()),
            unknown_row(room,"$for_first","@first:x",ended()),
            unknown_row(room,"$for_first","@second:x",ended()),
        ]});
        // No timeline here has read them: nothing is said or offered.
        take_in(&mut n,&value);
        n.render(&mut cx);
        assert!(n.execution_lines.is_empty());
        assert!(n.resend.is_none());
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // Read: the newest message mentions no Agent and says nothing; the
        // one before it mentions the first Agent, and the notice describes
        // and offers it for that Agent alone.
        test_read(room,"$lunch","@me:x",&["@bob:x"]);
        test_read(room,"$for_first","@me:x",&["@first:x"]);
        n.offers_changed(&mut cx);
        assert_eq!(n.execution_lines.iter().map(|line|line.agent.as_deref()).collect::<Vec<_>>(),[Some("@first:x")]);
        let title=n.display().title;
        assert!(title.starts_with("@first:x did not process this message."),"{title}");
        assert_eq!(n.resend.as_ref().map(|r|(r.event.as_str(),r.agents.clone())),Some(("$for_first",vec!["@first:x".to_owned()])));
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // A newer message for the second Agent, which was fenced and cannot
        // take messages here now: its line says so, and nothing is offered.
        test_read(room,"$for_second","@me:x",&["@second:x"]);
        take_in(&mut n,&json!({"executions":[unknown_row(room,"$for_second","@second:x",server_rows::fenced())]}));
        n.render(&mut cx);
        assert_eq!(n.execution_lines.len(),1);
        assert_eq!(n.execution_lines[0].shown(),"@second:x did not process this message and cannot take messages in this room now. It can be sent again if @second:x is reserved again.");
        assert!(n.resend.is_none());
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // A waiting message for the second Agent spins; one for no Agent of
        // the room does not.
        test_read(room,"$waiting","@me:x",&["@second:x"]);
        take_in(&mut n,&json!({"executions":[unknown_row(room,"$waiting","@second:x",server_rows::parsed(WAITING))]}));
        assert!(n.execution_busy);
        assert_eq!(n.execution_lines[0].text,"Message queued; waiting for Agent.");
        test_read(room,"$waiting_for_none","@me:x",&[]);
        take_in(&mut n,&json!({"executions":[unknown_row(room,"$waiting_for_none","@second:x",server_rows::parsed(WAITING))]}));
        assert!(!n.execution_busy);
        assert!(n.execution_lines.is_empty());
    }
    /// An encrypted message to an Agent that was stopped, or that starts only
    /// by hand, reads as a plain one: the server gives the row it would be
    /// the same state, reason, end and why it is not offered.
    #[test]
    fn an_encrypted_message_to_a_stopped_or_manual_agent_reads_as_a_plain_one() {
        use crate::hagency::addressing::{test_read,server_rows::{self,ENDED}};
        let room="!encrypted-stopped:x";
        let agent="@agent:example.org";
        let stopped=STOPPED_BY.replace("{agent}",agent);
        let unprocessed=UNPROCESSED_BY.replace("{agent}",agent);
        for (state,reason,why,again,text) in [
            ("paused","paused_at_receipt",None,false,"Agent is paused."),
            ("paused","manual_start_required",None,false,"Agent is paused."),
            ("paused","paused_at_receipt",Some("agent_stopped"),false,stopped.as_str()),
            ("paused","manual_start_required",Some("agent_stopped"),false,stopped.as_str()),
            // The Agent runs again: its sender can send it again.
            ("paused","paused_at_receipt",None,true,unprocessed.as_str()),
            ("cancelled","explicit_stop",None,false,unprocessed.as_str()),
            ("cancelled","before_running_intent",None,false,unprocessed.as_str()),
            ("cancelled","explicit_stop",Some("agent_stopped"),false,stopped.as_str()),
            ("cancelled","before_running_intent",Some("agent_stopped"),false,stopped.as_str()),
        ] {
            let case=format!("{state} {reason} {why:?} {again}");
            let event=format!("${state}_{reason}_{}_{again}",why.is_some());
            let mut then=json!({"state":state,"reason":reason,"endReason":reason});
            if let Some(why)=why {then["notOfferedBecause"]=json!(why);}
            let encrypted=server_rows::of(server_rows::then(ENDED,then,again),room,&event,Some(agent));
            let mut plain=row(&event,agent,state,Some(reason),again);
            plain["roomId"]=json!(room);
            plain["endReason"]=json!(reason);
            if let Some(why)=why {plain["notOfferedBecause"]=json!(why);}
            // Read here as for the Agent: the row the server would write in a
            // plain room, and its line.
            test_read(room,&event,"@me:x",&[agent]);
            let shown=execution_rows(&json!({"executions":[encrypted.clone()]}),room,"");
            for key in ["state","reason","endReason","notOfferedBecause","canSendAgain"] {
                assert_eq!(shown[0].get(key),plain.get(key),"{case}: {key}");
            }
            let lines=execution_lines(&json!({"executions":[encrypted.clone()]}),room,"",|_|false);
            assert_eq!(lines,execution_lines(&json!({"executions":[plain.clone()]}),room,"",|_|false),"{case}");
            assert_eq!(lines[0].shown(),text,"{case}");
            assert_eq!(execution_resend(&json!({"executions":[encrypted]}),room,"").is_some(),again,"{case}");
        }
    }
    /// A message its sender sent again, from this device or another, says
    /// so on every device of the sender, also one that never loaded the new
    /// message, and offers nothing for that Agent.
    #[test]
    fn a_message_sent_again_from_any_device_says_so_and_offers_nothing() {
        use crate::hagency::addressing::{test_read,server_rows::{self,ENDED}};
        let _turn=resend_offers::test_turn();
        let room="!sent-again-elsewhere:x";
        // A timeline here has read the room, and never the new message.
        crate::sliding_sync::test_read_copies(room,None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        (n.active,n.room)=(true,room.into());
        // The sender's row once a device of the sender told the server.
        let mut sent=row("$sent_elsewhere","@first:x","expired",Some("event_expired"),false);
        sent["roomId"]=json!(room);
        sent["sentAgain"]=json!(true);
        take_in(&mut n,&json!({"executions":[sent.clone()]}));
        n.render(&mut cx);
        assert_eq!(n.execution_lines.iter().map(ExecutionLine::shown).collect::<Vec<_>>(),["This message was sent again to @first:x."]);
        assert!(n.resend.is_none());
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // The card on the message says so too, and offers nothing.
        assert!(resend_offers::for_event(room,"$sent_elsewhere").is_none());
        assert_eq!(resend_offers::sent_again_to(room,"$sent_elsewhere"),["@first:x"]);
        // Sent again to one of two Agents: the other is still offered.
        let mut other=row("$sent_elsewhere","@second:x","expired",Some("event_expired"),true);
        other["roomId"]=json!(room);
        take_in(&mut n,&json!({"executions":[sent,other]}));
        n.render(&mut cx);
        assert_eq!(n.execution_lines.iter().map(ExecutionLine::shown).collect::<Vec<_>>(),
            ["This message was sent again to @first:x.","@second:x did not process this message. It will not retry automatically."]);
        assert_eq!(n.resend.as_ref().map(|r|r.agents.clone()),Some(vec!["@second:x".to_owned()]));
        // An encrypted message the server lists as sent again: so for the
        // Agent a timeline here reads it is for.
        let mut encrypted=server_rows::of(server_rows::then(ENDED,json!({"state":"expired","reason":"event_expired","endReason":"event_expired"}),false),
            room,"$sent_encrypted",Some("@first:x"));
        encrypted["sentAgain"]=json!(true);
        test_read(room,"$sent_encrypted","@me:x",&["@first:x"]);
        take_in(&mut n,&json!({"executions":[encrypted]}));
        n.render(&mut cx);
        assert_eq!(n.execution_lines.iter().map(ExecutionLine::shown).collect::<Vec<_>>(),["This message was sent again to @first:x."]);
        assert!(n.resend.is_none());
    }
    #[test]
    fn the_notice_drops_its_offer_when_the_card_on_the_message_sent_it() {
        use matrix_sdk::ruma::{OwnedEventId,OwnedRoomId};
        let _turn=resend_offers::test_turn();
        crate::sliding_sync::test_read_copies("!card:x",None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        {
            let mut n=widget.borrow_mut().unwrap();
            n.active=true;n.room="!card:x".into();
            take_in(&mut n,&json!({"executions":[{"roomId":"!card:x","eventId":"$by_card","threadRoot":"$by_card","agentMxid":"@first:x","agentId":"@first:x","state":"expired","reason":null,"canSendAgain":true}]}));
            n.render(&mut cx);
            assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        }
        // The card on the message was pressed, and said so. The notice is
        // told directly: its event handling first checks the account, which
        // tests running at the same time change.
        crate::sliding_sync::note_sent_again(&OwnedRoomId::try_from("!card:x").unwrap(),&OwnedEventId::try_from("$by_card").unwrap(),
            &[matrix_sdk::ruma::OwnedUserId::try_from("@first:x").unwrap()]);
        let mut n=widget.borrow_mut().unwrap();
        n.offers_changed(&mut cx);
        assert!(n.resend.is_none());
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
    }
    #[test]
    fn send_again_shows_with_the_run_state_and_sends_one_message_for_one_click() {
        let _turn=resend_offers::test_turn();
        crate::sliding_sync::test_read_copies("!room:x",None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        n.active=true;n.room="!room:x".into();
        let value=json!({"executions":[row("$one_click","@first:x","cancelled",Some("never_started"),true)]});
        take_in(&mut n,&value);
        n.render(&mut cx);
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // A request that waits for an answer has the notice to itself.
        n.rows.push(json!({"approval":{},"decision":null}));
        n.render(&mut cx);
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        n.rows.clear();
        let resend=n.resend.take().unwrap();
        n.send_again(&mut cx,resend);
        assert!(resend_offers::sent_again("!room:x","$one_click","@first:x"));
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // The same state read again does not offer the same message twice,
        // and neither does the room when it is left and opened again.
        n.read_status(&value,|_|false);
        n.render(&mut cx);
        assert!(n.resend.is_none() && !n.view.widget(&mut cx,ids!(execution_resend)).visible());
        drop(n);
        widget.set_room(&mut cx,"!other:x","");
        widget.set_room(&mut cx,"!room:x","");
        let mut n=widget.borrow_mut().unwrap();
        n.read_status(&value,|_|false);
        assert!(n.resend.is_none());
        // A later message that ends the same way is offered on its own.
        n.read_status(&json!({"executions":[row("$one_click_later","@first:x","expired",None,true)]}),|_|false);
        assert_eq!(n.resend.as_ref().map(|r|r.event.as_str()),Some("$one_click_later"));
    }

    #[test]
    fn a_message_not_offered_says_why_and_when_it_can_be_sent_again() {
        let line=|r:Value|execution_lines(&json!({"executions":[r]}),"!room:x","",|_|false).remove(0);
        let offered=|r:Value|execution_resend(&json!({"executions":[r]}),"!room:x","");
        let not_offered=|state:&str,reason:Option<&str>,why:Option<&str>|{
            let mut r=row("$e","@a:x",state,reason,false);
            if let Some(why)=why {r["notOfferedBecause"]=json!(why);}
            r
        };
        let unnamed=|mut r:Value|{r["agentMxid"]=Value::Null;r};
        for (state,reason) in [("expired",None),("cancelled",Some("never_started")),("blocked",Some("retry_exhausted")),("paused",Some("paused_at_receipt"))] {
            // The Agent is stopped: why there is no button, and when there is one.
            let stopped=not_offered(state,reason,Some("agent_stopped"));
            assert_eq!(line(stopped.clone()).shown(),"@a:x did not process this message and is stopped. It can be sent again once @a:x runs again.","{state}");
            assert_eq!(line(unnamed(stopped.clone())).shown(),"This message was not processed. Its Agent is stopped; it can be sent again once the Agent runs again.","{state}");
            assert!(offered(stopped).is_none());
            // It runs, but cannot take a new message in this room now.
            let unavailable=not_offered(state,reason,Some("agent_unavailable"));
            assert_eq!(line(unavailable.clone()).shown(),"@a:x did not process this message and is not available now. It can be sent again once @a:x can take messages in this room again.","{state}");
            assert_eq!(line(unnamed(unavailable.clone())).shown(),"This message was not processed. Its Agent is not available now; it can be sent again once the Agent can take messages in this room again.","{state}");
            assert!(offered(unavailable).is_none());
        }
        // A message held by the allowance that has ended (its row reads as
        // expired, without the line of its wait) and whose copy would wait
        // for the same allowance: why, and when it can be sent again.
        let spent=not_offered("expired",Some("event_expired"),Some("allowance_spent"));
        assert_eq!(line(spent.clone()).shown(),"@a:x did not process this message and its allowance is used up. It can be sent again once the allowance period turns or a budget is applied.");
        assert_eq!(line(unnamed(spent.clone())).shown(),"This message was not processed. Its Agent's allowance is used up; it can be sent again once the allowance period turns or a budget is applied.");
        assert!(offered(spent).is_none());
        assert_eq!(line(not_offered("expired",Some("event_expired"),None)).shown(),"@a:x did not process this message. It will not retry automatically.");
        // An Agent the status does not name keeps the line it had, and so
        // does a row from a server that does not say why.
        let today=line(unnamed(not_offered("expired",None,None))).shown();
        assert_eq!(today,"This message was not processed; it will not retry automatically.");
        assert_eq!(line(unnamed(not_offered("expired",None,Some("agent_unnamed")))).shown(),today);
        assert_eq!(line(not_offered("expired",None,None)).shown(),"@a:x did not process this message. It will not retry automatically.");
        assert_eq!(line(not_offered("paused",Some("paused_at_receipt"),None)).text,"Agent is paused.");
        // An Agent whose allowance has no periods: only a budget lifts it.
        let for_good=not_offered("expired",Some("event_expired"),Some("allowance_spent_no_period"));
        assert_eq!(line(for_good.clone()).shown(),"@a:x did not process this message and its allowance is used up. It can be sent again once a budget is applied to @a:x.");
        assert_eq!(line(unnamed(for_good.clone())).shown(),"This message was not processed. Its Agent's allowance is used up; it can be sent again once a budget is applied to the Agent.");
        assert!(offered(for_good).is_none());
        // An Agent whose reservation has ended: offered again only if it is
        // reserved again.
        let retired=not_offered("expired",Some("assignment_authority_changed"),Some("agent_retired"));
        assert_eq!(line(retired.clone()).shown(),"@a:x did not process this message and cannot take messages in this room now. It can be sent again if @a:x is reserved again.");
        assert_eq!(line(unnamed(retired.clone())).shown(),"This message was not processed. Its Agent cannot take messages in this room now; it can be sent again if the Agent is reserved again.");
        assert!(offered(retired).is_none());
        // A message the computer blocked on usage, as the server ends it. While
        // a copy sent now would end the same way, the server says nothing of
        // its Agent, and the line says so. Once the Agent's next period has
        // begun a copy could run, and a message not offered for its Agent
        // says why, not that a copy would end the same way.
        let mut usage=not_offered("cancelled",None,None);
        usage["endReason"]=json!("usage_unrepresentable");
        assert!(line(usage.clone()).text.contains("would end the same way"));
        usage["notOfferedBecause"]=json!("agent_stopped");
        assert_eq!(line(usage).text,STOPPED);
        // Every text has its translation.
        for text in [STOPPED,STOPPED_BY,UNAVAILABLE,UNAVAILABLE_BY,ALLOWANCE_SPENT,ALLOWANCE_SPENT_BY,
            ALLOWANCE_SPENT_NO_PERIOD,ALLOWANCE_SPENT_NO_PERIOD_BY,RETIRED,RETIRED_BY,USAGE_ENDED,OUTCOME_UNKNOWN,REPLY_UNKNOWN,
            "Cannot be sent again now","Review needed","Outcome unknown"] {
            assert_ne!(crate::i18n::text_for(crate::i18n::Language::Chinese,text),text,"{text}");
        }
    }
    /// The card on the reader's own message has the notice's line for each
    /// Agent it ended without a turn for and is not offered for, and for one
    /// whose run's or reply's outcome is unknown, so an older message says it
    /// once a newer one has the notice. A row that is offered, sent again or
    /// still waits has no such line.
    #[cfg(feature="agent_chat")]
    #[test]
    fn the_card_on_a_message_has_the_notices_line_for_it() {
        let held=|why:Option<&str>,end:Option<&str>|{
            let mut r=row("$e","@a:x","expired",Some("event_expired"),false);
            r["notOfferedBecause"]=json!(why);
            r["endReason"]=json!(end);
            r
        };
        for (why,text) in [("agent_stopped",STOPPED),("agent_unavailable",UNAVAILABLE),("agent_retired",RETIRED),
            ("allowance_spent",ALLOWANCE_SPENT),("allowance_spent_no_period",ALLOWANCE_SPENT_NO_PERIOD)] {
            let row=held(Some(why),Some("event_expired"));
            assert_eq!(own_line(&row),Some(text),"{why}");
            // In the words the notice has for it, with the Agent's name.
            let notice=execution_lines(&json!({"executions":[row]}),"!room:x","",|_|false).remove(0);
            assert_eq!(line_for(text,Some("Agent Y")),ExecutionLine{name:Some("Agent Y".into()),..notice}.shown(),"{why}");
        }
        assert_eq!(line_for(STOPPED,Some("Agent Y")),"Agent Y did not process this message and is stopped. It can be sent again once Agent Y runs again.");
        assert_eq!(line_for(STOPPED,None),STOPPED);
        // A copy sent now would end the same way, or the outcome is unknown:
        // the line after the name.
        let usage=held(None,Some("usage_unrepresentable"));
        assert_eq!(own_line(&usage),Some(USAGE_ENDED));
        assert_eq!(line_for(USAGE_ENDED,Some("Agent Y")),format!("Agent Y: {USAGE_ENDED}"));
        assert_eq!(own_line(&row("$e","@a:x","unknown",None,false)),Some(OUTCOME_UNKNOWN));
        assert_eq!(own_line(&row("$e","@a:x","reply_unknown",None,false)),Some(REPLY_UNKNOWN));
        assert_eq!(line_for(OUTCOME_UNKNOWN,Some("Agent Y")),format!("Agent Y: {OUTCOME_UNKNOWN}"));
        // Offered, sent again, ended for a reason the server does not give,
        // still waiting, working or replied: no line of this kind.
        let mut sent=held(None,Some("event_expired"));
        sent["sentAgain"]=json!(true);
        for row in [row("$e","@a:x","expired",Some("event_expired"),true),sent,held(None,Some("event_expired")),
            row("$e","@a:x","pending",None,false),row("$e","@a:x","blocked",Some("owner_daemon_unavailable"),false),
            row("$e","@a:x","started",None,false),row("$e","@a:x","replied",None,false)] {
            assert_eq!(own_line(&row),None,"{row}");
        }
    }
    /// The review that the card on a message opens (`review_from_card`): of
    /// the run the newest read that lists the message says has an unknown
    /// outcome, for its sender alone, and only one who may review it.
    #[cfg(feature="agent_chat")]
    #[test]
    fn the_card_opens_the_review_of_the_newest_read() {
        let _turn=resend_offers::test_turn();
        let room="!card-review:x";
        let read=|state:&str,can:Option<bool>|{
            let mut r=row("$reviewed","@a:x",state,None,false);
            r["roomId"]=json!(room);
            if let Some(can)=can {r["viewerCanReview"]=json!(can);}
            (json!({"executions":[r.clone()]}),r)
        };
        let (value,unknown)=read("unknown",Some(true));
        resend_offers::merge_read(resend_offers::TEST_READER,room,"",&value);
        assert_eq!(card_review(room,"$reviewed",true),Some(unknown));
        // Another's message, and one no read lists: none.
        assert_eq!(card_review(room,"$reviewed",false),None);
        assert_eq!(card_review(room,"$unlisted",true),None);
        // A newer read: of a reply whose delivery is unknown, the review;
        // for a reader who may not review it, or of a reply delivered, none.
        let (value,reply)=read("reply_unknown",None);
        resend_offers::merge_read(resend_offers::TEST_READER,room,"",&value);
        assert_eq!(card_review(room,"$reviewed",true),Some(reply));
        for (state,can) in [("reply_unknown",Some(false)),("replied",None)] {
            resend_offers::merge_read(resend_offers::TEST_READER,room,"",&read(state,can).0);
            assert_eq!(card_review(room,"$reviewed",true),None,"{state}");
        }
    }
    /// What the card on a message says and offers (`message_card`,
    /// `card_state`): its title, lines, badge and buttons, and that only the
    /// reader's own message says why it is not offered, or that its outcome
    /// is unknown, with the review.
    #[cfg(feature="agent_chat")]
    #[test]
    fn the_card_says_and_offers_what_the_reader_can_do() {
        use crate::agent_chat::approval::ApprovalDecisionState::{Confirmed,Offered};
        let state=|rows:&[Value],offer:Option<&Resend>,own:bool|
            message_card(rows,offer,own).map(|card|card_state(&card,|agent:&str|agent[1..2].to_uppercase()));
        let ids=|state:&crate::agent_chat::approval_card::ApprovalCardState|state.actions.iter().map(|a|a.id.clone()).collect::<Vec<_>>();
        let offer=Resend{event:"$e".into(),thread:None,agents:vec!["@a:x".into()]};
        let offered=row("$e","@a:x","expired",Some("event_expired"),true);
        let mut sent=row("$e","@a:x","expired",Some("event_expired"),false);
        sent["sentAgain"]=json!(true);
        let mut stopped=row("$e","@a:x","paused",Some("paused_at_receipt"),false);
        stopped["notOfferedBecause"]=json!("agent_stopped");
        let unknown=|agent:&str,state:&str,can:Option<bool>|{
            let mut r=row("$e",agent,state,None,false);
            if let Some(can)=can {r["viewerCanReview"]=json!(can);}
            r
        };
        // Offered: "Send again".
        let s=state(&[offered.clone()],Some(&offer),true).unwrap();
        assert_eq!((s.title.as_str(),s.summary.as_str()),("Not processed","A did not process this message. It will not retry automatically."));
        assert_eq!((s.decision.clone(),ids(&s)),(Offered("Can be sent again".into()),vec!["send_again".to_owned()]));
        // Sent again, from any device: no button.
        let s=state(&[sent.clone()],None,true).unwrap();
        assert_eq!((s.summary.as_str(),s.decision.clone()),("This message was sent again to A.",Confirmed("Sent again".into())));
        assert!(s.actions.is_empty());
        // Not offered: why, and no button.
        let s=state(&[stopped.clone()],None,true).unwrap();
        assert_eq!(s.summary,"A did not process this message and is stopped. It can be sent again once A runs again.");
        assert_eq!((s.decision.clone(),s.actions.len()),(Confirmed("Cannot be sent again now".into()),0));
        // An outcome unknown: the review, for a reader who may read the
        // records, and of the first such run.
        for (kind,text) in [("unknown",OUTCOME_UNKNOWN),("reply_unknown",REPLY_UNKNOWN)] {
            for can in [Some(true),None] {
                let rows=[unknown("@a:x",kind,can),unknown("@b:x",kind,can)];
                let card=message_card(&rows,None,true).unwrap();
                assert_eq!(card.review.as_ref(),Some(&rows[0]),"{kind}");
                let s=card_state(&card,|agent:&str|agent[1..2].to_uppercase());
                assert_eq!(s.title,"Outcome unknown","{kind}");
                assert_eq!(s.summary,format!("A: {text}\nB: {text}"),"{kind}");
                assert_eq!((s.decision.clone(),ids(&s)),(Offered("Review needed".into()),vec![REVIEW_RECORDS.to_owned()]),"{kind}");
            }
            // For anyone else, a line says who can review them.
            let s=state(&[unknown("@a:x",kind,Some(false))],None,true).unwrap();
            assert_eq!(s.summary,format!("A: {text}\n{OWNER_REVIEWS}"),"{kind}");
            assert_eq!((s.decision.clone(),s.actions.len()),(Confirmed("Review needed".into()),0),"{kind}");
        }
        // One Agent offered, another's outcome unknown: both buttons.
        let s=state(&[offered.clone(),unknown("@b:x","unknown",Some(true))],Some(&offer),true).unwrap();
        assert_eq!(s.title,"Outcome unknown");
        assert_eq!((s.decision.clone(),ids(&s)),(Offered("Can be sent again".into()),vec!["send_again".to_owned(),REVIEW_RECORDS.to_owned()]));
        // Another's message: neither why it is not offered nor an unknown
        // outcome, which only its sender is told; and no review.
        for rows in [vec![stopped.clone()],vec![unknown("@a:x","unknown",Some(true))],vec![unknown("@a:x","reply_unknown",None)]] {
            assert!(message_card(&rows,None,false).is_none(),"{rows:?}");
        }
        // A message that waits, works or was answered: no card.
        for kind in ["pending","started","replied","reply_pending"] {
            assert!(message_card(&[row("$e","@a:x",kind,None,false)],None,true).is_none(),"{kind}");
        }
    }
    #[test]
    fn the_notice_offers_once_the_timeline_its_copy_would_stand_in_has_read_its_copies() {
        let _turn=resend_offers::test_turn();
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        let in_room=|mut r:Value,root:&str|{r["roomId"]=json!("!copies-first:x");r["threadRoot"]=json!(root);r};
        // A message of the room's own timeline, read in the room.
        (n.active,n.room)=(true,"!copies-first:x".into());
        take_in(&mut n,&json!({"executions":[in_room(row("$copies_first","@first:x","expired",None,true),"$copies_first")]}));
        n.render(&mut cx);
        // No timeline of the room has read its copies yet (a restart, a room
        // just opened): the line is there, the button is not.
        assert!(n.display().title.starts_with("@first:x did not process this message."));
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // Its thread is open and has read its copies, the room's timeline has
        // not: the message, whose copy stands in the room's timeline, is not
        // offered there either.
        crate::sliding_sync::test_read_copies("!copies-first:x",Some("$copies_first"));
        n.thread="$copies_first".into();
        n.offers_changed(&mut cx);
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        // The room's timeline has read them: offered, in the room and in the thread.
        crate::sliding_sync::test_read_copies("!copies-first:x",None);
        n.offers_changed(&mut cx);
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        n.thread.clear();
        n.offers_changed(&mut cx);
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
    }
    #[test]
    fn the_notice_offers_what_the_newest_read_that_lists_its_message_offers() {
        let _turn=resend_offers::test_turn();
        crate::sliding_sync::test_read_copies("!newest-notice:x",None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        let read=|again:bool|{
            let mut r=row("$newest_notice","@first:x","expired",None,again);
            r["roomId"]=json!("!newest-notice:x");
            if !again {r["notOfferedBecause"]=json!("agent_stopped");}
            json!({"executions":[r]})
        };
        (n.active,n.room)=(true,"!newest-notice:x".into());
        take_in(&mut n,&read(true));
        n.render(&mut cx);
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        assert!(n.display().title.starts_with("@first:x did not process this message. It will not retry"));
        // A newer read, of the thread the message starts, lists it and no
        // longer offers it, as its Agent was stopped since. The card on the
        // message follows that read, and so does the notice, whose own read
        // of the room is older: its line and its button alike.
        resend_offers::merge_read(resend_offers::TEST_READER,"!newest-notice:x","$newest_notice",&read(false));
        n.offers_changed(&mut cx);
        assert!(n.resend.is_none() && n.resend_offered().is_none());
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
        assert_eq!(n.display().title,"@first:x did not process this message and is stopped. It can be sent again once @first:x runs again.");
        // The room's next read offers it again, and decides.
        take_in(&mut n,&read(true));
        n.render(&mut cx);
        assert_eq!(n.resend_offered().map(|r|r.agents),Some(vec!["@first:x".to_owned()]));
        assert!(n.view.widget(&mut cx,ids!(execution_resend)).visible());
        assert!(n.display().title.starts_with("@first:x did not process this message. It will not retry"));
    }
    #[test]
    fn the_room_says_where_to_send_a_reply_again_only_while_the_newest_read_offers_it() {
        let _turn=resend_offers::test_turn();
        crate::sliding_sync::test_read_copies("!same-read:x",Some("$same_root"));
        crate::sliding_sync::test_read_copies("!same-read:x",None);
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        let read=|again:bool|{
            let mut r=row("$same_reply","@first:x","expired",None,again);
            r["roomId"]=json!("!same-read:x");
            r["threadRoot"]=json!("$same_root");
            if !again {r["notOfferedBecause"]=json!("agent_unavailable");}
            json!({"executions":[r]})
        };
        // The room's notice speaks of a reply in a thread, which the room's
        // timeline cannot send again.
        (n.active,n.room)=(true,"!same-read:x".into());
        take_in(&mut n,&read(true));
        n.render(&mut cx);
        assert_eq!(n.display().hint,"Open its thread to send it again.");
        // A newer read of the thread no longer offers it: the room's notice
        // no longer sends its reader there, and says why.
        resend_offers::merge_read(resend_offers::TEST_READER,"!same-read:x","$same_root",&read(false));
        n.offers_changed(&mut cx);
        let shown=n.display();
        assert!(shown.hint.is_empty(),"{}",shown.hint);
        assert!(shown.title.starts_with("@first:x did not process this message and is not available now."),"{}",shown.title);
        assert!(!n.view.widget(&mut cx,ids!(execution_resend)).visible());
    }

    #[test]
    fn native_activity_spinner_shows_only_while_busy_and_starts_no_redraw_clock() {
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut inner=widget.borrow_mut().unwrap();
        // (step, change, card shown, spinner shown)
        let steps:[(&str,fn(&mut SharedPermissionNotice),bool,bool);7]=[
            ("agent working",|n|{n.active=true;n.execution_busy=true;n.execution_lines=vec![ExecutionLine{text:"Agent is working…",..Default::default()}];},true,true),
            ("permission requested",|n|n.rows.push(json!({"approval":{},"decision":null})),true,false),
            ("request answered",|n|n.rows.clear(),true,true),
            ("offline",|n|n.error="offline".into(),true,false),
            ("room deselected",|n|{n.error.clear();n.active=false;},true,false),
            ("room selected again",|n|n.active=true,true,true),
            ("agent finished",|n|{n.execution_busy=false;n.execution_lines.clear();},false,false),
        ];
        for (step,change,card,spinner) in steps {
            change(&mut inner);
            let started=timers_started(&mut cx,|cx|inner.render(cx));
            assert_eq!(inner.view.visible(),card,"{step}: card");
            assert_eq!(inner.view.widget(&mut cx,ids!(activity_spinner)).visible(),spinner,"{step}: spinner");
            // The notice is the timeline's last row. Rendering the status must
            // not start a clock that redraws every visible message on each tick.
            assert_eq!(started,0,"{step}: the notice must not start its own redraw clock");
        }
    }

    /// The person who sent the message approves an Agent's tool calls one after
    /// another. Each click must show at once, and the next request must not
    /// look like the one just answered.
    #[test]
    fn a_click_shows_its_decision_at_once_and_the_next_request_reads_as_new() {
        use crate::hagency::pending_approvals::{forget_identity,record_for_test,LocalDecision,TEST_TURN};
        let _turn=TEST_TURN.lock().unwrap_or_else(|e|e.into_inner());
        forget_identity();
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let widget=notice(&mut cx);
        let mut n=widget.borrow_mut().unwrap();
        let request=|id:&str,command:&str| json!({"approval":{"id":id,"agentName":"Claude","requesterMxid":"@e:x","deciderMxid":"@e:x",
            "request":{"method":"claude/can_use_tool","params":{"toolName":"Bash","input":{"command":command,"description":"d"}},"sessionAllowed":false}},
            "digest":"d","decision":null,"canDecide":true});
        n.active=true;n.execution_busy=true;n.execution_lines=vec![ExecutionLine{text:"Agent is working…",..Default::default()}];
        n.rows=vec![request("sap_1","ls -la")];
        let first=n.display();
        assert_eq!((first.title.as_str(),first.details.as_str()),("Claude wants to use Bash","ls -la"));
        assert!(first.once && first.deny && !first.session,"a Claude tool call offers no session approval");
        assert!(first.context.is_empty() && !first.waiting);
        assert_eq!(first.hint,"Each approval covers this one tool call.");
        // A read in flight never takes the buttons away.
        n.loading=true;
        assert!(n.display().once);
        n.loading=false;
        // The click: the card says it is sending and offers no buttons.
        n.last_decision=Some(("sap_1".into(),"approve_once".into()));
        record_for_test("sap_1",LocalDecision::Sending("approve_once".into()));
        let sending=n.display();
        assert_eq!(sending.title,"Sending: Approve once…");
        assert!(!sending.once && !sending.deny && sending.waiting && sending.hint.is_empty());
        record_for_test("sap_1",LocalDecision::Sent("approve_once".into()));
        assert_eq!(n.display().title,"Approved once. Waiting for the Agent to continue.");
        // Used: the Agent runs the tool.
        n.rows.clear();
        let between=n.display();
        assert_eq!(between.title,"Agent is working…");
        assert_eq!(between.hint,"Last request: Approved once. The Agent is continuing.");
        assert!(between.waiting);
        // Its next request is a new one, and says so.
        n.rows=vec![request("sap_2","find . -type f")];
        let second=n.display();
        assert_eq!((second.title.as_str(),second.details.as_str()),("Claude wants to use Bash","find . -type f"));
        assert_eq!(second.context,"Previous request: Approved once. This is a new request (2).");
        assert!(second.once && second.deny && !second.waiting);
        // A send that failed offers the buttons again.
        record_for_test("sap_2",LocalDecision::Failed("deny".into(),"approval_expired".into()));
        let failed=n.display();
        assert!(failed.once && failed.deny && !failed.waiting);
        assert_eq!(failed.hint,"Could not send the decision. Try again.");
        // A request decided on another device shows that, without buttons.
        let mut elsewhere=request("sap_3","pwd");
        elsewhere["decision"]=json!("deny");
        n.rows=vec![elsewhere];
        let decided=n.display();
        assert_eq!(decided.title,"Denied. The Agent will not run this call.");
        assert!(!decided.once && !decided.deny);
        // The owner deciding for someone else sees who asked.
        let mut owners=request("sap_4","pwd");
        owners["approval"]["deciderMxid"]=Value::Null;
        owners["approval"]["requesterMxid"]=json!("@other:x");
        n.rows=vec![owners];
        assert!(n.display().context.ends_with("Requested by @other:x"));
        drop(n);
        forget_identity();
    }
}

#[cfg(test)]
#[path = "permission_recovery_tests.rs"]
mod recovery_tests;
