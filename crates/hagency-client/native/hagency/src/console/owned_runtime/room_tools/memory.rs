//! Room memory for one admitted dispatch: the injected block and the two Agent
//! tools. Reads and proposals only. This module has no way to write memory.
//! Encrypted rooms read encrypted timeline entries, filtered by sender power.
use super::{Source, e2ee::MemoryRoom};
use hagency_runtime::room_memory::{self as memory, Entry, MemoryOperation, Storage};
use hagency_runtime::room_memory_timeline::reduce_timeline;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) trait MemoryIo {
    async fn room(&self) -> Result<MemoryRoom, &'static str>;
    async fn post(&self, txn: &str, content: Value) -> Result<String, &'static str>;
    /// (dispatch id, request event id, agent id)
    fn identity(&self) -> (&str, &str, &str);
}
impl MemoryIo for Source {
    async fn room(&self) -> Result<MemoryRoom, &'static str> {
        let room = &self.gate.expected.room_id;
        self.authorize(Some(room)).await?;
        self.device.memory_room(room).await.map_err(|_| "memory_unavailable")
    }
    async fn post(&self, txn: &str, content: Value) -> Result<String, &'static str> {
        let room = &self.gate.expected.room_id;
        self.authorize(Some(room)).await?;
        self.device
            .post_memory_proposal(room, txn, content)
            .await
            .map_err(|_| "memory_propose_failed")
    }
    fn identity(&self) -> (&str, &str, &str) {
        let d = &self.gate.expected;
        (&d.id, &d.event_id, &d.agent_id)
    }
}

/// What an encrypted room's scan could not see: how many events could not be
/// decrypted or authenticated, and whether the scan stopped at a cap.
#[derive(Clone, Copy)]
struct Gaps {
    unreadable: usize,
    truncated: bool,
}

/// Current entries and, for an encrypted room, its [`Gaps`]. State in an
/// encrypted room is never consulted.
fn entries(room: &MemoryRoom) -> (Vec<Entry>, Option<Gaps>) {
    match memory::storage_for(room.encrypted) {
        Storage::State => (memory::reduce(&room.events), None),
        Storage::Timeline => {
            let view = reduce_timeline(&room.scan, &room.levels);
            let gaps = Gaps { unreadable: view.unreadable, truncated: view.truncated };
            (view.entries, Some(gaps))
        }
    }
}

/// The block for the next prompt. Anything unexpected means no block, never a
/// failed turn.
pub(super) async fn block<I: MemoryIo>(io: &I) -> Option<String> {
    let room = io.room().await.ok()?;
    let (list, gaps) = entries(&room);
    with_gaps(memory::render_block(&list), gaps)
}

/// An incomplete encrypted scan says so in the block itself, so the model does
/// not take the entries shown (or their absence) as all of the room's memory.
/// Without entries the note still comes, under the same data-only header.
fn with_gaps(block: Option<String>, gaps: Option<Gaps>) -> Option<String> {
    let Some(gaps) = gaps.filter(|g| g.unreadable > 0 || g.truncated) else { return block };
    let mut note = String::from("\n(Room memory may be incomplete:");
    if gaps.truncated {
        note.push_str(" older room events were not scanned;");
    }
    if gaps.unreadable > 0 {
        note.push_str(&format!(
            " {} room events could not be decrypted or authenticated, and any of them may be an entry;",
            gaps.unreadable
        ));
    }
    note.push_str(" call memory_list for the counts.)");
    Some(block.unwrap_or_else(|| memory::BLOCK_HEADER.to_owned()) + note.as_str())
}

pub(super) async fn handle<I: MemoryIo>(io: &I, operation: &MemoryOperation) -> String {
    let room = match io.room().await {
        Ok(room) => room,
        Err(code) => return json!({"error": code}).to_string(),
    };
    match operation {
        MemoryOperation::List => {
            let (list, gaps) = entries(&room);
            let notes: Vec<(&str, Value)> = gaps
                .map(|g| vec![("unreadable_events", json!(g.unreadable)), ("scan_truncated", json!(g.truncated))])
                .unwrap_or_default();
            memory::render_list_with(&list, &notes)
        }
        MemoryOperation::Propose { text, reason } => propose(io, text, reason).await,
    }
}

async fn propose<I: MemoryIo>(io: &I, text: &str, reason: &str) -> String {
    let (dispatch, event, agent) = io.identity();
    let digest = format!("{:x}", Sha256::digest(format!("{dispatch}\0{text}")));
    let id = format!("mem_{}", &digest[..16]);
    let content = memory::proposal_content(&id, text, reason, event, agent);
    match io.post(&format!("hagency_memory_{}", &digest[..24]), content).await {
        Ok(event_id) => json!({"status":"proposed","entry_id":id,"event_id":event_id,
            "note":"Not saved yet: a person with enough power level must accept the card."})
        .to_string(),
        Err(code) => json!({"error": code}).to_string(),
    }
}

#[cfg(test)]
mod tests;
