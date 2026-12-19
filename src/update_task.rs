//! Update checks and installation for the Windows programs: the glue between [`crate::update`]
//! (logic, tested with a fake network) and the real HTTPS transport. Shared by the CLI and the GUI.

use crate::http_win::UreqHttp;
use crate::store;
use crate::update::{self, CheckState, ExeKind, Release, Version};
use std::path::PathBuf;
use std::time::Duration;

/// Where the time and result of the last check are kept.
pub fn state_path() -> PathBuf {
    store::config_dir().join("update_state.txt")
}

/// What the background check tells the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateEvent {
    /// A newer version exists (from the last check or a fresh one).
    Available(Version),
    /// A check failed. Sent once per run; being offline is not worth repeating.
    CheckFailed(String),
    /// Checking is impossible on this machine.
    Disabled(String),
}

/// Look for a new release now and then (about once a day) and report it through `notify`. Never
/// installs anything.
pub fn spawn_background_check(notify: impl Fn(UpdateEvent) + Send + 'static) {
    std::thread::spawn(move || {
        let Some(current) = Version::current() else { return };
        let path = state_path();
        if let Some(newer) = CheckState::load(&path).newer_than(&current) {
            notify(UpdateEvent::Available(newer));
        }
        let http = match UreqHttp::new() {
            Ok(h) => h,
            Err(e) => return notify(UpdateEvent::Disabled(e)),
        };
        std::thread::sleep(Duration::from_secs(10)); // stay out of the way of start-up
        let mut warned = false;
        loop {
            if CheckState::load(&path).due(update::now_secs()) {
                match update::check_and_record(&http, &path, &current, update::now_secs()) {
                    Ok(Some(release)) => notify(UpdateEvent::Available(release.version)),
                    Ok(None) => {}
                    Err(e) if !warned => {
                        warned = true;
                        notify(UpdateEvent::CheckFailed(e));
                    }
                    Err(_) => {}
                }
            }
            std::thread::sleep(Duration::from_secs(60 * 60));
        }
    });
}

/// Ask GitHub now, record the result, and return the release if it is newer than this build.
pub fn check_now() -> Result<Option<Release>, String> {
    let current = Version::current().ok_or_else(|| format!("this build has an unreadable version ({})", update::VERSION))?;
    let http = UreqHttp::new()?;
    update::check_and_record(&http, &state_path(), &current, update::now_secs())
}

/// Download `release`, verify it (checksum + signature) and replace the programs next to the
/// running one. Returns the files that were written. `kind` says which program is running.
pub fn install(release: &Release, kind: ExeKind) -> Result<Vec<PathBuf>, String> {
    let http = UreqHttp::new()?;
    let exes = update::download_verified(&http, release, update::PUBLIC_KEY_HEX).map_err(|e| format!("not installing: {e}"))?;
    let running = std::env::current_exe().map_err(|e| format!("cannot locate the running program: {e}"))?;
    let targets = update::plan_targets(&running, kind, exes);
    update::install_exes(&targets).map_err(|e| format!("could not replace the program files: {e}"))?;
    Ok(targets.into_iter().map(|(p, _)| p).collect())
}
