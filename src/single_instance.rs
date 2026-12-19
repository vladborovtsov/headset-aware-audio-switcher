//! Only one watcher may change the default output at a time: two would fight over it. Both the
//! CLI `run` command and the GUI take this lock.

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Held for as long as this process is the watcher. Keep it on the thread that created it.
pub struct InstanceLock(HANDLE);

impl InstanceLock {
    /// `Ok(Some(lock))` when this is the only watcher, `Ok(None)` when another one is running.
    pub fn acquire() -> Result<Option<Self>, String> {
        unsafe {
            let handle = CreateMutexW(None, false, w!("Local\\headset-aware-audio-switcher-watcher"))
                .map_err(|e| format!("cannot create the single-instance lock: {e}"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return Ok(None);
            }
            Ok(Some(Self(handle)))
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
