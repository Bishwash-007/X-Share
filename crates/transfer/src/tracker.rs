//! Authoritative per-transfer state, snapshots, events, incoming approval,
//! and limits (`docs/TRANSFER_STATE_MACHINE.md` §3–§4, T-006).
//!
//! A [`Tracker`] is the single owner of one transfer's state. The engine
//! ([`crate::send`] / [`crate::receive`]) drives it through validated
//! transitions; applications read it through snapshots and events. Trackers
//! from a [`TransferRegistry`] also publish to a shared event stream, take
//! decisions through [`TransferRegistry::respond`], and count against limits.
//! A [`Tracker::detached`] tracker does the same bookkeeping without a
//! registry (tests, simple tools).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, oneshot, watch};
use tokio_util::sync::CancellationToken;
use xshare_protocol::{ErrorCode, TransferId};

use crate::receive::{Decision, IncomingOffer, OfferedFile};
use crate::session::new_transfer_id;
use crate::state::{Direction, TransferState, can_transition};
use crate::{Origin, PeerInfo, Progress, RejectReason, TransferError};

/// Minimum spacing of `Progress` events (state and file-count changes are
/// always published; the watch channel always has the latest value).
pub const PROGRESS_EVENT_INTERVAL: Duration = Duration::from_millis(100);

/// Registry limits (**Proposed** until measured, `docs/PROTOCOL.md` §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistryLimits {
    /// Non-terminal transfers, both directions.
    pub max_active: usize,
    /// Incoming requests waiting for the user. Further requests are
    /// rejected with `BUSY`.
    pub max_pending_incoming: usize,
    /// Finished transfers kept for snapshots.
    pub history: usize,
}

impl Default for RegistryLimits {
    fn default() -> Self {
        Self {
            max_active: 8,
            max_pending_incoming: 4,
            history: 100,
        }
    }
}

/// Point-in-time view of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferSnapshot {
    /// Transfer identifier.
    pub transfer_id: TransferId,
    /// Direction.
    pub direction: Direction,
    /// Current state.
    pub state: TransferState,
    /// Peer, once the handshake completed (only `device_id` is authenticated).
    pub peer: Option<PeerInfo>,
    /// Files in the manifest.
    pub files: Vec<OfferedFile>,
    /// Progress (never exceeds the totals).
    pub progress: Progress,
    /// Why it ended, for `Rejected` / `Expired` / `Cancelled` / `Failed`.
    pub error: Option<TransferError>,
}

/// Published on the registry's event stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferEvent {
    /// A transfer became visible (outgoing: created; incoming: request received).
    Created(TransferSnapshot),
    /// A validated state change.
    StateChanged {
        /// Transfer.
        transfer_id: TransferId,
        /// Previous state.
        from: TransferState,
        /// New state.
        to: TransferState,
        /// Set when `to` is an unsuccessful terminal state.
        error: Option<TransferError>,
    },
    /// Coalesced progress.
    Progress {
        /// Transfer.
        transfer_id: TransferId,
        /// Latest values.
        progress: Progress,
    },
    /// An incoming request needs the user's decision
    /// ([`TransferRegistry::respond`]).
    IncomingRequest(IncomingOffer),
}

/// Registry command failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    /// No such transfer (or it aged out of the history).
    #[error("unknown transfer")]
    NotFound,
    /// The transfer is not waiting for a decision.
    #[error("transfer is not awaiting a decision")]
    NotAwaitingDecision,
    /// Too many active transfers.
    #[error("too many active transfers")]
    Busy,
}

struct Data {
    id: Option<TransferId>,
    state: TransferState,
    peer: Option<PeerInfo>,
    files: Vec<OfferedFile>,
    error: Option<TransferError>,
    last_progress_event: Option<Instant>,
    decision: Option<oneshot::Receiver<Decision>>,
    registered: bool,
}

struct Inner {
    direction: Direction,
    cancel: CancellationToken,
    progress: watch::Sender<Progress>,
    data: Mutex<Data>,
    hub: Option<Weak<Hub>>,
}

