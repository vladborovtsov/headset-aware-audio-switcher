//! The "started" notification.
//!
//! It is attached to the tray icon (`Shell_NotifyIcon`), which Windows 10 and 11 show as an
//! ordinary notification. That needs no registry entry and no Start menu shortcut, unlike the
//! newer toast API, which requires the program to be registered first.

use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_MODIFY, NOTIFYICONDATAW,
};

/// The id `tray-icon` gives the first (and here only) icon it creates.
const ICON_ID: u32 = 1;
/// At sign-in the taskbar may not be ready yet; keep trying this many times, a second apart.
const ATTEMPTS: u32 = 60;
/// How long the notification stays before the program removes it.
const SHOWN_FOR: Duration = Duration::from_secs(10);

/// Tell the user the program has started, then take the notification away again. `window` is the
/// tray icon's window. Returns at once; the work happens on its own thread.
pub fn announce_start(window: isize) {
    std::thread::spawn(move || {
        for _ in 0..ATTEMPTS {
            std::thread::sleep(Duration::from_secs(1));
            if set_balloon(window, "Headset-aware audio switcher", "Started and running in the tray.") {
                std::thread::sleep(SHOWN_FOR);
                set_balloon(window, "", ""); // empty text removes it
                return;
            }
        }
    });
}

/// Show (or, with empty `text`, remove) the icon's notification.
fn set_balloon(window: isize, title: &str, text: &str) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(window as *mut _),
        uID: ICON_ID,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    copy_wide(&mut data.szInfoTitle, title);
    copy_wide(&mut data.szInfo, text);
    // SAFETY: `data` is a fully initialised NOTIFYICONDATAW with its size set; a stale window
    // handle only makes the call fail.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() }
}

/// Copy `text` into a fixed buffer, cut to fit, always NUL-terminated.
fn copy_wide(into: &mut [u16], text: &str) {
    let room = into.len().saturating_sub(1);
    for (slot, unit) in into.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = unit;
    }
}
