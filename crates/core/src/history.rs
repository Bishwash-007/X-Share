//! Finished transfers kept across restarts (`docs/RUST_CORE_API.md`).
//!
//! Stored in `transfer-history.json` next to the trust store, written
//! atomically (temporary file, then rename). It holds file names and where
//! they are on this device, so it is never sent to peers or logged. Clearing
//! it never touches the files themselves.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::types::{FileLocation, TransferSnapshot};

/// File name inside `data_dir`.
pub(crate) const HISTORY_FILE: &str = "transfer-history.json";
/// Most transfers kept; the oldest are dropped first.
pub(crate) const MAX_HISTORY: usize = 500;
/// Files kept per transfer in history. Larger folders keep their first files.
pub(crate) const MAX_HISTORY_FILES: usize = 200;
const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct FileFormat {
    version: u32,
    transfers: Vec<TransferSnapshot>,
}

/// The history, in memory and (optionally) on disk.
#[derive(Debug, Default)]
pub(crate) struct HistoryStore {
    path: Option<PathBuf>,
    /// Newest first.
    transfers: Vec<TransferSnapshot>,
    /// Locations reported before the transfer was recorded.
    pending: HashMap<String, Vec<FileLocation>>,
    /// Removed by clear/forget in this session (the registry still knows them).
    removed: HashSet<String>,
}

impl HistoryStore {
    /// History kept only in memory (tests, no `data_dir`).
    pub(crate) fn in_memory() -> Self {
        Self::default()
    }

    /// Loads `path`. A damaged or newer file is moved aside to `<name>.bad`
    /// and history starts empty; the returned message explains it.
    pub(crate) fn open(path: &Path) -> (Self, Option<String>) {
        let mut store = Self {
            path: Some(path.to_owned()),
            ..Self::default()
        };
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (store, None),
            Err(e) => return (store, Some(format!("transfer history unreadable: {e}"))),
        };
        match serde_json::from_slice::<FileFormat>(&bytes) {
            Ok(f) if f.version == FORMAT_VERSION => {
                store.transfers = f.transfers;
                store.sort_and_cap();
                (store, None)
            }
            _ => {
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                (
                    store,
                    Some("transfer history was damaged; started a new one".into()),
                )
            }
        }
    }

    /// Records a finished transfer (replacing an earlier record of it).
    pub(crate) fn record(&mut self, mut snapshot: TransferSnapshot) -> std::io::Result<()> {
        if self.removed.contains(&snapshot.id.0) {
            return Ok(());
        }
        if let Some(locations) = self.pending.remove(&snapshot.id.0) {
            apply(&mut snapshot, &locations);
        } else if let Some(old) = self.get(&snapshot.id.0) {
            // Keep locations an earlier record already had.
            let old: Vec<FileLocation> = old
                .files
                .iter()
                .filter_map(|f| {
                    f.location.clone().map(|location| FileLocation {
                        name: f.name.clone(),
                        location,
                    })
                })
                .collect();
            apply(&mut snapshot, &old);
        }
        if let Some(peer) = snapshot.peer.as_mut() {
            peer.endpoint = None;
        }
        // A folder can hold thousands of files; history keeps the first ones
        // (files_total still says how many there were).
        snapshot.files.truncate(MAX_HISTORY_FILES);
        self.transfers.retain(|t| t.id != snapshot.id);
        self.transfers.push(snapshot);
        self.sort_and_cap();
        self.save()
    }

    /// Sets where files of `id` are; kept until the transfer is recorded if
    /// it has not ended yet.
    pub(crate) fn set_locations(
        &mut self,
        id: &str,
        locations: &[FileLocation],
    ) -> std::io::Result<()> {
        match self.transfers.iter_mut().find(|t| t.id.0 == id) {
            Some(t) => {
                apply(t, locations);
                self.save()
            }
            None => {
                self.pending
                    .entry(id.to_owned())
                    .or_default()
                    .extend_from_slice(locations);
                Ok(())
            }
        }
    }

    /// A recorded transfer.
    pub(crate) fn get(&self, id: &str) -> Option<&TransferSnapshot> {
        self.transfers.iter().find(|t| t.id.0 == id)
    }

    /// Whether `id` was cleared or forgotten in this session.
    pub(crate) fn was_removed(&self, id: &str) -> bool {
        self.removed.contains(id)
    }

    /// All records, newest first.
    pub(crate) fn list(&self) -> &[TransferSnapshot] {
        &self.transfers
    }

    /// Forgets everything.
    pub(crate) fn clear(&mut self) -> std::io::Result<()> {
        self.removed
            .extend(self.transfers.drain(..).map(|t| t.id.0));
        self.pending.clear();
        self.save()
    }

    /// Forgets the transfers with one device.
    pub(crate) fn forget(&mut self, device_id: &str) -> std::io::Result<()> {
        let (gone, kept): (Vec<_>, Vec<_>) = self
            .transfers
            .drain(..)
            .partition(|t| t.peer.as_ref().is_some_and(|p| p.id.0 == device_id));
        self.transfers = kept;
        self.removed.extend(gone.into_iter().map(|t| t.id.0));
        self.save()
    }

    /// Marks a live transfer removed (cleared before it was recorded).
    pub(crate) fn mark_removed(&mut self, id: &str) {
        self.removed.insert(id.to_owned());
        self.pending.remove(id);
    }

    fn sort_and_cap(&mut self) {
        self.transfers
            .sort_by_key(|t| Reverse(t.ended_at_ms.unwrap_or(0)));
        self.transfers.truncate(MAX_HISTORY);
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let json = serde_json::to_vec(&FileFormat {
            version: FORMAT_VERSION,
            transfers: self.transfers.clone(),
        })
        .map_err(std::io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }
}

