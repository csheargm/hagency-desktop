//! Authenticated Matrix controls for the currently admitted personal turn.
//! Native acknowledgements are not completion evidence. The journal claims
//! each Matrix event before a native write, and recovery only closes cards.
use super::*;
use crate::agent_run_controls::{Action, Card, Receipt, State as CardState};
use hagency_agent_local::run_controls::{self as native, Outcome as NativeOutcome};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::Path,
    sync::{LazyLock, Mutex as StdMutex},
};

static ACTIVE: LazyLock<StdMutex<BTreeSet<PathBuf>>> = LazyLock::new(Default::default);
/// The flushes of run records under way (`device_ready`).
static FLUSHING: LazyLock<Flushes<Arc<e2ee::AgentDevice>>> =
    LazyLock::new(|| Flushes(Default::default()));
const IO_WAIT: Duration = Duration::from_secs(10);
const RECORD_BYTES: u64 = 64 * 1024;
// The UI's send is bounded at 30 seconds. Continue receiving after closing so
// an operation sent during the last native poll gets an exact outcome too.
// This background grace never retains the native process or its work slot.
const CLOSED_RECEIPT_GRACE_MS: i64 = 60_000;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    original: Card,
    card: Card,
    event: Option<String>,
    published: Option<u64>,
    closed_at_ms: Option<i64>,
}
fn directory(device: &e2ee::AgentDevice) -> PathBuf {
    device.run_records.with_extension("d")
}
fn path(device: &e2ee::AgentDevice, card: &Card) -> PathBuf {
    directory(device).join(format!("{:x}.json", Sha256::digest(card.id.as_bytes())))
}
fn save(path: &Path, record: &Record) -> Result<(), ()> {
    let bytes = serde_json::to_vec(record).map_err(|_| ())?;
    hagency_store::private::directory(path.parent().ok_or(())?).map_err(|_| ())?;
    hagency_store::private::replace(path, &bytes).map_err(|_| ())
}
fn read(path: &Path) -> Result<Record, ()> {
    let mut bytes = Vec::new();
    hagency_store::private::open(path, false)
        .map_err(|_| ())?
        .take(RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() as u64 > RECORD_BYTES {
        return Err(());
    }
    let record: Record = serde_json::from_slice(&bytes).map_err(|_| ())?;
    record.original.validate().map_err(|_| ())?;
    record.card.validate().map_err(|_| ())?;
    if !record.original.same_identity(&record.card)
        || record.original.revision != 0
        || record.original.state != CardState::Running
        || record.published.is_some_and(|r| r > record.card.revision)
        || record
            .event
            .as_ref()
            .is_some_and(|event| !event.starts_with('$') || event.len() > 1024)
    {
        return Err(());
    }
    Ok(record)
}
fn claim(path: &Path, event: &str) -> bool {
    let directory = path.with_extension("actions");
    if hagency_store::private::directory(&directory).is_err() {
        return false;
    }
    let name = format!("{:x}", Sha256::digest(event.as_bytes()));
    // write_new also syncs before returning. A crash may lose an action, but
    // can never cause an uncertain native write to be replayed.
    hagency_store::private::write_new(&directory.join(name), b"claimed\n").is_ok()
}
fn forget(path: &Path) {
    if std::fs::remove_file(path).is_ok() {
        let directory = path.with_extension("actions");
        if let Ok(entries) = std::fs::read_dir(&directory) {
            for entry in entries.flatten() {
                if entry.file_name().to_str().is_some_and(|name| {
                    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
                }) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let _ = std::fs::remove_dir(directory);
    }
}
async fn publish(device: &e2ee::AgentDevice, record: &mut Record) -> Result<(), ()> {
    if device.is_revoked() {
        return Err(());
    }
    if record.event.is_none() {
        let event = tokio::time::timeout(
            IO_WAIT,
            device.send_room_message(
                &record.card.room_id,
                &format!("{}_open", record.card.id),
                record.original.content(),
            ),
        )
        .await
        .map_err(|_| ())?
        .map_err(|_| ())?;
        record.event = Some(event);
        record.published = Some(0);
    }
    if record.published != Some(record.card.revision) {
        let content = record
            .card
            .edit_content(record.event.as_deref().ok_or(())?)
            .map_err(|_| ())?;
        tokio::time::timeout(
            IO_WAIT,
            device.send_room_message(
                &record.card.room_id,
                &format!("{}_{}", record.card.id, record.card.revision),
                content,
            ),
        )
        .await
        .map_err(|_| ())?
        .map_err(|_| ())?;
        record.published = Some(record.card.revision);
    }
    Ok(())
}

/// Shared by personal and pooled hosts. Holds presentation state only;
/// the caller proves its own current dispatch/lease before native submission.
pub(in crate::console) struct CardHost {
    initial: Card,
    text: hagency_runtime::live_text::LiveText,
    messages: Option<Arc<super::messages::Outbox>>,
    /// Text revision last applied, when the text was last checked, and when
    /// the card was last edited for it.
    text_seen: StdMutex<(u64, Instant, Option<Instant>)>,
    started: Instant,
    state: StdMutex<Option<(Arc<e2ee::AgentDevice>, PathBuf, Record)>>,
    receipts: StdMutex<Vec<PendingReceipt>>,
}
struct PendingReceipt {
    event: String,
    sender: String,
    stop: bool,
    poll: Box<dyn FnMut() -> Option<&'static str> + Send>,
}
/// The card's live step from the runtime's text view; `None` until a first step.
fn live_progress(
    text: &hagency_runtime::live_text::LiveText,
    shown: Option<&crate::agent_run_controls::Progress>,
) -> Option<crate::agent_run_controls::Progress> {
    let (step, steps) = text.current_step();
    if steps == 0 {
        return shown.cloned();
    }
    // One line of plain text: control characters (newlines, escapes) become spaces.
    let step: String = step.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut end = step.len().min(crate::agent_run_controls::MAX_STEP_BYTES);
    while !step.is_char_boundary(end) {
        end -= 1;
    }
    let step = step[..end].to_owned();
    Some(crate::agent_run_controls::Progress { step, steps, elapsed_secs: None })
}
/// How often the text is checked for a card edit.
const TEXT_CHECK_INTERVAL: Duration = Duration::from_millis(1500);
/// The least time between two card edits that only move the live step. Every
/// edit is a room message, and homeservers limit messages per user (Synapse
/// by default allows about one each 5 s after a short burst); new answer text
/// and state changes are not held back.
const STEP_EDIT_INTERVAL: Duration = Duration::from_secs(5);
#[derive(Debug, PartialEq, Eq)]
enum Refresh {
    /// Edit the card now.
    Edit,
    /// Only the step moved and the last edit is recent: keep it for later.
    Defer,
    Unchanged,
}
fn refresh_kind(text_changed: bool, progress_changed: bool, since_edit: Option<Duration>) -> Refresh {
    match (text_changed, progress_changed) {
        (true, _) => Refresh::Edit,
        (false, true) if since_edit.is_none_or(|d| d >= STEP_EDIT_INTERVAL) => Refresh::Edit,
        (false, true) => Refresh::Defer,
        (false, false) => Refresh::Unchanged,
    }
}
#[cfg(test)]
#[test]
fn step_only_edits_are_spaced_but_text_edits_are_not() {
    let soon = Some(Duration::from_secs(2));
    assert_eq!(refresh_kind(false, true, soon), Refresh::Defer, "a step change 2 s after an edit waits");
    assert_eq!(refresh_kind(false, true, Some(STEP_EDIT_INTERVAL)), Refresh::Edit);
    assert_eq!(refresh_kind(false, true, None), Refresh::Edit, "the first step shows at once");
    assert_eq!(refresh_kind(true, false, soon), Refresh::Edit, "new answer text is not held back");
    assert_eq!(refresh_kind(true, true, soon), Refresh::Edit);
    assert_eq!(refresh_kind(false, false, None), Refresh::Unchanged);
    assert!(STEP_EDIT_INTERVAL >= Duration::from_secs(5) && TEXT_CHECK_INTERVAL < STEP_EDIT_INTERVAL);
}
#[cfg(test)]
#[test]
fn a_step_is_one_line_without_control_characters() {
    let text = hagency_runtime::live_text::LiveText::default();
    text.step("run \u{1b}[31mtests\tnow\u{7}");
    let progress = live_progress(&text, None).unwrap();
    assert!(!progress.step.chars().any(char::is_control), "{:?}", progress.step);
    assert!(progress.step.contains("tests") && progress.step.contains("now"));
}
/// The finished summary ("Done in 41 s · 9 steps"); a run without steps
/// keeps the plain completion state instead of a "0 steps" summary.
fn completed_progress(
    live: Option<crate::agent_run_controls::Progress>,
    elapsed_secs: u64,
) -> Option<crate::agent_run_controls::Progress> {
    live.filter(|progress| progress.steps > 0).map(|mut progress| {
        progress.step.clear();
        progress.elapsed_secs = Some(elapsed_secs);
        progress
    })
}
#[cfg(test)]
#[test]
fn a_run_without_steps_finishes_without_a_summary() {
    use crate::agent_run_controls::Progress;
    assert_eq!(completed_progress(None, 3), None);
    assert_eq!(completed_progress(Some(Progress::default()), 3), None);
    let live = Progress { step: "running x".into(), steps: 2, elapsed_secs: None };
    assert_eq!(
        completed_progress(Some(live), 3),
        Some(Progress { step: String::new(), steps: 2, elapsed_secs: Some(3) })
    );
}
impl CardHost {
    pub(in crate::console) fn new(card: Card) -> Self {
        Self {
            initial: card,
            text: Default::default(),
            messages: None,
            text_seen: StdMutex::new((0, Instant::now(), None)),
            started: Instant::now(),
            state: StdMutex::new(None),
            receipts: StdMutex::new(Vec::new()),
        }
    }
    pub(in crate::console) fn with_messages(card: Card, root: &Path) -> Result<Self, ()> {
        let messages = Arc::new(super::messages::Outbox::open(root, card.clone())?);
        let mut host = Self::new(card);
        host.text = hagency_runtime::live_text::LiveText::with_messages(messages.clone());
        host.messages = Some(messages);
        Ok(host)
    }
    pub(in crate::console) fn messages(&self) -> Option<Arc<super::messages::Outbox>> {
        self.messages.clone()
    }
    pub(in crate::console) fn live_text(&self) -> hagency_runtime::live_text::LiveText {
        self.text.clone()
    }
    fn refresh_text(&self) {
        let mut seen = self.text_seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.0 != 0 && seen.1.elapsed() < TEXT_CHECK_INTERVAL {
            return;
        }
        let Some((revision, text)) = self.text.since(seen.0) else {
            return;
        };
        let mut held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, record)) = held.as_mut()
            && record.card.state.active()
        {
            let progress = live_progress(&self.text, record.card.progress.as_ref());
            let kind = refresh_kind(record.card.preview != text, record.card.progress != progress, seen.2.map(|t| t.elapsed()));
            match kind {
                Refresh::Edit => {
                    record.card.preview = text;
                    record.card.progress = progress;
                    record.card.fit_display();
                    record.card.revision += 1;
                    seen.2 = Some(Instant::now());
                }
                // The revision stays unseen, so a later check applies the step.
                Refresh::Defer => {
                    seen.1 = Instant::now();
                    return;
                }
                Refresh::Unchanged => {}
            }
        }
        (seen.0, seen.1) = (revision, Instant::now());
    }
    pub(in crate::console) fn open(&self, device: Arc<e2ee::AgentDevice>) -> Result<(), ()> {
        let path = path(&device, &self.initial);
        let record = Record {
            original: self.initial.clone(),
            card: self.initial.clone(),
            event: None,
            published: None,
            closed_at_ms: None,
        };
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if path.exists() || !active.insert(path.clone()) {
            return Err(());
        }
        if save(&path, &record).is_err() {
            active.remove(&path);
            return Err(());
        }
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = Some((device, path, record));
        Ok(())
    }
    pub(in crate::console) fn finish(&self, state: CardState) {
        // The runtime future/stream must be dropped before this call. Its
        // unsent actions yield Unavailable; uncertain writes yield Unknown.
        // Keep their receivers outside serve(), which select may have dropped
        // in the very same poll that the provider completed.
        self.drain_receipts(true);
        let mut held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((device, path, record)) = held.as_mut() {
            record.closed_at_ms.get_or_insert_with(wall_ms);
            if record.card.state.active() {
                record.card.state = state;
                record.card.revision += 1;
                if state == CardState::Completed {
                    record.card.preview.clear();
                    record.card.progress = completed_progress(
                        live_progress(&self.text, record.card.progress.as_ref()),
                        self.started.elapsed().as_secs_f64().round() as u64,
                    );
                }
                if save(path, record).is_err() {
                    tracing::warn!("Run card outcome awaits recovery");
                }
            }
            ACTIVE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(path);
            device_ready(device.clone());
        }
    }
    pub(in crate::console) async fn publish(&self) -> Result<(), ()> {
        self.refresh_text();
        let (device, path, mut record) = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(())?;
        if record.event.is_some() && record.published == Some(record.card.revision) {
            return Ok(());
        }
        // Persist revision before attempting its immutable transaction.
        save(&path, &record)?;
        let sent = publish(&device, &mut record).await;
        let mut held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, current)) = held.as_mut() {
            current.event = record.event;
            current.published = record.published;
            save(&path, current)?;
        }
        sent
    }
    pub(in crate::console) async fn actions(
        &self,
    ) -> Result<Vec<(crate::agent_questions::Received, Action)>, ()> {
        let (device, _, record) = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(())?;
        let Some(event) = record.event else {
            return Ok(Vec::new());
        };
        if device.is_revoked() || record.card.state != CardState::Running {
            return Ok(Vec::new());
        }
        let actions =
            tokio::time::timeout(IO_WAIT, device.run_actions(&record.card.room_id, &event))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
        Ok(actions
            .into_iter()
            .filter_map(|received| {
                let action = record
                    .card
                    .receive(&event, &received.sender, &received.content)?;
                if !self.claim(&received.event_id) {
                    return None;
                }
                // Retain each authenticated, unseen event before another
                // authority await. Cancellation in that await made no native
                // write, and finish must be able to say so for the whole batch.
                self.stage(
                    &received.event_id,
                    &received.sender,
                    matches!(&action, Action::Interrupt {}),
                );
                Some((received, action))
            })
            .collect())
    }
    pub(in crate::console) fn claim(&self, event: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(_, path, record)| {
                record.card.state == CardState::Running && claim(path, event)
            })
    }
    pub(in crate::console) fn receipt(
        &self,
        event: &str,
        sender: &str,
        outcome: &str,
        stop: bool,
    ) -> Result<(), ()> {
        self.receipts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|r| r.event != event);
        let mut held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (_, path, record) = held.as_mut().ok_or(())?;
        if stop && outcome == "accepted" && record.card.state.active() {
            record.card.state = CardState::Stopping;
        }
        record.card.record_receipt(Receipt {
            event_id: event.into(),
            sender: sender.into(),
            outcome: outcome.into(),
        });
        record.card.revision += 1;
        save(path, record)
    }
    pub(in crate::console) fn track<T: Send + 'static>(
        &self,
        event: String,
        sender: String,
        stop: bool,
        mut receiver: tokio::sync::oneshot::Receiver<T>,
        name: fn(T) -> &'static str,
    ) {
        let mut pending = self.receipts.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|r| r.event != event);
        pending.push(PendingReceipt {
            event,
            sender,
            stop,
            poll: Box::new(move || match receiver.try_recv() {
                Ok(value) => Some(name(value)),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => None,
                Err(_) => Some("unknown"),
            }),
        });
    }
    fn stage(&self, event: &str, sender: &str, stop: bool) {
        self.receipts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(PendingReceipt {
                event: event.into(),
                sender: sender.into(),
                stop,
                poll: Box::new(|| Some("unavailable")),
            });
    }
    pub(in crate::console) fn pending_receipts(&self) -> usize {
        self.receipts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
    pub(in crate::console) fn drain_receipts(&self, closing: bool) {
        for (receipt, stop) in self.ready_receipts(closing) {
            if self
                .receipt(&receipt.event_id, &receipt.sender, &receipt.outcome, stop)
                .is_err()
            {
                tracing::warn!("Run control receipt could not be persisted");
            }
        }
    }
    fn ready_receipts(&self, closing: bool) -> Vec<(Receipt, bool)> {
        let mut ready = Vec::new();
        let mut receipts = self.receipts.lock().unwrap_or_else(|e| e.into_inner());
        for index in (0..receipts.len()).rev() {
            let outcome = (receipts[index].poll)().or(closing.then_some("unknown"));
            let Some(outcome) = outcome else {
                continue;
            };
            let pending = receipts.remove(index);
            ready.push((
                Receipt {
                    event_id: pending.event,
                    sender: pending.sender,
                    outcome: outcome.into(),
                },
                pending.stop,
            ));
        }
        ready.reverse();
        ready
    }
}
impl Drop for CardHost {
    fn drop(&mut self) {
        self.finish(CardState::Unknown);
    }
}

