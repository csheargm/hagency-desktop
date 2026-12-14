use super::*;
use hagency_runtime::{
    codex::session::{ObservationKind, ObservationSource, TurnResult, UsageEvidence},
    owned::{OwnedSession, SharedTextEvent},
};
mod antigravity;
mod antigravity_native_session;
pub use antigravity_native_session::SharedAntigravitySession;
mod claude;
mod octos;
mod octos_native_session;
pub use octos_native_session::SharedOctosSession;
mod native_session;
pub use native_session::SharedNativeSession;
mod claude_native_session;
pub use claude_native_session::SharedClaudeSession;

enum Source {
    Codex(ObservationSource),
    Claude(hagency_runtime::claude::session::ObservationSource),
    Octos(hagency_runtime::octos::session::ObservationSource),
    Antigravity(hagency_runtime::owned::AntigravityObservationSource),
}
impl Source {
    fn is_retired(&self) -> bool {
        match self {
            Self::Codex(s) => s.is_retired(),
            Self::Claude(s) => s.is_retired(),
            Self::Octos(s) => s.is_retired(),
            Self::Antigravity(s) => s.is_retired(),
        }
    }
}
enum Usage {
    Codex(UsageEvidence),
    Claude(hagency_runtime::claude::session::UsageEvidence),
    Octos(hagency_runtime::octos::session::UsageEvidence),
    Antigravity(hagency_runtime::owned::AntigravityUsageEvidence),
}