/// Handle to one transfer's authoritative state. Cheap to clone.
#[derive(Clone)]
pub struct Tracker {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Tracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let d = self.lock();
        f.debug_struct("Tracker")
            .field("direction", &self.inner.direction)
            .field("id", &d.id)
            .field("state", &d.state)
            .finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn internal(detail: String) -> TransferError {
    TransferError {
        code: ErrorCode::InternalError,
        origin: Origin::Local,
        detail,
    }
}

impl Tracker {
    fn new(direction: Direction, hub: Option<Weak<Hub>>, cancel: CancellationToken) -> Self {
        Self {
            inner: Arc::new(Inner {
                direction,
                cancel,
                progress: watch::Sender::new(Progress::default()),
                data: Mutex::new(Data {
                    id: None,
                    state: TransferState::initial(direction),
                    peer: None,
                    files: Vec::new(),
                    error: None,
                    last_progress_event: None,
                    decision: None,
                    registered: false,
                }),
                hub,
            }),
        }
    }

    /// A tracker without a registry: no shared events, decisions come only
    /// from the `decide` callback, no limits.
    pub fn detached(direction: Direction) -> Self {
        Self::new(direction, None, CancellationToken::new())
    }

    /// Like [`Self::detached`] but cancelled through an existing token.
    pub fn detached_with_cancel(direction: Direction, cancel: CancellationToken) -> Self {
        Self::new(direction, None, cancel)
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        lock(&self.inner.data)
    }

    fn hub(&self) -> Option<Arc<Hub>> {
        self.inner.hub.as_ref().and_then(Weak::upgrade)
    }

    /// Direction.
    pub fn direction(&self) -> Direction {
        self.inner.direction
    }

    /// Transfer ID (outgoing: from creation; incoming: once the request arrived).
    pub fn id(&self) -> Option<TransferId> {
        self.lock().id
    }

    /// Current state.
    pub fn state(&self) -> TransferState {
        self.lock().state
    }

    /// Current snapshot (`None` for an incoming tracker before its request).
    pub fn snapshot(&self) -> Option<TransferSnapshot> {
        let d = self.lock();
        Some(TransferSnapshot {
            transfer_id: d.id?,
            direction: self.inner.direction,
            state: d.state,
            peer: d.peer.clone(),
            files: d.files.clone(),
            progress: *self.inner.progress.borrow(),
            error: d.error.clone(),
        })
    }

    /// Latest progress, updated on every chunk.
    pub fn subscribe_progress(&self) -> watch::Receiver<Progress> {
        self.inner.progress.subscribe()
    }

    /// The token the engine watches.
    pub fn cancel_token(&self) -> CancellationToken {
        self.inner.cancel.clone()
    }

    /// Requests cancellation. Idempotent: returns `true` only for the call
    /// that actually requested it on an active transfer.
    pub fn cancel(&self) -> bool {
        if self.state().is_terminal() || self.inner.cancel.is_cancelled() {
            return false;
        }
        self.inner.cancel.cancel();
        true
    }

    /// Outgoing, before the engine runs: sources are being validated.
    pub fn mark_preparing(&self) -> Result<(), TransferError> {
        self.transition(TransferState::Preparing)
    }

    /// Outgoing, before the engine runs: the connection is being opened.
    pub fn mark_connecting(&self) -> Result<(), TransferError> {
        self.transition(TransferState::Connecting)
    }

    /// Ends the transfer with `err` (e.g. a connection failure before the
    /// engine ran). The terminal state follows from the error code.
    pub fn fail(&self, err: &TransferError) {
        self.settle_error(err);
    }

    /// Waits for [`TransferRegistry::respond`]. For use as the `decide`
    /// callback of [`crate::receive`] with registry trackers. Without a
    /// pending request (or registry) it rejects.
    pub async fn user_decision(&self) -> Decision {
        let rx = self.lock().decision.take();
        match rx {
            Some(rx) => rx
                .await
                .unwrap_or(Decision::Reject(RejectReason::Unspecified)),
            None => Decision::Reject(RejectReason::Unspecified),
        }
    }

    fn emit(&self, event: TransferEvent) {
        if let Some(hub) = self.hub() {
            let _ = hub.events.send(event);
        }
    }

    /// Validated state change, published as an event.
    pub(crate) fn transition(&self, to: TransferState) -> Result<(), TransferError> {
        self.transition_with(to, None)
    }