pub(super) struct Controller {
    sender: Option<native::Sender>,
    card: Option<CardHost>,
    messages: Arc<super::messages::Outbox>,
    text: hagency_runtime::live_text::LiveText,
    /// The card belongs to a turn nobody requested. No dispatch runs for it
    /// on the server, so an action on it is not checked against one, and the
    /// only action it takes is Stop.
    own_turn: bool,
}
/// Pauses between attempts to open the Agent device for a run card: 20 s,
/// 60 s, 180 s, then every 6 minutes, which stays under the homeserver's
/// refill of about one login per 5.5 minutes.
pub(in crate::console) const DEVICE_RETRY_FIRST: Duration = Duration::from_secs(20);
pub(in crate::console) const DEVICE_RETRY_MAX: Duration = Duration::from_secs(360);
/// Opens what a shared run's card needs. A device that is not ready yet is
/// asked for again while the run lasts, so a long run still gets its Stop and
/// its added instructions. Each attempt has `wait`; the pauses between
/// attempts grow as above. `None` once `ended` reports the run over; dropping
/// the future ends the waiting too.
pub(in crate::console) async fn open_while_running<T, E, F, Fut>(
    wait: Duration,
    mut open: F,
    ended: impl Fn() -> bool,
) -> Option<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let mut pause = DEVICE_RETRY_FIRST;
    loop {
        if let Ok(Ok(opened)) = tokio::time::timeout(wait, open()).await {
            return Some(opened);
        }
        tokio::time::sleep(pause).await;
        if ended() {
            return None;
        }
        pause = (pause * 3).min(DEVICE_RETRY_MAX);
    }
}
pub(super) fn optional_card(
    dispatch: &inbox::Dispatch,
    execution: &str,
    owner: &str,
    runtime: &str,
) -> Option<Card> {
    match Card::new(dispatch, execution, owner, runtime) {
        Ok(card) => Some(card),
        Err(code) => {
            tracing::warn!(code, "Run continues without its optional control card");
            None
        }
    }
}
impl Controller {
    pub(super) fn new(sender: native::Sender, card: Card, root: &Path) -> Result<Self, ()> {
        let card = CardHost::with_messages(card, root)?;
        Ok(Self {
            sender: Some(sender),
            messages: card.messages().ok_or(())?,
            text: card.live_text(),
            card: Some(card),
            own_turn: false,
        })
    }
    pub(super) fn messages_only(route: super::messages::Route, root: &Path) -> Result<Self, ()> {
        let messages = Arc::new(super::messages::Outbox::open_route(root, route)?);
        let text = hagency_runtime::live_text::LiveText::with_messages(messages.clone());
        Ok(Self { sender: None, card: None, messages, text, own_turn: false })
    }
    /// Delivery for a turn nobody requested (one the native CLI started by
    /// itself, or one the host started for a timer): every message is
    /// recorded as a report on `route`, the route of the run the session
    /// last answered.
    ///
    /// With `control` the turn also gets a card of its own on the message
    /// of that run, so the room sees that the Agent is working and the
    /// requester of that run or the owner can stop it. Without it there is
    /// no card and nobody can stop the turn from the room.
    pub(super) fn self_started(
        route: super::messages::Route,
        root: &Path,
        turn: &str,
        control: Option<(native::Sender, Card)>,
    ) -> Result<Self, ()> {
        let messages = Arc::new(super::messages::Outbox::open_route(root, route)?);
        let text = hagency_runtime::live_text::LiveText::with_messages(Arc::new(
            super::messages::SelfStartedReports::new(messages.clone(), turn),
        ));
        let (sender, card) = match control {
            Some((sender, card)) => {
                // The card shows the turn's live text; what is settled goes
                // out as reports, not through an outbox of the card's own.
                let mut card = CardHost::new(card);
                card.text = text.clone();
                (Some(sender), Some(card))
            }
            None => (None, None),
        };
        Ok(Self { sender, card, messages, text, own_turn: true })
    }
    pub(super) fn finish(&self, state: CardState) {
        if let Some(card) = &self.card { card.finish(state); }
    }
    pub(super) fn live_text(&self) -> hagency_runtime::live_text::LiveText {
        self.text.clone()
    }
    pub(super) async fn serve<T: Transport>(
        &self,
        transport: &T,
        lease: &LeaseRef,
        config: &StartConfig,
        prepared: &inbox::Prepared,
        mut cancel: watch::Receiver<bool>,
    ) {
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while self.sender.as_ref().is_some_and(|sender| !sender.is_active()) {
            tokio::select! { _ = canceled(&mut cancel) => return, _ = tick.tick() => {} }
        }
        // The card needs the Agent's device. One that is not ready yet is
        // asked for again while the turn runs, so a long turn still gets its
        // Stop. A new grant is a Matrix login and the homeserver limits
        // those, so the pauses grow.
        let mut pause = DEVICE_RETRY_FIRST;
        let device = loop {
            match tokio::time::timeout(
                Duration::from_secs(20),
                e2ee::device(transport, lease, config, &mut cancel),
            )
            .await
            {
                Ok(Ok(device)) => break device,
                Ok(Err(RuntimeError::Stopped)) => return,
                _ => {}
            }
            tokio::select! { _ = canceled(&mut cancel) => return, _ = tokio::time::sleep(pause) => {} }
            pause = (pause * 3).min(DEVICE_RETRY_MAX);
        };
        // A damaged optional control card must not discard the independent
        // message outbox; its own scope and authorization are checked below.
        if let Some(card) = &self.card { let _ = card.open(device.clone()); }
        loop {
            tokio::select! { _ = canceled(&mut cancel) => return, _ = tick.tick() => {} }
            if let Some(card) = &self.card {
                card.drain_receipts(false);
                let _ = card.publish().await;
            }
            if self.messages.next().ok().flatten().is_some() {
                let _ = send_personal_message(transport, lease, &prepared.dispatch,
                    &prepared.execution_id, &self.messages, &device, &mut cancel).await;
            }
            let (Some(card), Some(sender)) = (&self.card, &self.sender) else { continue; };
            if card.pending_receipts() >= 16 {
                continue;
            }
            for (received, action) in card.actions().await.unwrap_or_default() {
                // A requested run's action needs its dispatch still running
                // on the server. A turn nobody requested has none: the card
                // itself says who may act (`Card::permits`, checked on the
                // authenticated sender), and it takes Stop only.
                if !self.own_turn
                    && !fresh_running(
                        transport,
                        lease,
                        &prepared.dispatch,
                        &prepared.execution_id,
                        &mut cancel,
                    )
                    .await
                {
                    return;
                }
                let (action, stop) = match action {
                    // Words added to such a turn would be a request nobody
                    // admitted, run under the confirmation the turn recorded
                    // for itself. They are refused; the app keeps the text.
                    Action::Steer { .. } if self.own_turn => {
                        let _ = card.receipt(
                            &received.event_id,
                            &received.sender,
                            "unsupported",
                            false,
                        );
                        continue;
                    }
                    Action::Steer { text } => (native::Action::Steer { text }, false),
                    Action::Interrupt {} => (native::Action::Interrupt, true),
                    Action::Queue { .. } => {
                        let _ = card.receipt(
                            &received.event_id,
                            &received.sender,
                            "unsupported",
                            false,
                        );
                        continue;
                    }
                };
                match sender.submit(action) {
                    Ok(submission) => card.track(
                        received.event_id,
                        received.sender,
                        stop,
                        submission.receipt,
                        outcome_name,
                    ),
                    Err(error) => {
                        let _ = card.receipt(
                            &received.event_id,
                            &received.sender,
                            if error == native::SubmitError::Busy {
                                "busy"
                            } else {
                                "unavailable"
                            },
                            stop,
                        );
                    }
                }
            }
        }
    }
    pub(super) async fn flush_messages<T: Transport>(
        &self, transport: &T, lease: &LeaseRef, config: &StartConfig,
        prepared: &inbox::Prepared, cancel: &mut watch::Receiver<bool>,
    ) -> Result<(), ()> {
        let messages = &self.messages;
        if messages.next()?.is_none() { return Ok(()); }
        let device = e2ee::device(transport, lease, config, cancel).await.map_err(|_| ())?;
        while messages.next()?.is_some() {
            send_personal_message(transport, lease, &prepared.dispatch, &prepared.execution_id,
                messages, &device, cancel).await?;
        }
        Ok(())
    }
}
fn outcome_name(outcome: NativeOutcome) -> &'static str {
    match outcome {
        NativeOutcome::Accepted => "accepted",
        NativeOutcome::Rejected => "rejected",
        NativeOutcome::Unsupported => "unsupported",
        NativeOutcome::InProgress => "in_progress",
        NativeOutcome::Busy => "busy",
        NativeOutcome::Unavailable => "unavailable",
        NativeOutcome::Unknown => "unknown",
    }
}