/// Bounded, original-process capture. Numerical usage is never accepted without
/// an exact runtime source and contiguous accepted event sequence.
pub struct SharedCallSink {
    custody: SharedCallCustody,
    source: Source,
    sequence: u64,
    clean: bool,
    terminal: Option<TurnResult>,
    usage: Option<Usage>,
    claude_result: Option<bool>,
    usage_unaccounted: bool,
    octos_idle: bool,
    output: String,
    output_overflow: bool,
    last_text_item: Option<String>,
}
impl SharedCallCustody {
    pub fn bind_turn(self, process: &OwnedSession) -> Result<SharedCallSink, Error> {
        let source = self.capture_source(process)?;
        Ok(self.capture(Source::Codex(source)))
    }
    /// Keep a durable call outcome even if the start acknowledgement could not
    /// be attached to an observation source. This grants no retry authority.
    pub async fn bind_started_turn(self, process: &OwnedSession) -> Result<SharedCallSink, Error> {
        match self.capture_source(process) {
            Ok(source) => Ok(self.capture(Source::Codex(source))),
            Err(error) => {
                self.finish_failed_start().await?;
                Err(error)
            }
        }
    }
    fn capture_source(&self, process: &OwnedSession) -> Result<ObservationSource, Error> {
        self.check_capture(process)?;
        let source = process
            .observation_source()
            .map_err(|_| Error::LocalAuthority)?;
        let expected = self
            .context_input_digest()
            .unwrap_or_else(|| self.work.body_digest.clone());
        if !self.sink.source().matches_input_digest(&expected)
            || !self
                .sink
                .source()
                .same(&process.shared_text_process_source())
            || !process.matches_observation_source(&source)
            || source.is_retired()
        {
            return Err(Error::LocalAuthority);
        }
        Ok(source)
    }
    fn capture(self, source: Source) -> SharedCallSink {
        let sequence = if matches!(source, Source::Claude(_)) {
            1
        } else {
            0
        };
        SharedCallSink {
            custody: self,
            source,
            sequence,
            clean: true,
            terminal: None,
            usage: None,
            claude_result: None,
            usage_unaccounted: false,
            octos_idle: false,
            output: String::new(),
            output_overflow: false,
            last_text_item: None,
        }
    }
}
impl SharedCallSink {
    fn append_text(&mut self, text: &str) {
        if self.output_overflow {
            return;
        }
        let remaining = MAX_SHARED_REPLY.saturating_sub(self.output.len());
        let mut end = text.len().min(remaining);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.output.push_str(&text[..end]);
        self.output_overflow = end < text.len();
    }
    pub fn work(&self) -> &SharedWorkItem {
        &self.custody.work
    }
    pub async fn observe(
        &mut self,
        event: SharedTextEvent,
    ) -> Result<Option<SharedWorkReceipt>, Error> {
        if !self.custody.sink.source().same(event.source())
            || !matches!(&self.source, Source::Codex(source) if event.observation().source() == source)
        {
            return Err(Error::LocalAuthority);
        }
        let o = event.observation();
        if o.sequence() != self.sequence.saturating_add(1) || self.terminal.is_some() {
            self.clean = false;
            return Err(Error::Conflict);
        }
        self.sequence = o.sequence();
        if let Some(text) = event.delta() {
            // Provider commentary and the final answer are distinct message
            // items. Keep their Markdown blocks separated without altering
            // incremental chunks belonging to the same item.
            if !text.is_empty() {
                if !self.output.is_empty() && self.last_text_item.as_deref() != event.text_item_id()
                {
                    self.append_text("\n\n");
                }
                self.last_text_item = event.text_item_id().map(str::to_owned);
                self.append_text(text);
            }
        }
        let write = match o.kind() {
            ObservationKind::Usage(e) => {
                self.usage = Some(Usage::Codex(e.clone()));
                true
            }
            ObservationKind::TurnEnded(result) => {
                self.terminal = Some(*result);
                if let Some(usage) = o.terminal_usage() {
                    self.usage = Some(Usage::Codex(usage.clone()));
                }
                true
            }
            ObservationKind::Tool(_) if event.is_authorized_tool() => false,
            ObservationKind::Invalidated | ObservationKind::Tool(_) => {
                self.clean = false;
                true
            }
            ObservationKind::Ignored => false,
        };
        if write {
            self.persist(false).await.map(Some)
        } else {
            Ok(None)
        }
    }
    /// No completion/usage is invented when authority, IO or task custody ends.
    /// Previously captured positive usage remains durably chargeable after logout.
    pub async fn record_unknown(&mut self) -> Result<SharedWorkReceipt, Error> {
        self.clean = false;
        self.persist(true).await
    }
    /// The store's single writer answers each command within two seconds, and
    /// another job can hold it longer (an admission while this turn runs).
    /// That made a turn with intact evidence end as unknown. Each record is
    /// keyed by its sequence and state, so a write whose answer was lost is
    /// found again, and a write still queued when its wait ended never runs.
    async fn persist(&self, forced_unknown: bool) -> Result<SharedWorkReceipt, Error> {
        let started = tokio::time::Instant::now();
        let mut attempts = 0u32;
        let result = patient(PERSIST_PATIENCE, || {
            attempts += 1;
            self.persist_once(forced_unknown)
        })
        .await;
        if attempts > 1 {
            tracing::info!(attempts, waited_ms = started.elapsed().as_millis() as u64, written = result.is_ok(),
                "Shared call record write waited for the store writer");
        }
        result
    }
    async fn persist_once(&self, forced_unknown: bool) -> Result<SharedWorkReceipt, Error> {
        let c = &self.custody;
        let child = c.call.scope.child.clone();
        let call = c.call.scope.target.clone();
        let binding = c.call.scope.binding.clone();
        let issued = c.call.scope.issued_revision;
        let registry = c.call.scope.registry.clone();
        let terminal = self.terminal.is_some() || forced_unknown;
        let complete = self.clean
            && !self.source.is_retired()
            && self.terminal.is_some()
            && !self.usage_unaccounted;
        let state = if forced_unknown || !self.clean {
            "unknown"
        } else {
            match self.terminal {
                Some(TurnResult::Completed) => "completed",
                Some(TurnResult::Failed | TurnResult::Interrupted) => "failed",
                _ => "unknown",
            }
        };
        let id = format!(
            "swo_{}",
            canonical::digest(
                &json!({"workId":c.work.id,"callId":call,"sequence":self.sequence,"forcedUnknown":forced_unknown,"state":state})
            )?
        );
        let usage = match self.usage.as_ref() {
            Some(Usage::Claude(evidence)) => ManagedUsageObservation::shared_claude_capture(
                format!("{id}_usage"),
                evidence,
                terminal,
                complete,
            ),
            Some(Usage::Octos(evidence)) => ManagedUsageObservation::shared_octos_capture(
                format!("{id}_usage"), evidence, terminal, complete,
            ),
            Some(Usage::Antigravity(evidence)) => {
                ManagedUsageObservation::shared_antigravity_capture(
                    format!("{id}_usage"),
                    evidence,
                    terminal,
                    complete,
                )
            }
            evidence => ManagedUsageObservation::shared_capture(
                format!("{id}_usage"),
                evidence.and_then(|e| match e {
                    Usage::Codex(e) => Some(e),
                    _ => None,
                }),
                terminal,
                complete,
                false,
            ),
        };
        let body =
            (state == "completed").then(|| bounded_reply(&self.output, self.output_overflow));
        let work = c.work.clone();
        let process = c.process_digest()?;
        let state = state.to_owned();
        registry
            .store
            .call(64 * 1024, move |db| {
                if original_call_changed(&db.db, &child, &binding, issued, &call)? {
                    return Err(Error::LocalAuthority);
                }
                let tx = db
                    .db
                    .transaction_with_behavior(TransactionBehavior::Immediate)?;
                if let Some(old) = tx
                    .query_row(
                        "SELECT payload FROM owner_shared_work_observations WHERE id=?1",
                        [&id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    return Ok(serde_json::from_str(&old)?);
                }
                let recorded = observations::usage(&tx, &child, &call, usage)?;
                let h = calls::history(&tx, &child, &call)?;
                let unrepresentable: bool = tx.query_row(
                    "SELECT unrepresentable_usage FROM owner_managed_calls WHERE id=?1",
                    [&call],
                    |r| r.get(0),
                )?;
                let retained = (!unrepresentable).then_some(h.known_consumed_tokens);
                let revision = revision(&tx)?;
                let mut receipt = SharedWorkReceipt {
                    version: 1,
                    observation_id: id.clone(),
                    work_id: work.id.clone(),
                    work_digest: canonical::digest(&serde_json::to_value(&work)?)?,
                    execution_id: work.execution_id.clone(),
                    call_id: call,
                    runtime_command_digest: work.runtime_command_digest.clone(),
                    process_digest: process.clone(),
                    ledger_revision: revision,
                    state,
                    known_consumed_tokens: recorded.known_consumed_tokens,
                    retained_tokens: retained,
                    usage_complete: recorded.usage_complete,
                    body_digest: body.as_deref().map(text_digest),
                    body,
                };
                // Escaping can make JSON larger than its UTF-8 body. Preserve
                // a labelled prefix and real terminal usage rather than lose
                // an otherwise completed answer.
                while serde_json::to_vec(&receipt)?.len() > 48 * 1024 {
                    let body = receipt.body.as_mut().ok_or(Error::Capacity)?;
                    let mut end = body.len() / 2;
                    while !body.is_char_boundary(end) {
                        end -= 1;
                    }
                    if end == 0 {
                        return Err(Error::Capacity);
                    }
                    *body = bounded_reply(&body[..end], true);
                    receipt.body_digest = Some(text_digest(body));
                }
                receipt.validate_for(&work, &process)?;
                let payload = canonical::encode(&serde_json::to_value(&receipt)?)?;
                let digest = canonical::digest(&serde_json::to_value(&receipt)?)?;
                bounded_row(&tx, "owner_shared_work_observations", "id", &id, 1_000_000)?;
                tx.execute(
                    "INSERT INTO owner_shared_work_observations VALUES(?1,?2,?3,?4,?5)",
                    params![id, work.id, payload, digest, revision],
                )?;
                tx.commit()?;
                Ok(receipt)
            })
            .await
    }
}
/// How long a call record write keeps retrying a busy or slow store writer.
const PERSIST_PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);
/// Repeat a store command only while the writer was busy or did not answer
/// in time; every other refusal is final at once.
async fn patient<T, F: std::future::Future<Output = Result<T, Error>>>(
    patience: std::time::Duration,
    mut attempt: impl FnMut() -> F,
) -> Result<T, Error> {
    let until = tokio::time::Instant::now() + patience;
    loop {
        match attempt().await {
            Err(Error::OutcomeUnknown | Error::Busy) if tokio::time::Instant::now() < until => {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            result => return result,
        }
    }
}
fn text_digest(v: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(v.as_bytes()))
}
fn original_call_changed(
    db: &Connection,
    child: &str,
    binding: &str,
    issued: u64,
    call: &str,
) -> Result<bool, Error> {
    let stored:Option<(String,u64)>=db.query_row("SELECT p.assignment_digest,p.issue_revision FROM owner_managed_call_pins p JOIN owner_managed_calls c ON c.id=p.call_id WHERE p.call_id=?1 AND c.child_id=?2",params![call,child],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    Ok(stored.is_none_or(|(b, i)| b != binding || i != issued))
}

const TRUNCATED_REPLY: &str = "\n\n[答复超过单条消息长度限制，以上内容已截断。]";
fn bounded_reply(text: &str, truncated: bool) -> String {
    if !truncated {
        return text.to_owned();
    }
    let mut end = text.len().min(MAX_SHARED_REPLY - TRUNCATED_REPLY.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned() + TRUNCATED_REPLY
}
#[cfg(test)]
mod patience_tests {
    use super::*;
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

    #[tokio::test]
    async fn a_write_waits_out_a_writer_held_longer_than_its_reply_bound() {
        let root = tempfile::tempdir().unwrap();
        let store = crate::DomainStore::start(
            crate::DomainRepository::open(&root.path().join("state")).unwrap(), 8).unwrap();
        let (held, release) = std::sync::mpsc::channel::<()>();
        let holder = {
            let store = store.clone();
            tokio::spawn(async move {
                // The writer stays inside this job for three seconds.
                let _ = store.call(1, move |_| {
                    let _ = release.recv_timeout(std::time::Duration::from_secs(3));
                    Ok(())
                }).await;
            })
        };
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let runs = Arc::new(AtomicUsize::new(0));
        let write = || {
            let runs = runs.clone();
            store.call(1, move |_| Ok(runs.fetch_add(1, Ordering::SeqCst) + 1))
        };
        assert!(matches!(write().await, Err(Error::OutcomeUnknown)), "one wait ends first");
        assert_eq!(patient(std::time::Duration::from_secs(10), write).await.unwrap(), 1,
            "the write runs once: the attempts whose wait ended never ran");
        drop(held);
        holder.await.unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let refusals = AtomicUsize::new(0);
        let refused = patient(std::time::Duration::from_secs(10), || {
            refusals.fetch_add(1, Ordering::SeqCst);
            async { Err::<(), _>(Error::LocalAuthority) }
        }).await;
        assert!(matches!(refused, Err(Error::LocalAuthority)));
        assert_eq!(refusals.load(Ordering::SeqCst), 1, "a final refusal is not repeated");
        let started = tokio::time::Instant::now();
        let stuck = patient(std::time::Duration::from_millis(500), || async { Err::<(), _>(Error::OutcomeUnknown) }).await;
        assert!(matches!(stuck, Err(Error::OutcomeUnknown)));
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "patience is bounded");
    }
}