fn apply(snapshot: &mut TransferSnapshot, locations: &[FileLocation]) {
    for loc in locations {
        if let Some(f) = snapshot.files.iter_mut().find(|f| f.name == loc.name) {
            f.location = Some(loc.location.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;

    fn snap(id: &str, peer: &str, ended: u64) -> TransferSnapshot {
        TransferSnapshot {
            id: TransferId(id.into()),
            direction: TransferDirection::Receive,
            peer: Some(DeviceSummary {
                id: DeviceId(peer.into()),
                fingerprint: String::new(),
                display_name: peer.into(),
                platform: Platform::Linux,
                endpoint: None,
                protocol_versions: Vec::new(),
                trust: TrustState::Unknown,
                last_seen_ms: 0,
            }),
            state: TransferState::Completed,
            files: vec![FileSummary {
                name: "a.txt".into(),
                size: 1,
                location: None,
            }],
            total_bytes: 1,
            completed_bytes: 1,
            files_total: 1,
            files_completed: 1,
            bytes_per_second: None,
            error: None,
            ended_at_ms: Some(ended),
        }
    }

    #[test]
    fn a_huge_folder_keeps_only_its_first_files_in_history() {
        let mut h = HistoryStore::in_memory();
        let mut t = snap("t1", "p", 1);
        t.files = (0..1_500)
            .map(|i| FileSummary {
                name: format!("Big/{i:05}.bin"),
                size: 1,
                location: None,
            })
            .collect();
        t.files_total = 1_500;
        h.record(t).unwrap();
        let kept = h.get("t1").unwrap();
        assert_eq!(kept.files.len(), MAX_HISTORY_FILES);
        assert_eq!(kept.files[0].name, "Big/00000.bin");
        assert_eq!(kept.files_total, 1_500);
    }

    fn loc(location: &str) -> Vec<FileLocation> {
        vec![FileLocation {
            name: "a.txt".into(),
            location: location.into(),
        }]
    }

    #[test]
    fn survives_reopening_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        let (mut h, warn) = HistoryStore::open(&path);
        assert!(warn.is_none());
        h.record(snap("t1", "bob", 1)).unwrap();
        h.record(snap("t2", "bob", 2)).unwrap();
        h.set_locations("t1", &loc("/x/a.txt")).unwrap();
        let (h, _) = HistoryStore::open(&path);
        let ids: Vec<_> = h.list().iter().map(|t| t.id.0.as_str()).collect();
        assert_eq!(ids, ["t2", "t1"]);
        assert_eq!(
            h.get("t1").unwrap().files[0].location.as_deref(),
            Some("/x/a.txt")
        );
        assert!(!dir.path().join("transfer-history.json.tmp").exists());
    }

    #[test]
    fn locations_reported_early_are_applied_on_record() {
        let mut h = HistoryStore::in_memory();
        h.set_locations("t1", &loc("content://x")).unwrap();
        h.record(snap("t1", "bob", 1)).unwrap();
        assert_eq!(
            h.get("t1").unwrap().files[0].location.as_deref(),
            Some("content://x")
        );
        // Recording again (e.g. a late state event) keeps them.
        h.record(snap("t1", "bob", 1)).unwrap();
        assert_eq!(
            h.get("t1").unwrap().files[0].location.as_deref(),
            Some("content://x")
        );
    }

    #[test]
    fn keeps_the_newest_500() {
        let mut h = HistoryStore::in_memory();
        for i in 0..=MAX_HISTORY as u64 {
            h.record(snap(&format!("t{i}"), "bob", i + 1)).unwrap();
        }
        assert_eq!(h.list().len(), MAX_HISTORY);
        assert!(h.get("t0").is_none(), "the oldest was dropped");
        assert!(h.get(&format!("t{MAX_HISTORY}")).is_some());
    }

    #[test]
    fn forget_removes_only_that_device() {
        let mut h = HistoryStore::in_memory();
        h.record(snap("t1", "bob", 1)).unwrap();
        h.record(snap("t2", "carol", 2)).unwrap();
        h.forget("bob").unwrap();
        assert!(h.get("t1").is_none() && h.get("t2").is_some());
        assert!(h.was_removed("t1"));
        // A late record of a forgotten transfer stays forgotten.
        h.record(snap("t1", "bob", 1)).unwrap();
        assert!(h.get("t1").is_none());
        h.clear().unwrap();
        assert!(h.list().is_empty());
    }

    #[test]
    fn damaged_or_newer_files_are_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        for content in [&b"{not json"[..], br#"{"version":99,"transfers":[]}"#] {
            std::fs::write(&path, content).unwrap();
            let (h, warn) = HistoryStore::open(&path);
            assert!(h.list().is_empty());
            assert!(warn.is_some());
            assert!(dir.path().join("transfer-history.json.bad").exists());
            assert!(!path.exists());
        }
    }
}