    fn transition_with(
        &self,
        to: TransferState,
        error: Option<TransferError>,
    ) -> Result<(), TransferError> {
        let direction = self.inner.direction;
        let (id, from, offer) = {
            let mut d = self.lock();
            let from = d.state;
            if !can_transition(direction, from, to) {
                return Err(internal(format!(
                    "illegal {direction:?} transition {from} -> {to}"
                )));
            }
            d.state = to;
            if error.is_some() {
                d.error = error.clone();
            }
            if to.is_terminal() {
                d.decision = None;
            }
            // Lock order: never take the registry table while holding `data`
            // (the registry takes `data` while holding the table).
            let mut offer = None;
            if to == TransferState::AwaitingUser
                && d.registered
                && let (Some(id), Some(peer)) = (d.id, d.peer.clone())
            {
                let (tx, rx) = oneshot::channel();
                d.decision = Some(rx);
                offer = Some((
                    tx,
                    IncomingOffer {
                        transfer_id: id,
                        peer,
                        files: d.files.clone(),
                        total_bytes: self.inner.progress.borrow().bytes_total,
                    },
                ));
            }
            (d.id, from, offer)
        };
        if let Some(id) = id {
            self.emit(TransferEvent::StateChanged {
                transfer_id: id,
                from,
                to,
                error,
            });
            if let Some((tx, offer)) = offer
                && let Some(hub) = self.hub()
            {
                // Installed before the event, so a UI reacting to it can respond.
                lock(&hub.table).decisions.insert(id, tx);
                self.emit(TransferEvent::IncomingRequest(offer));
            }
            if to.is_terminal()
                && let Some(hub) = self.hub()
            {
                hub.finished(id);
            }
        }
        Ok(())
    }

    /// Records a terminal error, choosing the state from the error code.
    pub(crate) fn settle_error(&self, err: &TransferError) {
        let from = self.state();
        if from.is_terminal() {
            return;
        }
        let preferred = match err.code {
            ErrorCode::Cancelled => TransferState::Cancelled,
            ErrorCode::RejectedByReceiver | ErrorCode::PairingRequired => TransferState::Rejected,
            ErrorCode::RequestExpired => TransferState::Expired,
            _ => TransferState::Failed,
        };
        let to = if can_transition(self.inner.direction, from, preferred) {
            preferred
        } else {
            TransferState::Failed
        };
        let _ = self.transition_with(to, Some(err.clone()));
    }

    /// Sender: assigns the ID if the tracker has none (detached trackers).
    pub(crate) fn outgoing_id(&self) -> TransferId {
        *self.lock().id.get_or_insert_with(new_transfer_id)
    }

    /// Records the authenticated peer.
    pub(crate) fn set_peer(&self, peer: &PeerInfo) {
        self.lock().peer = Some(peer.clone());
    }

    /// Outgoing: records which device the transfer is for before connecting,
    /// so a failure while connecting still names it. The authenticated peer
    /// replaces it once the handshake completes.
    pub fn set_target(&self, peer: &PeerInfo) {
        let mut state = self.lock();
        if state.peer.is_none() {
            state.peer = Some(peer.clone());
        }
    }

    /// Outgoing: records the prepared files before connecting, so a failure
    /// while connecting still says what was being sent.
    pub fn describe_sources(&self, sources: &[crate::SourceFile]) {
        let total = sources.iter().map(|s| s.size).sum();
        let files = sources
            .iter()
            .map(|s| OfferedFile {
                relative_path: s.relative_path.clone(),
                size: s.size,
            })
            .collect();
        self.set_manifest(files, total);
    }

    /// Records the manifest and resets progress totals.
    pub(crate) fn set_manifest(&self, files: Vec<OfferedFile>, total: u64) {
        let files_total = u32::try_from(files.len()).unwrap_or(u32::MAX);
        self.lock().files = files;
        self.inner.progress.send_replace(Progress {
            bytes_total: total,
            bytes_done: 0,
            files_total,
            files_done: 0,
        });
    }

    /// Incoming: the request arrived. Registers with the registry, enforcing
    /// limits. On `Err(Busy)` the caller rejects the request with `BUSY`.
    pub(crate) fn bind_incoming(
        &self,
        id: TransferId,
        peer: &PeerInfo,
        files: Vec<OfferedFile>,
        total: u64,
    ) -> Result<(), RegistryError> {
        {
            let mut d = self.lock();
            d.id = Some(id);
            d.peer = Some(peer.clone());
        }
        self.set_manifest(files, total);
        match self.hub() {
            Some(hub) => hub.register(self, true),
            None => Ok(()),
        }
    }

