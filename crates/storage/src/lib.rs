//! # xshare-storage
//!
//! Safe receive-side storage (see `docs/SECURITY.md` §5, `docs/PROTOCOL.md` §10.7).
//!
//! ## Provides (T-003)
//! - [`ReceiveRoot`]: a destination directory into which validated relative
//!   paths are materialized, refusing to traverse symlinks or non-directories.
//! - [`PartialFile`]: a clearly-marked temporary file (`.<tag>.xshare-partial`)
//!   that is removed unless explicitly finalized.
//! - Finalization that never overwrites: the final name is claimed atomically
//!   (`create_new`), auto-renaming to `name (1).ext`, `name (2).ext`, … on conflict.
//!
//! ## Boundaries
//! - Every received-file write passes through this crate.
//! - Desktop prototype only: destinations are local directory paths. Mobile
//!   destinations (SAF / document pickers) are adapter-supplied handles (T-011).
//! - Known limitation: parent-directory checks are check-then-act, so a local
//!   attacker racing to swap a directory for a symlink is out of scope for
//!   the prototype (tracked for hardening, T-012).

use std::io;
use std::path::{Path, PathBuf};

use tokio::fs::{self, File, OpenOptions};
use tokio::io::AsyncWriteExt;
use xshare_protocol::validate_relative_path;

/// Suffix of temporary files written during a transfer.
pub const PARTIAL_SUFFIX: &str = ".xshare-partial";

/// Maximum `name (n).ext` attempts before giving up.
const MAX_RENAME_ATTEMPTS: u32 = 9_999;

/// Maximum file-name length in bytes on mainstream filesystems.
const MAX_NAME_BYTES: usize = 255;

/// Category of a storage failure (maps onto protocol error codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageErrorKind {
    /// The disk is full.
    InsufficientSpace,
    /// The OS denied access.
    PermissionDenied,
    /// The path is unsafe (traversal, symlinked or non-directory parent, bad tag).
    UnsafePath,
    /// The destination root is missing or not a directory.
    InvalidDestination,
    /// No free `name (n).ext` could be found.
    NameConflict,
    /// Any other I/O failure.
    Io,
}

/// A storage failure. The message never contains file contents.
#[derive(Debug, thiserror::Error)]
#[error("{kind:?}: {message}")]
pub struct StorageError {
    /// Failure category.
    pub kind: StorageErrorKind,
    /// Diagnostic description.
    pub message: String,
}

impl StorageError {
    fn new(kind: StorageErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn io(context: &str, err: &io::Error) -> Self {
        let kind = match err.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                StorageErrorKind::InsufficientSpace
            }
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                StorageErrorKind::PermissionDenied
            }
            _ => StorageErrorKind::Io,
        };
        Self::new(kind, format!("{context}: {err}"))
    }
}

/// Space left free on the destination after a transfer, so receiving never
/// fills the disk completely. Proposed value (T-012); not measured.
pub const SPACE_HEADROOM: u64 = 32 * 1024 * 1024;

/// A destination directory for one incoming transfer.
#[derive(Debug)]
pub struct ReceiveRoot {
    root: PathBuf,
    created_dirs: Vec<PathBuf>,
}

impl ReceiveRoot {
    /// Opens an existing destination directory.
    pub async fn open(dir: &Path) -> Result<Self, StorageError> {
        let root = fs::canonicalize(dir).await.map_err(|e| {
            StorageError::new(
                StorageErrorKind::InvalidDestination,
                format!("destination: {e}"),
            )
        })?;
        let meta = fs::metadata(&root)
            .await
            .map_err(|e| StorageError::io("destination", &e))?;
        if !meta.is_dir() {
            return Err(StorageError::new(
                StorageErrorKind::InvalidDestination,
                "destination is not a directory",
            ));
        }
        Ok(Self {
            root,
            created_dirs: Vec::new(),
        })
    }

    /// The canonical destination directory.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Checks that the destination's file system has room for `bytes` plus
    /// [`SPACE_HEADROOM`]. If the OS cannot report free space, the check is
    /// skipped and a full disk is still caught when a write fails.
    pub fn ensure_space(&self, bytes: u64) -> Result<(), StorageError> {
        let Ok(available) = fs4::available_space(&self.root) else {
            return Ok(());
        };
        let needed = bytes.saturating_add(SPACE_HEADROOM);
        if available < needed {
            return Err(StorageError::new(
                StorageErrorKind::InsufficientSpace,
                format!(
                    "not enough free space: {bytes} bytes to receive, {available} bytes free \
                     (keeping {SPACE_HEADROOM} bytes spare)"
                ),
            ));
        }
        Ok(())
    }

