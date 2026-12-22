//! Sending side of one transfer.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use unicode_normalization::UnicodeNormalization;
use xshare_protocol::limits::{MAX_DATA_FRAME_PAYLOAD_BYTES, MAX_MANIFEST_ENTRIES};
use xshare_protocol::message::{
    FileBegin, FileEnd, ManifestEntry, MessageBody, Sha256Digest, TransferRef, TransferRequest,
};
use xshare_protocol::{ErrorCode, FileId, SessionId, TransferId, validate_relative_path};
use xshare_transport::{FrameReader, FrameWriter};

use crate::receive::OfferedFile;
use crate::session::{
    abort, cancellable, handshake_connect, local, new_session_id, random_uuid, recv_body,
    send_body, unexpected,
};
use crate::state::{Direction, TransferState, can_transition};
use crate::{LocalPeer, Origin, PeerInfo, Tracker, TransferConfig, TransferError};

/// Extra time the sender waits beyond the receiver's decision timeout, so the
/// receiver's own `REQUEST_EXPIRED` normally arrives first.
const DECISION_GRACE: Duration = Duration::from_secs(15);

/// A local file selected for sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Where to read it from.
    pub location: SourceLocation,
    /// Name offered to the receiver (NFC file name; no directories in T-003).
    pub relative_path: String,
    /// Size at selection time; a different size while sending is `SOURCE_CHANGED`.
    pub size: u64,
    /// Modification time at selection time, if the platform reports one. A
    /// different time before or after reading is `SOURCE_CHANGED`, which
    /// catches same-size edits that a length check alone would miss.
    pub modified: Option<SystemTime>,
}

impl SourceFile {
    /// Checks that `file` still has the size and modification time recorded
    /// when it was selected.
    async fn check_unchanged(
        &self,
        file: &tokio::fs::File,
        when: &str,
    ) -> Result<(), TransferError> {
        let meta = file.metadata().await.map_err(|e| {
            local(
                ErrorCode::SourceChanged,
                format!("checking source {when}: {e}"),
            )
        })?;
        let modified = meta.modified().ok();
        if meta.len() != self.size || (self.modified.is_some() && modified != self.modified) {
            return Err(local(
                ErrorCode::SourceChanged,
                format!("{} changed {when}", self.relative_path),
            ));
        }
        Ok(())
    }
}

/// Where a [`SourceFile`]'s bytes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceLocation {
    /// A path, opened when its turn comes.
    Path(PathBuf),
    /// A file the platform adapter already opened (e.g. an Android content
    /// URI's descriptor). Read once, by the transfer it was prepared for.
    Opened(OpenedFile),
}

impl SourceLocation {
    fn describe(&self) -> String {
        match self {
            Self::Path(p) => p.display().to_string(),
            Self::Opened(_) => "the selected file".to_owned(),
        }
    }

    async fn open(&self) -> std::io::Result<tokio::fs::File> {
        match self {
            Self::Path(p) => tokio::fs::File::open(p).await,
            Self::Opened(f) => f.take().map(tokio::fs::File::from_std).ok_or_else(|| {
                std::io::Error::other("this file was already sent; select it again")
            }),
        }
    }
}

/// An already-open file, shared so [`SourceFile`] stays `Clone`.
#[derive(Clone)]
pub struct OpenedFile(Arc<Mutex<Option<std::fs::File>>>);

impl OpenedFile {
    fn take(&self) -> Option<std::fs::File> {
        self.0.lock().ok()?.take()
    }
}

impl std::fmt::Debug for OpenedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenedFile")
    }
}

impl PartialEq for OpenedFile {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for OpenedFile {}

/// Result of a successful send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOutcome {
    /// The transfer's identifier.
    pub transfer_id: TransferId,
    /// What the receiver claimed about itself (untrusted).
    pub peer: PeerInfo,
    /// Files sent and confirmed.
    pub files: u32,
    /// Bytes sent and confirmed.
    pub bytes: u64,
}