    /// Updates progress; publishes a coalesced event.
    pub(crate) fn update_progress(&self, f: impl FnOnce(&mut Progress)) {
        let mut files_changed = false;
        self.inner.progress.send_modify(|p| {
            let before = p.files_done;
            f(p);
            p.bytes_done = p.bytes_done.min(p.bytes_total);
            p.files_done = p.files_done.min(p.files_total);
            files_changed = p.files_done != before;
        });
        let Some(hub) = self.hub() else { return };
        let progress = *self.inner.progress.borrow();
        let id = {
            let mut d = self.lock();
            let now = Instant::now();
            let due = files_changed
                || progress.bytes_done == progress.bytes_total
                || d.last_progress_event
                    .is_none_or(|t| now.duration_since(t) >= PROGRESS_EVENT_INTERVAL);
            if !due {
                return;
            }
            d.last_progress_event = Some(now);
            d.id
        };
        if let Some(transfer_id) = id {
            let _ = hub.events.send(TransferEvent::Progress {
                transfer_id,
                progress,
            });
        }
    }
}

/// Shared registry state.
struct Hub {
    limits: RegistryLimits,
    events: broadcast::Sender<TransferEvent>,
    table: Mutex<Table>,
}

#[derive(Default)]
struct Table {
    /// Each transfer with its registration number, for newest-first listing.
    transfers: HashMap<TransferId, (u64, Tracker)>,
    next_seq: u64,
    finished: VecDeque<TransferId>,
    decisions: HashMap<TransferId, oneshot::Sender<Decision>>,
}

impl Hub {
    fn register(&self, tracker: &Tracker, incoming: bool) -> Result<(), RegistryError> {
        let Some(snapshot) = tracker.snapshot() else {
            return Err(RegistryError::NotFound);
        };
        {
            let mut table = lock(&self.table);
            let active = table
                .transfers
                .values()
                .filter(|(_, t)| !t.state().is_terminal())
                .count();
            let pending = table
                .transfers
                .values()
                .filter(|(_, t)| t.state() == TransferState::AwaitingUser)
                .count();
            if active >= self.limits.max_active
                || (incoming && pending >= self.limits.max_pending_incoming)
            {
                return Err(RegistryError::Busy);
            }
            let seq = table.next_seq;
            table.next_seq += 1;
            table
                .transfers
                .insert(snapshot.transfer_id, (seq, tracker.clone()));
        }
        tracker.lock().registered = true;
        let _ = self.events.send(TransferEvent::Created(snapshot));
        Ok(())
    }

    fn finished(&self, id: TransferId) {
        let mut table = lock(&self.table);
        table.decisions.remove(&id);
        if !table.transfers.contains_key(&id) {
            return;
        }
        table.finished.push_back(id);
        while table.finished.len() > self.limits.history {
            if let Some(old) = table.finished.pop_front() {
                table.transfers.remove(&old);
            }
        }
    }
}

/// All transfers of one core instance: snapshots, events, commands, limits.
#[derive(Clone)]
pub struct TransferRegistry {
    hub: Arc<Hub>,
}

impl std::fmt::Debug for TransferRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TransferRegistry")
            .field("limits", &self.hub.limits)
            .finish_non_exhaustive()
    }
}

impl Default for TransferRegistry {
    fn default() -> Self {
        Self::new(RegistryLimits::default())
    }
}

impl TransferRegistry {
    /// Event-stream capacity; slow subscribers see `Lagged` and should
    /// re-read snapshots.
    pub const EVENT_CAPACITY: usize = 1024;

    /// A registry with these limits.
    pub fn new(limits: RegistryLimits) -> Self {
        let (events, _) = broadcast::channel(Self::EVENT_CAPACITY);
        Self {
            hub: Arc::new(Hub {
                limits,
                events,
                table: Mutex::new(Table::default()),
            }),
        }
    }

    /// Subscribes to events. After a lag or reconnect, recover with [`Self::list`].
    pub fn subscribe(&self) -> broadcast::Receiver<TransferEvent> {
        self.hub.events.subscribe()
    }

