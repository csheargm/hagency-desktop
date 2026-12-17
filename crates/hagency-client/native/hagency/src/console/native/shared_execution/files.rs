//! File exchange for an admitted conversation, separate from task MCP.
//! The host fixes the room/workspace; the model supplies only event IDs and paths.
use super::*;
use crate::console::owned_runtime::e2ee::{AgentDevice, RoomFile};
use hagency_runtime::{room_tools::RoomFileOperation, owned::OwnedSession};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

mod storage;
#[cfg(test)]
pub(super) mod tests;
use storage::{ReceiveRecord, SendRecord, Store, Workspace};
mod send_allowance;
use send_allowance::SendAllowance;
const MAX_BYTES: usize = crate::documents::MAX_FILE_BYTES;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(60);
type Result<T> = std::result::Result<T, &'static str>;
fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}

pub(in crate::console) trait FileIo: Send + Sync {
    fn identity(&self) -> Result<String>;
    fn receive(
        &self,
        room: &str,
        event: &str,
    ) -> impl std::future::Future<Output = Result<RoomFile>> + Send;
    fn upload(&self, bytes: Vec<u8>) -> impl std::future::Future<Output = Result<String>> + Send;
    fn send(
        &self,
        room: &str,
        txn: &str,
        content: Value,
    ) -> impl std::future::Future<Output = Result<String>> + Send;
}
pub(super) enum Source {
    Device {
        device: Arc<AgentDevice>,
        io: Io,
        work: String,
        encrypted: bool,
    },
    #[cfg(test)]
    Fixture(Arc<tests::Endpoint>),
}
impl FileIo for Source {
    fn identity(&self) -> Result<String> {
        match self {
            Self::Device { device, .. } => device.file_device_id(),
            #[cfg(test)]
            Self::Fixture(f) => f.identity(),
        }
    }
    async fn receive(&self, room: &str, event: &str) -> Result<RoomFile> {
        match self {
            Self::Device { device, .. } => device.receive_room_file(room, event).await,
            #[cfg(test)]
            Self::Fixture(f) => f.receive(room, event).await,
        }
    }
    async fn upload(&self, bytes: Vec<u8>) -> Result<String> {
        match self {
            Self::Device { device, io, work, .. } => {
                authorize(io, work).await?;
                device.upload_room_file(bytes).await
            }
            #[cfg(test)]
            Self::Fixture(f) => f.upload(bytes).await,
        }
    }
    async fn send(&self, room: &str, txn: &str, content: Value) -> Result<String> {
        match self {
            Self::Device { device, io, work, encrypted } => {
                authorize(io, work).await?;
                if *encrypted {
                    device.publish_room_file(room, txn, content).await
                } else {
                    device.publish_room_file_with_security(room, txn, content, false).await
                }
            }
            #[cfg(test)]
            Self::Fixture(f) => f.send(room, txn, content).await,
        }
    }
}

pub(super) async fn authorize(io: &Io, work: &str) -> Result<()> {
    let b = io
        .bound()
        .await
        .map_err(|_| "file_send_authority_changed")?;
    let _: Timed<Value> = b
        .request(
            super::e2ee::CryptoAction::Send { work: work.into() }.into(),
            false,
        )
        .await
        .map_err(|_| "file_send_authority_changed")?;
    Ok(())
}