/// Validates selected paths: each must be a regular file whose name is a
/// valid portable relative path (NFC-normalized). Directories are not
/// supported yet.
pub async fn prepare_sources(paths: &[PathBuf]) -> Result<Vec<SourceFile>, TransferError> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let meta = tokio::fs::metadata(path).await.map_err(|e| {
            local(
                ErrorCode::PermissionDenied,
                format!("cannot read {}: {e}", path.display()),
            )
        })?;
        if !meta.is_file() {
            return Err(local(
                ErrorCode::InvalidManifest,
                format!("{} is not a regular file", path.display()),
            ));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| local(ErrorCode::PathUnsafe, "file name is not valid UTF-8"))?;
        out.push(SourceFile {
            location: SourceLocation::Path(path.clone()),
            relative_path: sendable_name(name)?,
            size: meta.len(),
            modified: meta.modified().ok(),
        });
    }
    Ok(out)
}

/// Validates a file the platform adapter opened, under the name the platform
/// reported for it. It must be a regular file (a pipe has no known size).
pub fn prepare_opened(
    file: std::fs::File,
    display_name: &str,
) -> Result<SourceFile, TransferError> {
    let meta = file.metadata().map_err(|e| {
        local(
            ErrorCode::PermissionDenied,
            format!("cannot read {display_name:?}: {e}"),
        )
    })?;
    if !meta.is_file() {
        return Err(local(
            ErrorCode::InvalidManifest,
            format!("{display_name:?} is not a regular file"),
        ));
    }
    Ok(SourceFile {
        location: SourceLocation::Opened(OpenedFile(Arc::new(Mutex::new(Some(file))))),
        relative_path: sendable_name(display_name)?,
        size: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// NFC-normalizes a file name, or a path inside a folder (`Trip/day 1/a.jpg`),
/// and checks it is safe to send.
fn sendable_name(name: &str) -> Result<String, TransferError> {
    let relative_path: String = name.nfc().collect();
    validate_relative_path(&relative_path).map_err(|e| {
        local(
            ErrorCode::PathUnsafe,
            format!("{relative_path:?} cannot be sent: {e}"),
        )
    })?;
    Ok(relative_path)
}

/// A folder ready to send.
#[derive(Debug)]
pub struct FolderSources {
    /// Every file to send, in path order.
    pub files: Vec<SourceFile>,
    /// Files and folders left out because their names can't be sent
    /// (control characters, characters Windows forbids, and so on).
    pub skipped: usize,
}

/// Every regular file inside `root`, named `<folder>/<path inside>`. Links are
/// skipped (never followed), so nothing outside the folder is sent. Empty
/// subfolders are not sent, nor anything whose name can't be sent (counted in
/// [`FolderSources::skipped`]). Fails if no file is left, or there are too many.
pub async fn prepare_folder(root: &Path) -> Result<FolderSources, TransferError> {
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || walk_folder(&root))
        .await
        .map_err(|e| local(ErrorCode::InternalError, format!("folder walk failed: {e}")))?
}

fn walk_folder(root: &Path) -> Result<FolderSources, TransferError> {
    let unreadable = |p: &Path, e: std::io::Error| {
        local(
            ErrorCode::PermissionDenied,
            format!("cannot read {}: {e}", p.display()),
        )
    };
    let meta = std::fs::symlink_metadata(root).map_err(|e| unreadable(root, e))?;
    if !meta.is_dir() {
        return Err(local(
            ErrorCode::InvalidManifest,
            format!("{} is not a folder", root.display()),
        ));
    }
    let top = root
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| local(ErrorCode::PathUnsafe, "folder name is not valid UTF-8"))?
        .to_owned();
    let mut out = Vec::new();
    let mut skipped = 0;
    let mut first_bad = None;
    // (directory on disk, its path as sent)
    let mut stack = vec![(root.to_path_buf(), top)];
    while let Some((dir, prefix)) = stack.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| unreadable(&dir, e))?
            .collect::<Result<_, _>>()
            .map_err(|e| unreadable(&dir, e))?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| unreadable(&path, e))?;
            if kind.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                skipped += 1;
                continue;
            };
            let sent = format!("{prefix}/{name}");
            if (kind.is_dir() || kind.is_file())
                && let Err(e) = sendable_name(&sent)
            {
                skipped += 1;
                first_bad.get_or_insert(e);
                continue;
            }
            if kind.is_dir() {
                stack.push((path, sent));
            } else if kind.is_file() {
                if out.len() >= MAX_MANIFEST_ENTRIES {
                    return Err(local(
                        ErrorCode::InvalidManifest,
                        format!("more than {MAX_MANIFEST_ENTRIES} files in one transfer"),
                    ));
                }
                let meta = entry.metadata().map_err(|e| unreadable(&path, e))?;
                out.push(SourceFile {
                    location: SourceLocation::Path(path),
                    relative_path: sendable_name(&sent)?,
                    size: meta.len(),
                    modified: meta.modified().ok(),
                });
            }
        }
    }
    if out.is_empty() {
        return Err(first_bad.unwrap_or_else(|| {
            local(
                ErrorCode::InvalidManifest,
                format!("{} has no files to send", root.display()),
            )
        }));
    }
    out.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(FolderSources {
        files: out,
        skipped,
    })
}

