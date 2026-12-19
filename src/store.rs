//! Persists the last non-adapter default output device between runs.

use crate::switcher::SavedStore;
use std::fs;
use std::path::PathBuf;

pub struct FileStore {
    path: PathBuf,
}

/// Where the program keeps its small state files (remembered output, update check time).
///
/// * Windows: an `appdata` folder **next to the executable** (portable; nothing is written to
///   `%APPDATA%` or the registry). The folder must be writable, so do not put the exe under
///   `Program Files`.
/// * Linux and macOS: `$XDG_CONFIG_HOME/headset-aware-audio-switcher`, or
///   `~/.config/headset-aware-audio-switcher` when that is not set.
pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("appdata")))
            .unwrap_or_else(|| PathBuf::from("appdata"))
    }
    #[cfg(not(windows))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("headset-aware-audio-switcher")
    }
}

impl FileStore {
    /// `<config dir>/saved_default.txt`.
    pub fn default_location() -> Self {
        Self { path: config_dir().join("saved_default.txt") }
    }
}

impl SavedStore for FileStore {
    fn load(&self) -> Option<String> {
        let text = fs::read_to_string(&self.path).ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_dir_has_the_expected_name() {
        let dir = config_dir();
        #[cfg(windows)]
        assert!(dir.ends_with("appdata"), "{dir:?}");
        #[cfg(not(windows))]
        assert!(dir.ends_with("headset-aware-audio-switcher"), "{dir:?}");
    }

    #[test]
    fn saved_output_round_trips() {
        let dir = std::env::temp_dir().join(format!("hoas-store-{}", std::process::id()));
        let store = FileStore { path: dir.join("sub").join("saved_default.txt") };
        assert_eq!(store.load(), None);
        store.save("{0.0.0.00000000}.{abc}");
        assert_eq!(store.load().as_deref(), Some("{0.0.0.00000000}.{abc}"));
        store.save("other");
        assert_eq!(store.load().as_deref(), Some("other"));
        let _ = fs::remove_dir_all(dir);
    }
}
