//! Persists the last non-adapter default output device between runs.

use crate::switcher::SavedStore;
use std::fs;
use std::path::PathBuf;

pub struct FileStore {
    path: PathBuf,
    /// Location used before the project was renamed; read as a fallback so the remembered
    /// output survives the upgrade.
    legacy_path: PathBuf,
}

/// Base folder for settings: `%APPDATA%` on Windows, `~/.config` elsewhere.
fn base_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `%APPDATA%\headset-aware-audio-switcher` (Windows) or `~/.config/headset-aware-audio-switcher`.
pub fn config_dir() -> PathBuf {
    base_dir().join("headset-aware-audio-switcher")
}

impl FileStore {
    /// `<config dir>/saved_default.txt`.
    pub fn default_location() -> Self {
        Self {
            path: config_dir().join("saved_default.txt"),
            legacy_path: base_dir().join("psaudio-switch").join("saved_default.txt"),
        }
    }
}

impl SavedStore for FileStore {
    fn load(&self) -> Option<String> {
        let text = fs::read_to_string(&self.path).or_else(|_| fs::read_to_string(&self.legacy_path)).ok()?;
        let id = text.trim();
        (!id.is_empty()).then(|| id.to_string())
    }

    fn save(&self, id: &str) {
        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Err(e) = fs::write(&self.path, id) {
            eprintln!("warning: could not save {}: {e}", self.path.display());
        }
    }
}