/// Aborts the background reader when the send finishes.
struct ReaderTask(JoinHandle<()>);

impl Drop for ReaderTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

type PeerEvents = mpsc::Receiver<Result<MessageBody, TransferError>>;

/// Sends `sources` to the peer on the other end of the connection.
///
/// Succeeds only after the receiver confirms `TRANSFER_COMPLETE`. The
/// `tracker` (outgoing) records every state change, progress, and the final
/// outcome; cancel through it. States before `Negotiating` that the caller
/// did not mark are passed through in order.
pub async fn send<R, W>(
    reader: FrameReader<R>,
    writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    sources: Vec<SourceFile>,
    config: TransferConfig,
    tracker: &Tracker,
) -> Result<SendOutcome, TransferError>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let result = send_inner(reader, writer, local_peer, sources, config, tracker).await;
    match &result {
        Ok(_) => {
            let done = tracker.transition(TransferState::Completed);
            debug_assert!(done.is_ok(), "{done:?}");
        }
        Err(e) => tracker.settle_error(e),
    }
    result
}

async fn send_inner<R, W>(
    mut reader: FrameReader<R>,
    mut writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    sources: Vec<SourceFile>,
    config: TransferConfig,
    tracker: &Tracker,
) -> Result<SendOutcome, TransferError>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    if tracker.direction() != Direction::Send {
        return Err(local(
            ErrorCode::InternalError,
            "send needs an outgoing tracker",
        ));
    }
    let cancel = tracker.cancel_token();
    if cancel.is_cancelled() {
        return Err(local(ErrorCode::Cancelled, "cancelled locally"));
    }
    let session_id = new_session_id();
    let transfer_id = tracker.outgoing_id();
    for state in [
        TransferState::Preparing,
        TransferState::Connecting,
        TransferState::Negotiating,
    ] {
        if can_transition(Direction::Send, tracker.state(), state) {
            tracker.transition(state)?;
        }
    }
    let peer = match cancellable(
        &cancel,
        handshake_connect(
            &mut reader,
            &mut writer,
            local_peer,
            config.peer_device_id.as_deref(),
            session_id,
        ),
    )
    .await
    {
        Ok(peer) => peer,
        Err(e) => return Err(abort(&mut writer, session_id, None, e).await),
    };
    tracker.set_peer(&peer);
    let run = Run {
        session_id,
        transfer_id,
        config,
        tracker,
        cancel: &cancel,
    };
    match run.execute(reader, &mut writer, sources).await {
        Ok((files, bytes)) => {
            let _ = writer.shutdown().await;
            Ok(SendOutcome {
                transfer_id,
                peer,
                files,
                bytes,
            })
        }
        Err(e) => Err(abort(&mut writer, session_id, Some(transfer_id), e).await),
    }
}

struct Run<'a> {
    session_id: SessionId,
    transfer_id: TransferId,
    config: TransferConfig,
    tracker: &'a Tracker,
    cancel: &'a CancellationToken,
}

