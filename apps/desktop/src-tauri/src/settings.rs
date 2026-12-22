//! User settings persisted per profile (`settings.json` in the app data dir).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xshare_core::{CoreError, CoreErrorCode, IncomingPolicy};

/// Desktop preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Name shown to other devices.
    pub display_name: String,
    /// Default folder for accepted files.
    pub receive_dir: PathBuf,
    /// Listen and announce while the app is open.
    pub visible: bool,
    /// Who may send to this device.
    pub incoming_policy: IncomingPolicy,
}

impl Settings {
    /// Defaults: the computer's name, the Downloads folder, visible.
    pub fn defaults(downloads: Option<PathBuf>, home: Option<PathBuf>) -> Self {
        Self {
            display_name: default_name(),
            receive_dir: downloads.or(home).unwrap_or_else(|| PathBuf::from(".")),
            visible: true,
            incoming_policy: IncomingPolicy::AskEveryone,
        }
    }

    /// Loads `path`, falling back to `defaults` when absent or unreadable.
    pub fn load_or(path: &Path, defaults: Self) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(defaults)
    }

    /// Writes atomically (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        let io = |e: std::io::Error| {
            CoreError::new(CoreErrorCode::StorageUnavailable, format!("settings: {e}"))
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))?;
        std::fs::write(&tmp, bytes).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(io)
    }
}

/// The computer's name, trimmed to a valid display name.
fn default_name() -> String {
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    let host = host.trim_end_matches(".local").replace('-', " ");
    let name: String = host.chars().filter(|c| !c.is_control()).take(48).collect();
    let name = name.trim();
    if name.is_empty() {
        "My computer".into()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p/settings.json");
        let d = Settings::defaults(Some(dir.path().into()), None);
        assert_eq!(
            Settings::load_or(&path, d.clone()),
            d,
            "missing file -> defaults"
        );
        let mut s = d.clone();
        s.display_name = "Studio Mac".into();
        s.visible = false;
        s.save(&path).unwrap();
        assert_eq!(Settings::load_or(&path, d.clone()), s);
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(
            Settings::load_or(&path, d.clone()),
            d,
            "corrupt file -> defaults"
        );
        assert!(!default_name().is_empty());
    }
}
