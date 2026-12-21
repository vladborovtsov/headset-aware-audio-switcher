//! Keeping the window off the screen while it starts minimized.
//!
//! eframe shows every window once it has painted its first frame, also one that was created
//! hidden, so starting in the tray means hiding the window again right after that. A "cloaked"
//! window is not drawn by Windows at all, which keeps that moment from flashing on screen.

use eframe::CreationContext;
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};

/// A window that is cloaked until [`Cloak::lift`] (or until this value is dropped).
pub struct Cloak {
    hwnd: HWND,
}

impl Cloak {
    /// Cloak the app's window. `None` if it has no Win32 handle or Windows refuses; then the
    /// window just flashes briefly.
    pub fn new(cc: &CreationContext<'_>) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = cc.window_handle().ok()?.as_raw() else { return None };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        set(hwnd, true).then_some(Self { hwnd })
    }

    pub fn lift(self) {
        // Dropping does it.
    }
}

impl Drop for Cloak {
    fn drop(&mut self) {
        set(self.hwnd, false);
    }
}

fn set(hwnd: HWND, cloaked: bool) -> bool {
    let value = BOOL::from(cloaked);
    // SAFETY: `hwnd` is the app's own window and `value` is a BOOL, as DWMWA_CLOAK expects.
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, (&value as *const BOOL).cast(), std::mem::size_of::<BOOL>() as u32).is_ok()
    }
}