    /// Creates the temporary file for `relative_path`, creating missing parent
    /// directories. `tag` (e.g. the file ID) names the temp file and must
    /// match `[a-z0-9-]{1,64}`.
    pub async fn create_partial(
        &mut self,
        relative_path: &str,
        tag: &str,
    ) -> Result<PartialFile, StorageError> {
        // Defense in depth: the protocol layer already validated this path.
        validate_relative_path(relative_path)
            .map_err(|e| StorageError::new(StorageErrorKind::UnsafePath, e.to_string()))?;
        let tag_ok = !tag.is_empty()
            && tag.len() <= 64
            && tag
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !tag_ok {
            return Err(StorageError::new(
                StorageErrorKind::UnsafePath,
                "invalid temp tag",
            ));
        }
        let mut segments: Vec<&str> = relative_path.split('/').collect();
        let file_name = segments.pop().unwrap_or_default().to_owned();
        let mut dir = self.root.clone();
        for segment in segments {
            dir.push(segment);
            self.ensure_real_dir(&dir).await?;
        }
        let temp_path = dir.join(format!(".{tag}{PARTIAL_SUFFIX}"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .await
            .map_err(|e| StorageError::io("creating temporary file", &e))?;
        Ok(PartialFile {
            temp_path,
            dir,
            file_name,
            file: Some(file),
            written: 0,
            state: PartialState::Open,
        })
    }

    async fn ensure_real_dir(&mut self, dir: &Path) -> Result<(), StorageError> {
        match fs::symlink_metadata(dir).await {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(()),
            Ok(_) => Err(StorageError::new(
                StorageErrorKind::UnsafePath,
                "a parent path exists and is not a real directory",
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(dir)
                    .await
                    .map_err(|e| StorageError::io("creating directory", &e))?;
                self.created_dirs.push(dir.to_owned());
                Ok(())
            }
            Err(e) => Err(StorageError::io("inspecting directory", &e)),
        }
    }

    /// Removes directories this root created that are still empty (used after
    /// a failed or cancelled transfer). Best-effort.
    pub async fn remove_empty_created_dirs(&mut self) {
        while let Some(dir) = self.created_dirs.pop() {
            let _ = fs::remove_dir(&dir).await;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartialState {
    Open,
    Completed,
    Finalized,
}

/// A temporary file being received. Dropped or discarded partial files are
/// deleted; only [`PartialFile::finalize`] produces a visible file.
#[derive(Debug)]
pub struct PartialFile {
    temp_path: PathBuf,
    dir: PathBuf,
    file_name: String,
    file: Option<File>,
    written: u64,
    state: PartialState,
}

impl PartialFile {
    /// Bytes written so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Appends a chunk.
    pub async fn write_chunk(&mut self, chunk: &[u8]) -> Result<(), StorageError> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| StorageError::new(StorageErrorKind::Io, "file is closed"))?;
        file.write_all(chunk)
            .await
            .map_err(|e| StorageError::io("writing", &e))?;
        self.written += chunk.len() as u64;
        Ok(())
    }

    /// Flushes and syncs the data to disk and closes the handle. Call after
    /// integrity verification succeeds and before [`Self::finalize`].
    pub async fn complete(&mut self) -> Result<(), StorageError> {
        if let Some(mut file) = self.file.take() {
            file.flush()
                .await
                .map_err(|e| StorageError::io("flushing", &e))?;
            file.sync_all()
                .await
                .map_err(|e| StorageError::io("syncing", &e))?;
        }
        self.state = PartialState::Completed;
        Ok(())
    }

    /// Moves the completed temp file to its final name without overwriting
    /// anything, auto-renaming on conflict. Returns the final path.
    pub async fn finalize(mut self) -> Result<PathBuf, StorageError> {
        if self.state != PartialState::Completed {
            return Err(StorageError::new(
                StorageErrorKind::Io,
                "finalize before complete",
            ));
        }
        for attempt in 0..=MAX_RENAME_ATTEMPTS {
            let candidate = self.dir.join(candidate_name(&self.file_name, attempt));
            // Atomically claim the name. `create_new` also refuses existing symlinks.
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
                .await
            {
                Ok(placeholder) => {
                    drop(placeholder);
                    if let Err(e) = fs::rename(&self.temp_path, &candidate).await {
                        let _ = fs::remove_file(&candidate).await;
                        return Err(StorageError::io("finalizing", &e));
                    }
                    self.state = PartialState::Finalized;
                    return Ok(candidate);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(StorageError::io("claiming final name", &e)),
            }
        }
        Err(StorageError::new(
            StorageErrorKind::NameConflict,
            "no free file name",
        ))
    }

    /// Deletes the temporary file.
    pub async fn discard(mut self) {
        self.file = None;
        let _ = fs::remove_file(&self.temp_path).await;
        self.state = PartialState::Finalized;
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if self.state != PartialState::Finalized {
            self.file = None;
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}

/// `name.ext` → `name (n).ext` (n ≥ 1), keeping the result ≤ 255 bytes.
fn candidate_name(file_name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return file_name.to_owned();
    }
    let (stem, ext) = match file_name.rfind('.') {
        Some(i) if i > 0 => file_name.split_at(i),
        _ => (file_name, ""),
    };
    let suffix = format!(" ({attempt})");
    let budget = MAX_NAME_BYTES.saturating_sub(suffix.len() + ext.len());
    let mut cut = stem.len().min(budget);
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{suffix}{ext}", &stem[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_names() {
        assert_eq!(candidate_name("a.txt", 0), "a.txt");
        assert_eq!(candidate_name("a.txt", 2), "a (2).txt");
        assert_eq!(candidate_name(".bashrc", 1), ".bashrc (1)");
        assert_eq!(candidate_name("noext", 1), "noext (1)");
        let long = format!("{}.bin", "é".repeat(126));
        let c = candidate_name(&long, 12);
        assert!(c.len() <= MAX_NAME_BYTES && c.ends_with(" (12).bin"), "{c}");
    }

    async fn root() -> (tempfile::TempDir, ReceiveRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = ReceiveRoot::open(dir.path()).await.unwrap();
        (dir, root)
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = walk(dir)
            .into_iter()
            .map(|p| {
                p.strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        v.sort();
        v
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                out.push(p.clone());
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    #[tokio::test]
    async fn finalize_never_overwrites() {
        let (dir, mut root) = root().await;
        std::fs::write(dir.path().join("a.txt"), b"original").unwrap();
        let mut p = root.create_partial("a.txt", "f1").await.unwrap();
        p.write_chunk(b"new").await.unwrap();
        p.complete().await.unwrap();
        let path = p.finalize().await.unwrap();
        assert_eq!(path.file_name().unwrap(), "a (1).txt");
        assert_eq!(
            std::fs::read(dir.path().join("a.txt")).unwrap(),
            b"original"
        );
        assert_eq!(std::fs::read(path).unwrap(), b"new");
        assert_eq!(entries(dir.path()), ["a (1).txt", "a.txt"]);
    }

    #[tokio::test]
    async fn dropped_partial_and_created_dirs_are_cleaned_up() {
        let (dir, mut root) = root().await;
        let mut p = root.create_partial("x/y/z.bin", "f2").await.unwrap();
        p.write_chunk(b"partial").await.unwrap();
        assert_eq!(entries(dir.path()), ["x", "x/y", "x/y/.f2.xshare-partial"]);
        drop(p);
        root.remove_empty_created_dirs().await;
        assert!(entries(dir.path()).is_empty());
    }

    #[tokio::test]
    async fn rejects_unsafe_inputs() {
        let (dir, mut root) = root().await;
        assert!(root.create_partial("../x", "f").await.is_err());
        assert!(root.create_partial("ok.txt", "../f").await.is_err());
        std::fs::write(dir.path().join("file"), b"").unwrap();
        let err = root
            .create_partial("file/inner.txt", "f")
            .await
            .unwrap_err();
        assert_eq!(err.kind, StorageErrorKind::UnsafePath);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_symlinked_parent() {
        let (dir, mut root) = root().await;
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        let err = root.create_partial("link/evil.txt", "f").await.unwrap_err();
        assert_eq!(err.kind, StorageErrorKind::UnsafePath);
        assert!(entries(outside.path()).is_empty());
    }
}