impl Run<'_> {
    async fn execute<R, W>(
        &self,
        mut reader: FrameReader<R>,
        writer: &mut FrameWriter<W>,
        sources: Vec<SourceFile>,
    ) -> Result<(u32, u64), TransferError>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin,
    {
        let (session_id, transfer_id) = (self.session_id, self.transfer_id);
        let files_total = u32::try_from(sources.len())
            .map_err(|_| local(ErrorCode::LimitExceeded, "too many files"))?;
        let entries: Vec<ManifestEntry> = sources
            .iter()
            .map(|s| ManifestEntry {
                file_id: FileId::from_uuid(random_uuid()).expect("v4 UUIDs are never nil"),
                relative_path: s.relative_path.clone(),
                size: s.size,
                media_type: None,
                sha256: None,
            })
            .collect();
        let total = sources
            .iter()
            .try_fold(0u64, |acc, s| acc.checked_add(s.size))
            .ok_or_else(|| local(ErrorCode::LimitExceeded, "total size overflows"))?;
        self.tracker.set_manifest(
            sources
                .iter()
                .map(|s| OfferedFile {
                    relative_path: s.relative_path.clone(),
                    size: s.size,
                })
                .collect(),
            total,
        );

        // Manifest validation (paths, duplicates, limits) happens on encode.
        let request = MessageBody::TransferRequest(TransferRequest {
            transfer_id,
            total_size: total,
            entries: entries.clone(),
        });
        cancellable(self.cancel, send_body(writer, session_id, request)).await?;
        self.tracker.transition(TransferState::AwaitingReceiver)?;

        // Await the receiver's decision.
        let wait = Some(self.config.decision_timeout + DECISION_GRACE);
        match cancellable(self.cancel, recv_body(&mut reader, session_id, wait)).await {
            Ok(MessageBody::TransferAccept(r)) if r.transfer_id == transfer_id => {
                self.tracker.transition(TransferState::Accepted)?;
            }
            Ok(MessageBody::TransferReject(r)) if r.transfer_id == transfer_id => {
                return Err(TransferError {
                    code: ErrorCode::RejectedByReceiver,
                    origin: Origin::Peer,
                    detail: format!("receiver rejected the transfer ({:?})", r.reason),
                });
            }
            Ok(MessageBody::PairingRequired(r)) if r.transfer_id == transfer_id => {
                return Err(TransferError {
                    code: ErrorCode::PairingRequired,
                    origin: Origin::Peer,
                    detail: "receiver only accepts paired devices".into(),
                });
            }
            Ok(other) => return Err(unexpected(other, "TRANSFER_ACCEPT or TRANSFER_REJECT")),
            Err(e) if e.code == ErrorCode::Timeout => {
                return Err(local(
                    ErrorCode::RequestExpired,
                    "no decision from receiver",
                ));
            }
            Err(e) => return Err(e),
        }
        let start = MessageBody::TransferStart(TransferRef { transfer_id });
        send_body(writer, session_id, start).await?;
        self.tracker.transition(TransferState::Transferring)?;

        // From here the peer may only send CANCEL/ERROR (any time) or COMPLETE
        // (at the end). Read them in the background so writes are never
        // interrupted mid-frame; liveness is enforced by write timeouts.
        let (tx, mut events) = mpsc::channel(4);
        let _reader = ReaderTask(tokio::spawn(async move {
            loop {
                let r = recv_body(&mut reader, session_id, None).await;
                let stop = r.is_err();
                if tx.send(r).await.is_err() || stop {
                    break;
                }
            }
        }));

        let chunk_size = self
            .config
            .chunk_size
            .clamp(1, MAX_DATA_FRAME_PAYLOAD_BYTES);
        let mut buf = vec![0u8; chunk_size];
        let mut done = 0u64;
        for (index, (source, entry)) in sources.iter().zip(&entries).enumerate() {
            check_peer(&mut events)?;
            let begin = FileBegin {
                transfer_id,
                file_id: entry.file_id,
            };
            let sent_begin = send_body(writer, session_id, MessageBody::FileBegin(begin)).await;
            explain(&mut events, sent_begin).await?;
            let mut file = source.location.open().await.map_err(|e| {
                local(
                    ErrorCode::SourceChanged,
                    format!("cannot open {}: {e}", source.location.describe()),
                )
            })?;
            source
                .check_unchanged(&file, "since it was selected")
                .await?;
            let mut hasher = Sha256::new();
            let mut sent = 0u64;
            loop {
                if self.cancel.is_cancelled() {
                    return Err(local(ErrorCode::Cancelled, "cancelled locally"));
                }
                check_peer(&mut events)?;
                let n = file
                    .read(&mut buf)
                    .await
                    .map_err(|e| local(ErrorCode::SourceChanged, format!("reading source: {e}")))?;
                if n == 0 {
                    break;
                }
                let chunk = &buf[..n];
                sent += n as u64;
                if sent > source.size {
                    return Err(local(
                        ErrorCode::SourceChanged,
                        "source file grew while sending",
                    ));
                }
                hasher.update(chunk);
                let sent_chunk = writer
                    .send_data(chunk)
                    .await
                    .map_err(crate::session::from_transport);
                explain(&mut events, sent_chunk).await?;
                done += n as u64;
                self.tracker.update_progress(|p| p.bytes_done = done);
            }
            if sent != source.size {
                return Err(local(
                    ErrorCode::SourceChanged,
                    "source file shrank while sending",
                ));
            }
            // Same length is not enough: an in-place edit of the same size
            // would otherwise be delivered as a mix of old and new bytes.
            source.check_unchanged(&file, "while sending").await?;
            let end = FileEnd {
                transfer_id,
                file_id: entry.file_id,
                size: sent,
                sha256: Sha256Digest(hasher.finalize().into()),
            };
            let sent_end = send_body(writer, session_id, MessageBody::FileEnd(end)).await;
            explain(&mut events, sent_end).await?;
            let files_done = u32::try_from(index + 1).unwrap_or(u32::MAX);
            self.tracker.update_progress(|p| p.files_done = files_done);
        }
        self.tracker.transition(TransferState::Verifying)?;

        // Success only once the receiver has verified and finalized everything.
        let limit = self.config.completion_timeout;
        let confirmation = cancellable(self.cancel, async {
            tokio::time::timeout(limit, events.recv())
                .await
                .map_err(|_| local(ErrorCode::Timeout, "no TRANSFER_COMPLETE from receiver"))
        })
        .await?;
        match confirmation {
            Some(Ok(MessageBody::TransferComplete(r))) if r.transfer_id == transfer_id => {
                Ok((files_total, done))
            }
            Some(Ok(other)) => Err(unexpected(other, "TRANSFER_COMPLETE")),
            Some(Err(e)) => Err(e),
            None => Err(local(
                ErrorCode::ConnectionLost,
                "connection closed before completion",
            )),
        }
    }
}

/// How long to wait, after a write fails, for the peer's own explanation.
const EXPLAIN_WAIT: Duration = Duration::from_millis(500);

/// A write failed (usually because the peer closed the connection). If the
/// peer told us why (`TRANSFER_CANCEL` / `TRANSFER_ERROR`), report that instead
/// of a generic connection error.
async fn explain(
    events: &mut PeerEvents,
    result: Result<(), TransferError>,
) -> Result<(), TransferError> {
    let Err(err) = result else { return Ok(()) };
    match tokio::time::timeout(EXPLAIN_WAIT, events.recv()).await {
        Ok(Some(Ok(body))) => Err(unexpected(body, "no message during streaming")),
        _ => Err(err),
    }
}

/// Surfaces anything the receiver sent while we were streaming.
fn check_peer(events: &mut PeerEvents) -> Result<(), TransferError> {
    match events.try_recv() {
        Ok(Ok(body)) => Err(unexpected(body, "no message during streaming")),
        Ok(Err(e)) => Err(e),
        Err(_) => Ok(()),
    }
}