    /// Creates an outgoing transfer in `Draft`.
    pub fn outgoing(&self) -> Result<Tracker, RegistryError> {
        let tracker = Tracker::new(
            Direction::Send,
            Some(Arc::downgrade(&self.hub)),
            CancellationToken::new(),
        );
        tracker.outgoing_id();
        self.hub.register(&tracker, false)?;
        Ok(tracker)
    }

    /// A tracker for the next incoming connection. It becomes visible (and
    /// counts against limits) when its request arrives.
    pub fn incoming(&self) -> Tracker {
        Tracker::new(
            Direction::Receive,
            Some(Arc::downgrade(&self.hub)),
            CancellationToken::new(),
        )
    }

    fn get(&self, id: TransferId) -> Result<Tracker, RegistryError> {
        lock(&self.hub.table)
            .transfers
            .get(&id)
            .map(|(_, t)| t.clone())
            .ok_or(RegistryError::NotFound)
    }

    /// Snapshot of one transfer.
    pub fn snapshot(&self, id: TransferId) -> Option<TransferSnapshot> {
        self.get(id).ok()?.snapshot()
    }

    /// Snapshots of all known transfers (active and recent history).
    pub fn list(&self) -> Vec<TransferSnapshot> {
        let mut trackers: Vec<(u64, Tracker)> =
            lock(&self.hub.table).transfers.values().cloned().collect();
        // Newest first, so every UI shows recent transfers at the top.
        trackers.sort_by_key(|(seq, _)| std::cmp::Reverse(*seq));
        trackers.iter().filter_map(|(_, t)| t.snapshot()).collect()
    }

    /// Cancels a transfer. Idempotent: `Ok(false)` if it already ended or
    /// cancellation was already requested.
    pub fn cancel(&self, id: TransferId) -> Result<bool, RegistryError> {
        Ok(self.get(id)?.cancel())
    }