/// Host-selected immutable reply scope, independent of provider/runtime type.
pub(in crate::console) struct Conversation<'a> {
    pub namespace: &'a str,
    pub room: &'a str,
    pub event: &'a str,
    pub requester: &'a str,
    pub thread: Option<&'a str>,
}
pub(in crate::console) struct Files<S> {
    source: Arc<S>,
    room: String,
    reply_to: String,
    thread: Option<String>,
    scope: String,
    workspace: Workspace,
    store: Store,
    transfer_timeout: Duration,
    send_allowance: Option<SendAllowance>,
}
impl Files<Source> {
    pub(super) async fn new(
        io: &Io,
        b: &Bound,
        work: &SharedWorkItem,
        process: &OwnedSession,
        input: Option<&SharedPreparedInput>,
    ) -> std::result::Result<Option<Self>, NativeError> {
        Self::for_workspace(
            io,
            b,
            work,
            process.shared_workspace(),
            process.shared_tools_enabled(),
            input,
        )
        .await
    }
    pub(super) async fn for_workspace(
        io: &Io,
        b: &Bound,
        work: &SharedWorkItem,
        workspace: &Path,
        enabled: bool,
        input: Option<&SharedPreparedInput>,
    ) -> std::result::Result<Option<Self>, NativeError> {
        if !enabled || !work.encrypted && !input.is_some_and(SharedPreparedInput::uses_native_history) {
            return Ok(None);
        }
        if !work.encrypted {
            input.and_then(SharedPreparedInput::context).ok_or_else(invalid)?.render_for(work).map_err(store)?;
        }
        #[cfg(test)]
        if let Some(fixture) = &io.crypto_fixture {
            return match &fixture.files {
                Some(f) => Self::open(
                    Arc::new(Source::Fixture(f.clone())),
                    work,
                    workspace,
                    &f.records,
                )
                .map(Some)
                .map_err(|e| failure(503, e)),
                None => Ok(None),
            };
        }
        let device = super::e2ee::device(io, b, &work.assignment_id).await?;
        let root = super::e2ee::file_records(io, b, &work.assignment_id)?;
        Self::open(
            Arc::new(Source::Device {
                device,
                io: io.clone(),
                work: work.id.clone(),
                encrypted: work.encrypted,
            }),
            work,
            workspace,
            &root,
        )
        .map(Some)
        .map_err(|e| failure(503, e))
    }
}
impl<S: FileIo> Files<S> {
    fn open(
        source: Arc<S>,
        work: &SharedWorkItem,
        workspace: &Path,
        records: &Path,
    ) -> Result<Self> {
        let mut files = Self::for_room(
            source,
            Conversation {
                namespace: &work.assignment_id,
                room: &work.room_id,
                event: &work.event_id,
                requester: &work.requester_mxid,
                thread: (work.thread_root != work.event_id).then_some(work.thread_root.as_str()),
            },
            workspace,
            records,
        )?;
        files.send_allowance = Some(SendAllowance::shared());
        Ok(files)
    }
    pub(in crate::console) fn for_room(
        source: Arc<S>,
        room: Conversation<'_>,
        workspace: &Path,
        records: &Path,
    ) -> Result<Self> {
        // Preserve the shared-agent receipt namespace byte-for-byte.
        let scope = sha(serde_json::to_vec(&json!([
            room.namespace,
            room.room,
            room.event,
            room.requester
        ]))
        .map_err(|_| "file_scope_invalid")?);
        Ok(Self {
            source,
            room: room.room.into(),
            reply_to: room.event.into(),
            thread: room.thread.map(str::to_owned),
            scope,
            workspace: Workspace::open(workspace)?,
            store: Store::open(records)?,
            transfer_timeout: TRANSFER_TIMEOUT,
            send_allowance: None,
        })
    }
    pub(in crate::console) async fn handle<H: super::history::HistoryIo>(
        &mut self,
        operation: &RoomFileOperation,
        history: &super::history::Reader<H>,
    ) -> String {
        let result = async {
            operation.validate().map_err(|_| "invalid_file_arguments")?;
            match operation {
                RoomFileOperation::ListReceivedFiles { after, limit } => {
                    Ok(history.list_attachments(*after, *limit))
                }
                RoomFileOperation::ReceiveFile { event_id } => {
                    tokio::time::timeout(self.transfer_timeout, history.check_received_attachment(event_id))
                        .await.map_err(|_| "file_receive_timed_out")??;
                    self.receive(event_id).await
                }
                RoomFileOperation::SendFile { .. } => self.send(operation).await,
                RoomFileOperation::GetFileDelivery { delivery_id } => self.delivery(delivery_id),
            }
        }
        .await;
        match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error":error}).to_string(),
        }
    }
    async fn receive(&mut self, event: &str) -> Result<Value> {
        tokio::time::timeout(self.transfer_timeout, self.receive_inner(event))
            .await
            .map_err(|_| "file_receive_timed_out")?
    }
    async fn receive_inner(&mut self, event: &str) -> Result<Value> {
        let id = format!("receive_{}", sha(format!("{}|{event}", self.scope)));
        if let Some(saved) = self.store.read::<ReceiveRecord>(&id)? {
            return self.workspace.receive_receipt(&saved);
        }
        let file = self.source.receive(&self.room, event).await?;
        if file.bytes.len() > MAX_BYTES {
            return Err("file_size_limit");
        }
        let extension = file.filename.rsplit_once('.').map(|(_, v)| v).filter(|v| {
            !v.is_empty() && v.len() <= 12 && v.bytes().all(|c| c.is_ascii_alphanumeric())
        });
        let path = format!(
            "{id}{}",
            extension.map(|v| format!(".{v}")).unwrap_or_default()
        );
        let mut record = ReceiveRecord {
            event: event.into(),
            path,
            filename: file.filename,
            mime: file.mime,
            sha256: sha(&file.bytes),
            size: file.bytes.len(),
            ready: false,
        };
        // Create-only admission before the first workspace write. A crash or
        // duplicate callback never opens an existing path for truncation.
        if !self.store.insert(&id, &record)? {
            return Err("file_receive_outcome_unknown");
        }
        self.workspace.materialize(&record.path, &file.bytes)?;
        record.ready = true;
        self.store.update(&id, &record)?;
        self.workspace.receive_receipt(&record)
    }
    fn delivery(&self, id: &str) -> Result<Value> {
        let saved = self
            .store
            .read::<SendRecord>(id)?
            .ok_or("file_delivery_not_found")?;
        if saved.scope != self.scope {
            return Err("file_delivery_not_found");
        }
        Ok(saved.receipt())
    }
    async fn send(&mut self, operation: &RoomFileOperation) -> Result<Value> {
        // SDK encryption/key discovery and event publication may retry forever.
        // Bound the entire operation, including fresh server authorization.
        match tokio::time::timeout(self.transfer_timeout, self.send_inner(operation)).await {
            Ok(result) => result,
            Err(_) => {
                let RoomFileOperation::SendFile { call_id, .. } = operation else {
                    return Err("invalid_file_arguments");
                };
                // Every network write has a durable receipt first. Timing out
                // preserves the same unknown outcome and original transaction.
                self.delivery(&self.send_id(call_id))
            }
        }
    }
    fn send_id(&self, call_id: &str) -> String {
        format!("chatfile_{}", sha(format!("{}|{call_id}", self.scope)))
    }
    async fn send_inner(&mut self, operation: &RoomFileOperation) -> Result<Value> {
        let RoomFileOperation::SendFile {
            call_id,
            path,
            filename,
            caption,
        } = operation
        else {
            return Err("invalid_file_arguments");
        };
        let selection = hagency_files::RelativeFile::new(path).map_err(|_| "file_path_refused")?;
        let filename = filename
            .as_deref()
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or("file"));
        // Display filename is one portable component, never a destination.
        hagency_files::RelativeFile::new(filename).map_err(|_| "file_filename_refused")?;
        if filename.contains('/') {
            return Err("file_filename_refused");
        }
        let id = self.send_id(call_id);
        let selection_digest =
            sha(serde_json::to_vec(operation).map_err(|_| "invalid_file_arguments")?);
        let mut saved = match self.store.read::<SendRecord>(&id)? {
            Some(saved) => {
                if saved.scope != self.scope || saved.selection != selection_digest {
                    return Err("file_call_id_conflict");
                }
                if saved.event.is_some() || saved.content.is_none() {
                    return Ok(saved.receipt());
                }
                if saved.device != self.source.identity()? {
                    return Err("file_delivery_device_changed");
                }
                saved
            }
            None => {
                let snapshot = self.workspace.snapshot(&selection)?;
                let size = snapshot.len();
                let hash = sha(snapshot.bytes());
                if let Some(allowance) = &self.send_allowance {
                    allowance.admit(&self.store, &self.scope, &id, &selection_digest, size)?;
                }
                let codec = hagency_media::Codec::new(
                    hagency_media::Limits::new(MAX_BYTES, 1).map_err(|_| "file_size_limit")?,
                );
                let encrypted = codec
                    .encrypt(snapshot)
                    .map_err(|_| "file_encryption_failed")?;
                let mut saved = SendRecord {
                    id: id.clone(),
                    scope: self.scope.clone(),
                    selection: selection_digest,
                    device: self.source.identity()?,
                    filename: filename.into(),
                    size,
                    sha256: hash,
                    content: None,
                    event: None,
                };
                // Persist before any media POST: uncertain uploads are never
                // repeated or replaced with a new capture/encryption key.
                if !self.store.insert(&id, &saved)? {
                    return Err("file_send_outcome_unknown");
                }
                let media = match self.source.upload(encrypted.ciphertext().to_vec()).await {
                    Ok(media) => media,
                    Err(_) => return Ok(saved.receipt()),
                };
                hagency_media::MediaId::new(&media).map_err(|_| "file_upload_outcome_unknown")?;
                let mut descriptor: Value =
                    serde_json::from_slice(encrypted.descriptor().private_event_json())
                        .map_err(|_| "file_encryption_failed")?;
                descriptor["url"] = media.into();
                let mut content = json!({"msgtype":"m.file","body":caption.as_deref().unwrap_or(filename),"filename":filename,
                    "info":{"size":size,"mimetype":"application/octet-stream"},"file":descriptor,
                    "m.relates_to":{"m.in_reply_to":{"event_id":self.reply_to}}});
                if let Some(root) = &self.thread {
                    content["m.relates_to"]["rel_type"] = "m.thread".into();
                    content["m.relates_to"]["event_id"] = root.clone().into();
                    content["m.relates_to"]["is_falling_back"] = true.into();
                }
                saved.content = Some(content);
                self.store.update(&id, &saved)?;
                saved
            }
        };
        if saved.device != self.source.identity()? {
            return Err("file_delivery_device_changed");
        }
        let content = saved.content.clone().ok_or("file_send_outcome_unknown")?;
        // The prepared descriptor and transaction survive restart. An exact
        // replay may retry this same event, but never re-upload or recapture.
        match self.source.send(&self.room, &id, content).await {
            Ok(event) => {
                if !event.starts_with('$') || event.len() > 255 {
                    return Err("file_send_outcome_unknown");
                }
                saved.event = Some(event);
                self.store.update(&id, &saved)?;
            }
            Err(_) => {}
        }
        Ok(saved.receipt())
    }
}