/// The caller supplies only device-authenticated, current-member events. Use
/// the original running card only to validate the old action's exact binding;
/// no closed card can acquire native authority again.
fn settle_closed_action(
    path: &Path,
    record: &mut Record,
    event: &str,
    sender: &str,
    content: &serde_json::Value,
) -> bool {
    let Some(card_event) = record.event.as_deref() else {
        return false;
    };
    if record.card.state.active()
        || record
            .original
            .receive(card_event, sender, content)
            .is_none()
        || record
            .card
            .action_receipts
            .iter()
            .chain(record.card.last_action.iter())
            .any(|receipt| receipt.event_id == event && receipt.sender == sender)
    {
        return false;
    }
    // A successful first durable claim proves that no host claimed this event
    // for a native write. An existing claim (or IO uncertainty) proves no such
    // thing, even after a restart, so it must remain unknown.
    let outcome = if claim(path, event) {
        "unavailable"
    } else {
        "unknown"
    };
    record.card.record_receipt(Receipt {
        event_id: event.into(),
        sender: sender.into(),
        outcome: outcome.into(),
    });
    record.card.revision += 1;
    true
}

async fn close_actions(
    device: &e2ee::AgentDevice,
    path: &Path,
    record: &mut Record,
) -> Result<bool, ()> {
    let Some(event) = record.event.clone() else {
        return Ok(true);
    };
    // Drain the bounded inbox, including an action requeued by a cancelled
    // membership lookup. New arrivals wait for the next grace-period pass.
    for _ in 0..16 {
        let actions =
            tokio::time::timeout(IO_WAIT, device.run_actions(&record.card.room_id, &event))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
        let full = actions.len() == 4;
        let mut changed = false;
        for received in actions {
            changed |= settle_closed_action(
                path,
                record,
                &received.event_id,
                &received.sender,
                &received.content,
            );
        }
        if changed {
            save(path, record)?;
        }
        if !full {
            break;
        }
    }
    Ok(!device.run_actions_pending(&record.card.room_id, &event))
}