    /// Answers an incoming request that is in `AwaitingUser`.
    pub fn respond(&self, id: TransferId, decision: Decision) -> Result<(), RegistryError> {
        let tracker = self.get(id)?;
        if tracker.state() != TransferState::AwaitingUser {
            return Err(RegistryError::NotAwaitingDecision);
        }
        let tx = lock(&self.hub.table)
            .decisions
            .remove(&id)
            .ok_or(RegistryError::NotAwaitingDecision)?;
        tx.send(decision)
            .map_err(|_| RegistryError::NotAwaitingDecision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;

    fn peer() -> PeerInfo {
        PeerInfo {
            device_id: "peer".into(),
            display_name: "Peer".into(),
            platform: Platform::Unknown,
            app_version: "0".into(),
        }
    }

    fn file() -> Vec<OfferedFile> {
        vec![OfferedFile {
            relative_path: "a.txt".into(),
            size: 10,
        }]
    }

    #[tokio::test]
    async fn list_is_newest_first() {
        let reg = TransferRegistry::new(RegistryLimits {
            max_active: 64,
            ..RegistryLimits::default()
        });
        let ids: Vec<_> = (0..20)
            .map(|_| reg.outgoing().unwrap().id().unwrap())
            .collect();
        let listed: Vec<_> = reg.list().iter().map(|s| s.transfer_id).collect();
        let newest_first: Vec<_> = ids.into_iter().rev().collect();
        assert_eq!(listed, newest_first);
    }

    #[tokio::test]
    async fn outgoing_lifecycle_emits_validated_events() {
        let reg = TransferRegistry::default();
        let mut events = reg.subscribe();
        let t = reg.outgoing().unwrap();
        let id = t.id().unwrap();
        assert!(
            matches!(events.recv().await.unwrap(), TransferEvent::Created(s) if s.state == TransferState::Draft)
        );
        t.mark_preparing().unwrap();
        t.mark_connecting().unwrap();
        // Illegal: cannot jump to Transferring.
        assert!(t.transition(TransferState::Transferring).is_err());
        assert_eq!(t.state(), TransferState::Connecting);
        for to in [
            TransferState::Negotiating,
            TransferState::AwaitingReceiver,
            TransferState::Accepted,
            TransferState::Transferring,
            TransferState::Verifying,
            TransferState::Completed,
        ] {
            t.transition(to).unwrap();
        }
        let mut seen = Vec::new();
        while let Ok(ev) = events.try_recv() {
            if let TransferEvent::StateChanged { to, .. } = ev {
                seen.push(to);
            }
        }
        assert_eq!(seen.first(), Some(&TransferState::Preparing));
        assert_eq!(seen.last(), Some(&TransferState::Completed));
        assert_eq!(reg.snapshot(id).unwrap().state, TransferState::Completed);
        // Terminal: cancel is a no-op, and no further transitions.
        assert!(!t.cancel());
        assert_eq!(reg.cancel(id), Ok(false));
        assert!(t.transition(TransferState::Failed).is_err());
    }

    #[tokio::test]
    async fn cancellation_is_idempotent() {
        let reg = TransferRegistry::default();
        let t = reg.outgoing().unwrap();
        let id = t.id().unwrap();
        assert_eq!(reg.cancel(id), Ok(true));
        assert_eq!(reg.cancel(id), Ok(false));
        assert!(!t.cancel());
        assert!(t.cancel_token().is_cancelled());
        assert_eq!(reg.cancel(new_transfer_id()), Err(RegistryError::NotFound));
    }

    #[tokio::test]
    async fn incoming_approval_and_limits() {
        let reg = TransferRegistry::new(RegistryLimits {
            max_active: 8,
            max_pending_incoming: 1,
            history: 100,
        });
        let mut events = reg.subscribe();
        let a = reg.incoming();
        assert!(
            a.snapshot().is_none(),
            "invisible before the request arrives"
        );
        let id = new_transfer_id();
        a.bind_incoming(id, &peer(), file(), 10).unwrap();
        // Responding before the request awaits a decision is refused.
        assert_eq!(
            reg.respond(id, Decision::Accept),
            Err(RegistryError::NotAwaitingDecision)
        );
        a.transition(TransferState::AwaitingUser).unwrap();
        let offer = loop {
            if let TransferEvent::IncomingRequest(o) = events.recv().await.unwrap() {
                break o;
            }
        };
        assert_eq!(offer.transfer_id, id);
        assert_eq!(offer.total_bytes, 10);

        // A second pending request exceeds max_pending_incoming.
        let b = reg.incoming();
        assert_eq!(
            b.bind_incoming(new_transfer_id(), &peer(), file(), 10),
            Err(RegistryError::Busy)
        );

        let decided = tokio::spawn({
            let a = a.clone();
            async move { a.user_decision().await }
        });
        tokio::task::yield_now().await;
        reg.respond(id, Decision::Accept).unwrap();
        assert_eq!(decided.await.unwrap(), Decision::Accept);
        assert_eq!(
            reg.respond(id, Decision::Accept),
            Err(RegistryError::NotAwaitingDecision),
            "a decision is taken once"
        );
    }

    #[test]
    fn errors_map_to_terminal_states() {
        let cases = [
            (ErrorCode::Cancelled, TransferState::Cancelled),
            (ErrorCode::RejectedByReceiver, TransferState::Rejected),
            (ErrorCode::RequestExpired, TransferState::Expired),
            (ErrorCode::ConnectionLost, TransferState::Failed),
        ];
        for (code, expected) in cases {
            let t = Tracker::detached(Direction::Receive);
            t.transition(TransferState::AwaitingUser).unwrap();
            t.settle_error(&TransferError {
                code,
                origin: Origin::Local,
                detail: String::new(),
            });
            assert_eq!(t.state(), expected, "{code:?}");
        }
        // Expiry while streaming is not a legal Expired: it becomes Failed.
        let t = Tracker::detached(Direction::Send);
        for s in [
            TransferState::Preparing,
            TransferState::Connecting,
            TransferState::Negotiating,
            TransferState::AwaitingReceiver,
            TransferState::Accepted,
            TransferState::Transferring,
        ] {
            t.transition(s).unwrap();
        }
        t.settle_error(&TransferError {
            code: ErrorCode::RequestExpired,
            origin: Origin::Peer,
            detail: String::new(),
        });
        assert_eq!(t.state(), TransferState::Failed);
    }

    #[test]
    fn progress_is_clamped() {
        let t = Tracker::detached(Direction::Receive);
        t.set_manifest(file(), 10);
        t.update_progress(|p| {
            p.bytes_done = 99;
            p.files_done = 5;
        });
        let p = *t.subscribe_progress().borrow();
        assert_eq!((p.bytes_done, p.files_done), (10, 1));
    }
}