fn may_forget_closed_record(record: &Record, drained: bool, at: i64) -> bool {
    drained
        && !record.card.state.active()
        && at.saturating_sub(record.closed_at_ms.unwrap_or(i64::MAX)) >= CLOSED_RECEIPT_GRACE_MS
}

/// A device that a flush of run records publishes them with.
trait FlushDevice: Clone {
    fn revoked(&self) -> bool;
}
impl FlushDevice for Arc<e2ee::AgentDevice> {
    fn revoked(&self) -> bool {
        self.is_revoked()
    }
}
/// A flush under way of the run records of one directory, which all the
/// Agent's devices on this computer share.
struct Flush<D> {
    /// A record there became due during the pass under way.
    again: bool,
    /// The newest device not revoked that asked for a flush meanwhile: the
    /// flush goes on with it from its next pass.
    device: Option<D>,
}
/// The flushes under way, by directory.
struct Flushes<D>(StdMutex<BTreeMap<PathBuf, Flush<D>>>);
impl<D: FlushDevice> Flushes<D> {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<PathBuf, Flush<D>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Whether a flush of the run records in `directory` starts now, with
    /// `device`: none is under way. One that is under way passes over its
    /// directory once more before it ends (`again`), so a record that became
    /// due after its pass read past it, as a run's end saved meanwhile
    /// (`CardHost::finish`), is published by that flush and does not wait
    /// for the next one; and it goes on with `device` unless that is revoked,
    /// so a flush of a device revoked meanwhile does not end with records
    /// that a newer device can publish.
    fn begin(&self, directory: &Path, device: &D) -> bool {
        let mut flushes = self.lock();
        match flushes.get_mut(directory) {
            Some(flush) => {
                flush.again = true;
                if !device.revoked() {
                    flush.device = Some(device.clone());
                }
                false
            }
            None => {
                flushes.insert(
                    directory.to_owned(),
                    Flush {
                        again: false,
                        device: None,
                    },
                );
                true
            }
        }
    }
    /// At the start of a pass of the flush of `directory`, which passed with
    /// `device` so far: the device it passes with now, the newest that asked
    /// for a flush meanwhile (`begin`), or `device`. None: that is revoked,
    /// and the flush has given its directory up, under the same lock, so a
    /// device that asks later starts a flush of its own.
    fn pass(&self, directory: &Path, device: D) -> Option<D> {
        let mut flushes = self.lock();
        let flush = flushes.get_mut(directory)?;
        flush.again = false;
        let device = flush.device.take().unwrap_or(device);
        if device.revoked() {
            flushes.remove(directory);
            return None;
        }
        Some(device)
    }
    /// At the end of a pass of the flush of `directory` that left nothing
    /// pending: whether the flush ends. It ends, and gives its directory up,
    /// unless a record there became due during the pass (`begin`): then it
    /// passes once more. Both under one lock, so a device that asks later
    /// starts a flush of its own.
    fn ends(&self, directory: &Path) -> bool {
        let mut flushes = self.lock();
        if flushes.get(directory).is_some_and(|flush| flush.again) {
            return false;
        }
        flushes.remove(directory);
        true
    }
}
/// Passes over the run records in `directory`, which `Flushes::begin` gave
/// this flush of `flushes`, with `device` or the newest device that asked
/// for a flush since (`Flushes::pass`), until none is left pending, or until
/// that device is revoked. Each record that no run holds (`ACTIVE`) is
/// closed and saved, and `settle` publishes it with that device and says
/// whether it is still pending. Records left pending are passed over again
/// after a pause that grows to 16 seconds.
async fn flush<D: FlushDevice, S, F>(
    flushes: &Flushes<D>,
    directory: &Path,
    mut device: D,
    mut settle: S,
) where
    S: FnMut(D, PathBuf, Record) -> F,
    F: std::future::Future<Output = bool>,
{
    // Gives the directory up however the flush ends: cancelled or failed. A
    // flush that ends by `Flushes::pass` or `Flushes::ends` has given it up
    // already.
    struct Guard<'a, G>(Option<(&'a Flushes<G>, &'a Path)>);
    impl<G> Drop for Guard<'_, G> {
        fn drop(&mut self) {
            if let Some((flushes, directory)) = self.0 {
                flushes
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(directory);
            }
        }
    }
    let mut guard = Guard(Some((flushes, directory)));
    for attempt in 0_u64.. {
        let Some(current) = flushes.pass(directory, device) else {
            guard.0 = None;
            return;
        };
        device = current;
        let mut paths: Vec<_> = std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .collect();
        paths.sort();
        let mut pending = false;
        for path in paths {
            if ACTIVE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&path)
            {
                continue;
            }
            let Ok(mut record) = read(&path) else {
                continue;
            };
            if record.card.state.active() {
                record.card.state = CardState::Unknown;
                record.card.revision += 1;
            }
            record.closed_at_ms.get_or_insert_with(wall_ms);
            if save(&path, &record).is_err() {
                pending = true;
                continue;
            }
            pending |= settle(device.clone(), path, record).await;
        }
        if pending {
            tokio::time::sleep(Duration::from_secs(1 << attempt.min(4))).await;
        } else if flushes.ends(directory) {
            guard.0 = None;
            return;
        }
    }
}

/// Recover interrupted hosts without replaying any action. Retry original
/// card/edit transactions, including when the previous HTTP reply was lost.
pub(in crate::console) fn device_ready(device: Arc<e2ee::AgentDevice>) {
    let directory = directory(&device);
    if !FLUSHING.begin(&directory, &device) {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        FLUSHING.lock().remove(&directory);
        return;
    };
    runtime.spawn(async move {
        // Keep already received but unchecked events recoverable beyond the
        // arrival grace. Network/membership failures are retried with capped
        // backoff; no native process or admission slot remains attached here.
        flush(
            &FLUSHING,
            &directory,
            device,
            |device, path, mut record| async move {
                let actions = close_actions(&device, &path, &mut record).await;
                if publish(&device, &mut record).await.is_ok()
                    && may_forget_closed_record(&record, actions == Ok(true), wall_ms())
                {
                    forget(&path);
                    return false;
                }
                let _ = save(&path, &record);
                true
            },
        )
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn a_card_device_that_is_not_ready_is_asked_for_again_with_growing_pauses() {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let began = tokio::time::Instant::now();
        let opened = open_while_running(
            Duration::from_secs(10),
            || {
                let call = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async move {
                    match call {
                        // Never answers: the attempt's own limit ends it.
                        0 => std::future::pending::<Result<u8, ()>>().await,
                        1 => Err(()),
                        _ => Ok(7),
                    }
                }
            },
            || false,
        )
        .await;
        assert_eq!(opened, Some(7));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
        // 10 s attempt limit and a 20 s pause, then a refusal and a 60 s pause.
        assert_eq!(began.elapsed(), Duration::from_secs(90));
    }
    #[tokio::test(start_paused = true)]
    async fn waiting_for_a_card_device_ends_with_the_run() {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let opened = open_while_running(
            Duration::from_secs(10),
            || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async { Err::<u8, ()>(()) }
            },
            || true,
        )
        .await;
        assert_eq!(opened, None);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
    #[test]
    fn closed_card_receipts_distinguish_unseen_actions_from_uncertain_native_claims() {
        let directory =
            hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = directory.path().join("cards/late.json");
        let original = crate::agent_run_controls::tests::card();
        let sender = original.requester.clone();
        let content = original
            .action_content(
                "$card",
                &sender,
                Action::Steer {
                    text: "late draft".into(),
                },
            )
            .unwrap();
        let mut record = Record {
            card: original.clone(),
            original,
            event: Some("$card".into()),
            published: Some(1),
            closed_at_ms: Some(wall_ms()),
        };
        record.card.state = CardState::Completed;
        record.card.revision = 1;
        save(&path, &record).unwrap();
        assert!(claim(&path, "$uncertain"));
        assert!(settle_closed_action(
            &path,
            &mut record,
            "$late",
            &sender,
            &content
        ));
        assert_eq!(
            record.card.last_action.as_ref().unwrap().outcome,
            "unavailable"
        );
        assert!(settle_closed_action(
            &path,
            &mut record,
            "$uncertain",
            &sender,
            &content
        ));
        assert_eq!(record.card.last_action.as_ref().unwrap().outcome, "unknown");
        let revision = record.card.revision;
        assert!(!settle_closed_action(
            &path,
            &mut record,
            "$late",
            &sender,
            &content
        ));
        let mut forged = content.clone();
        forged["executionId"] = serde_json::json!("other-execution");
        assert!(!settle_closed_action(
            &path,
            &mut record,
            "$other",
            &sender,
            &forged
        ));
        assert!(!settle_closed_action(
            &path,
            &mut record,
            "$other",
            "@stranger:test",
            &content
        ));
        assert_eq!(record.card.revision, revision);
        assert_eq!(record.card.state, CardState::Completed);
        assert!(record.original.same_identity(&record.card));
        save(&path, &record).unwrap();
        let recovered = read(&path).unwrap();
        assert_eq!(recovered.card.action_receipts.len(), 2);
        assert_eq!(recovered.closed_at_ms, record.closed_at_ms);
    }

    #[test]
    fn expired_arrival_grace_keeps_unchecked_actions_until_membership_recovers() {
        let directory =
            hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = directory.path().join("cards/pending-membership.json");
        let original = crate::agent_run_controls::tests::card();
        let sender = original.requester.clone();
        let content = original
            .action_content(
                "$card",
                &sender,
                Action::Steer {
                    text: "still waiting for membership".into(),
                },
            )
            .unwrap();
        let mut record = Record {
            card: original.clone(),
            original,
            event: Some("$card".into()),
            published: Some(1),
            closed_at_ms: Some(1),
        };
        record.card.state = CardState::Completed;
        record.card.revision = 1;
        save(&path, &record).unwrap();
        let later = CLOSED_RECEIPT_GRACE_MS + 100_000;
        // run_actions can return no checked actions while its cancelled or
        // failed membership checks are requeued. That is not a drained inbox.
        assert!(!may_forget_closed_record(&record, false, later));
        record = read(&path).unwrap();
        assert!(settle_closed_action(
            &path,
            &mut record,
            "$delayed",
            &sender,
            &content
        ));
        assert_eq!(
            record.card.last_action.as_ref().unwrap().outcome,
            "unavailable"
        );
        assert!(may_forget_closed_record(&record, true, later));
    }
    /// Runtime steps reach the card the room sees: the current step and the
    /// count ride in the card content, bounded, and the card still validates.
    #[test]
    fn live_steps_ride_in_the_published_card() {
        let text = hagency_runtime::live_text::LiveText::default();
        assert_eq!(live_progress(&text, None), None);
        text.step("running gh pr create --fill");
        text.step(&"x".repeat(1000));
        let mut card = crate::agent_run_controls::tests::card();
        card.progress = live_progress(&text, None);
        let progress = card.progress.clone().unwrap();
        assert_eq!(progress.steps, 2);
        assert!(progress.step.len() <= crate::agent_run_controls::MAX_STEP_BYTES);
        card.validate().unwrap();
        let content = card.content();
        let back = Card::from_content(&content).unwrap();
        assert_eq!(back.progress, Some(progress));
    }
    #[test]
    fn ending_during_authority_recheck_settles_every_staged_unwritten_action() {
        let card = crate::agent_run_controls::tests::card();
        let host = CardHost::new(card.clone());
        host.stage("$first", &card.requester, false);
        host.stage("$second", &card.requester, true);
        let (send, receive) = tokio::sync::oneshot::channel();
        host.track(
            "$first".into(),
            card.requester,
            false,
            receive,
            outcome_name,
        );
        send.send(NativeOutcome::Accepted).unwrap();
        let results = host.ready_receipts(true);
        assert_eq!(results.len(), 2);
        assert!(
            results
                .iter()
                .any(|(r, _)| r.event_id == "$first" && r.outcome == "accepted")
        );
        assert!(
            results
                .iter()
                .any(|(r, stop)| r.event_id == "$second" && r.outcome == "unavailable" && *stop)
        );
    }
    #[tokio::test]
    async fn completion_drains_every_unsent_control_without_claiming_uncertain_writes_failed() {
        let mut card = crate::agent_run_controls::tests::card();
        let scope = hagency_agent_local::Scope {
            agent: "agent".into(),
            binding: "binding".into(),
            room: card.room_id.clone(),
            requester: card.requester.clone(),
            thread: card.thread_root.clone(),
        };
        let (sender, inbox) = native::channel(&scope, "dispatch", "execution").unwrap();
        let mut stream = inbox.claim(&scope, "dispatch", "execution").unwrap();
        stream.activate();
        let host = CardHost::new(card.clone());
        for n in 0..3 {
            let receipt = sender
                .submit(native::Action::Steer {
                    text: format!("append {n}"),
                })
                .unwrap();
            host.track(
                format!("$append-{n}"),
                card.requester.clone(),
                false,
                receipt.receipt,
                outcome_name,
            );
        }
        let (uncertain, receiver) = tokio::sync::oneshot::channel::<NativeOutcome>();
        host.track(
            "$already-writing".into(),
            card.requester.clone(),
            false,
            receiver,
            outcome_name,
        );
        assert!(host.ready_receipts(false).is_empty());
        // The model completed without claiming these three pending writes.
        drop(stream);
        let outcomes = host.ready_receipts(true);
        assert_eq!(outcomes.len(), 4);
        for (receipt, _) in outcomes {
            card.record_receipt(receipt);
        }
        assert_eq!(
            card.action_receipts
                .iter()
                .filter(|r| r.outcome == "unavailable")
                .count(),
            3
        );
        assert_eq!(card.action_receipts.last().unwrap().outcome, "unknown");
        assert!(uncertain.is_closed());
        card.state = CardState::Completed;
        card.validate().unwrap();
        let restored = Card::from_content(&card.content()).unwrap();
        assert_eq!(
            restored.action_receipts.len(),
            4,
            "one card edit retains every raced acknowledgement"
        );
        assert_eq!(host.pending_receipts(), 0);
    }
    #[test]
    fn invalid_optional_card_does_not_require_a_runtime_control_channel() {
        let mut dispatch: inbox::Dispatch = serde_json::from_value(serde_json::json!({
            "id":"dispatch","bindingId":"binding","agentId":"agent", "eventId":"$trigger", "roomId":"!room:test",
            "requesterMxid":"@owner:test","threadRoot":"!room:test","body":"original answer wanted", "state":"running",
            "bindingGeneration":1,"dispatchEpoch":1,"dispatchDeviceId":"device","executionId":"execution","outcome":null
        })).unwrap();
        assert!(optional_card(&dispatch, "execution", "@owner:test", "claude").is_some());
        dispatch.thread_root = "unsupported presentation root".into();
        assert!(optional_card(&dispatch, "execution", "@owner:test", "claude").is_none());
        assert_eq!(dispatch.body, "original answer wanted");
    }
    #[test]
    fn agent_requester_has_message_delivery_without_control_authority() {
        let dispatch: inbox::Dispatch = serde_json::from_value(serde_json::json!({
            "id":"dispatch","bindingId":"binding","agentId":"agent", "eventId":"$trigger", "roomId":"!room:test",
            "requesterMxid":"@_hagency_agt_test:test","threadRoot":"$thread:test","body":"question", "state":"running",
            "bindingGeneration":1,"dispatchEpoch":1,"dispatchDeviceId":"device","executionId":"execution","outcome":null
        })).unwrap();
        assert!(optional_card(&dispatch, "execution", "@owner:test", "claude").is_none());
        let directory = tempfile::tempdir().unwrap();
        let route = super::super::messages::Route::personal(&dispatch, "execution").unwrap();
        let controller = Controller::messages_only(route, directory.path()).unwrap();
        assert!(controller.card.is_none());
        assert!(controller.sender.is_none());
        assert!(controller.live_text().message("claude:one", "progress").unwrap());
        assert_eq!(controller.messages.next().unwrap().unwrap().text, "progress");
        controller.finish(CardState::Completed);
    }
    #[test]
    fn durable_action_claim_is_unique_across_reopening_and_concurrent_delivery() {
        let directory =
            hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = directory.path().join("run.json");
        let accepted = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| claim(&path, "$same-event")))
                .collect();
            workers
                .into_iter()
                .filter_map(|worker| worker.join().ok())
                .filter(|accepted| *accepted)
                .count()
        });
        assert_eq!(accepted, 1);
        assert!(!claim(&path, "$same-event"));
        assert!(claim(&path, "$new-explicit-action"));
    }
    /// A device of the tests' flushes: its name, and whether it is revoked.
    #[derive(Clone, Debug)]
    struct TestDevice(&'static str, Arc<std::sync::atomic::AtomicBool>);
    impl TestDevice {
        fn new(name: &'static str) -> Self {
            Self(name, Default::default())
        }
        fn revoke(&self) {
            self.1.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    impl FlushDevice for TestDevice {
        fn revoked(&self) -> bool {
            self.1.load(std::sync::atomic::Ordering::Acquire)
        }
    }
    /// A record of a published run card that says `state`, edited
    /// `revision` times.
    fn published_record(state: CardState, revision: u64) -> Record {
        let original = crate::agent_run_controls::tests::card();
        let mut record = Record {
            card: original.clone(),
            original,
            event: Some("$card".into()),
            published: Some(0),
            closed_at_ms: None,
        };
        (record.card.state, record.card.revision) = (state, revision);
        record
    }
    /// What each step of a flush settled: the device, the record's file
    /// name, and the state its card says.
    type Settled = Arc<StdMutex<Vec<(&'static str, String, CardState)>>>;
    fn settled(settled: &Settled, device: &TestDevice, path: &Path, record: &Record) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        settled
            .lock()
            .unwrap()
            .push((device.0, name, record.card.state));
    }
    /// A run that ends while a flush of its directory is under way, after
    /// that flush's pass read past its record (still held by the run), is
    /// published by that flush: the pass is followed by one more, not left
    /// to the next flush, which may come only with the next run or a
    /// restart.
    #[tokio::test]
    async fn a_run_that_ends_during_a_flush_pass_is_published_by_that_flush() {
        let directory =
            hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let cards = directory.path().join("runs.d");
        // A run that goes on, read first, and one that ended before.
        let running = cards.join("a.json");
        save(&running, &published_record(CardState::Running, 0)).unwrap();
        save(
            &cards.join("b.json"),
            &published_record(CardState::Failed, 1),
        )
        .unwrap();
        ACTIVE.lock().unwrap().insert(running.clone());
        let (flushes, device) = (Flushes(Default::default()), TestDevice::new("device"));
        assert!(flushes.begin(&cards, &device));
        let published = Settled::default();
        flush(&flushes, &cards, device, |device, path, record| {
            let (flushes, published, running) = (&flushes, published.clone(), running.clone());
            async move {
                if path.ends_with("b.json") {
                    // The run ends now, as `CardHost::finish` does: its
                    // end is saved, the run lets its record go, and its
                    // `device_ready` finds this flush under way.
                    save(&running, &published_record(CardState::Completed, 1)).unwrap();
                    ACTIVE.lock().unwrap().remove(&running);
                    assert!(!flushes.begin(running.parent().unwrap(), &device));
                }
                settled(&published, &device, &path, &record);
                // Published and done with, as a record past its grace is.
                forget(&path);
                false
            }
        })
        .await;
        assert_eq!(
            *published.lock().unwrap(),
            [
                ("device", "b.json".to_owned(), CardState::Failed),
                ("device", "a.json".to_owned(), CardState::Completed),
            ]
        );
        // The flush has given its directory up: the next one starts anew.
        assert!(!flushes.lock().contains_key(&cards));
        assert!(flushes.begin(&cards, &TestDevice::new("next")));
        assert!(flushes.ends(&cards));
    }
    /// The Agent's device is revoked while a flush of its run records is
    /// under way, and the newer device that replaces it asks for a flush:
    /// the flush goes on with the newer device, and publishes the records
    /// it could not, not leaving them to the newer device's next run or a
    /// restart. A revoked device that asks after does not take its place.
    #[tokio::test(start_paused = true)]
    async fn a_flush_goes_on_with_the_newer_device_of_a_revoked_one() {
        let directory =
            hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let cards = directory.path().join("runs.d");
        for name in ["a.json", "b.json"] {
            save(&cards.join(name), &published_record(CardState::Failed, 1)).unwrap();
        }
        let (old, new) = (TestDevice::new("old"), TestDevice::new("new"));
        let flushes = Flushes(Default::default());
        assert!(flushes.begin(&cards, &old));
        let steps = Settled::default();
        flush(&flushes, &cards, old.clone(), |device, path, record| {
            let (flushes, steps, old, new) = (&flushes, steps.clone(), old.clone(), new.clone());
            let cards = path.parent().unwrap().to_owned();
            async move {
                if device.0 == "old" && path.ends_with("a.json") {
                    // The old device is revoked, and the newer one
                    // asks for a flush, as a new device does when it
                    // opens.
                    old.revoke();
                    assert!(!flushes.begin(&cards, &new));
                }
                if device.0 == "new" && path.ends_with("a.json") {
                    // A run of the old device ends, and a third record
                    // is due: the revoked device asks for a flush too.
                    save(
                        &cards.join("c.json"),
                        &published_record(CardState::Interrupted, 1),
                    )
                    .unwrap();
                    assert!(!flushes.begin(&cards, &old));
                }
                settled(&steps, &device, &path, &record);
                // A revoked device publishes nothing.
                if device.revoked() {
                    return true;
                }
                forget(&path);
                false
            }
        })
        .await;
        let steps = steps.lock().unwrap().clone();
        assert_eq!(
            steps,
            [
                ("old", "a.json".to_owned(), CardState::Failed),
                ("old", "b.json".to_owned(), CardState::Failed),
                ("new", "a.json".to_owned(), CardState::Failed),
                ("new", "b.json".to_owned(), CardState::Failed),
                ("new", "c.json".to_owned(), CardState::Interrupted),
            ]
        );
        assert!(!flushes.lock().contains_key(&cards));
        // A flush of a revoked device that no newer one asked to go on with
        // ends, and gives its directory up.
        save(
            &cards.join("d.json"),
            &published_record(CardState::Failed, 1),
        )
        .unwrap();
        assert!(flushes.begin(&cards, &old));
        let none = Settled::default();
        flush(&flushes, &cards, old.clone(), |device, path, record| {
            settled(&none, &device, &path, &record);
            async { true }
        })
        .await;
        assert!(none.lock().unwrap().is_empty());
        assert!(!flushes.lock().contains_key(&cards));
        assert!(cards.join("d.json").exists());
    }
    #[test]
    fn recovery_keeps_original_identity_revision_and_partial_output() {
        let directory =
            hagency_platform::legacy_writer::test_support::initialized_tempdir().unwrap();
        let path = directory.path().join("cards/run.json");
        let original = crate::agent_run_controls::tests::card();
        let mut record = Record {
            card: original.clone(),
            original,
            event: Some("$card".into()),
            published: Some(0),
            closed_at_ms: None,
        };
        record.card.state = CardState::Unknown;
        record.card.revision = 1;
        record.card.preview = "partial response".into();
        save(&path, &record).unwrap();
        let recovered = read(&path).unwrap();
        assert_eq!(recovered.card.state, CardState::Unknown);
        assert_eq!(recovered.card.preview, "partial response");
        assert_eq!(recovered.original.revision, 0);
        record.card.owner = "@substituted:test".into();
        save(&path, &record).unwrap();
        assert!(read(&path).is_err());
        record.card = record.original.clone();
        record.published = Some(100);
        save(&path, &record).unwrap();
        assert!(read(&path).is_err());
    }
}
