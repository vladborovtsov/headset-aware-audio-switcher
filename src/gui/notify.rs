//! Windows notifications: "started" and "the output was switched".
//!
//! They are attached to the tray icon (`Shell_NotifyIcon`), which Windows 10 and 11 show as
//! ordinary notifications. That needs no registry entry and no Start menu shortcut, unlike the
//! newer toast API, which requires the program to be registered first.
//!
//! An icon has one notification at a time, so all of them go through one thread: a newer one
//! replaces the one before it, and the last one is removed after a while.

use headset_aware_audio_switcher::engine::Switched;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    title: String,
    text: String,
}

impl Notice {
    pub fn started() -> Self {
        Self { title: "Headset-aware audio switcher".into(), text: "Started and running in the tray.".into() }
    }

    pub fn switched(s: &Switched) -> Self {
        let (title, output) = match s {
            Switched::ToHeadset(output) => ("Sound switched to the headset", output),
            Switched::Back(output) => ("Sound switched back", output),
        };
        Self { title: title.into(), text: format!("Output: {output}") }
    }
}

#[derive(Clone, Copy)]
struct Timing {
    /// Before the first notification: the tray icon has only just been created.
    settle: Duration,
    /// Between attempts while Windows refuses it (at sign-in the taskbar may not be ready yet).
    retry: Duration,
    attempts: u32,
    /// How long a notification stays at least before a newer one replaces it.
    at_least: Duration,
    /// How long the last one stays before it is removed.
    at_most: Duration,
}

const TIMING: Timing = Timing {
    settle: Duration::from_secs(1),
    retry: Duration::from_secs(1),
    attempts: 60,
    at_least: Duration::from_secs(3),
    at_most: Duration::from_secs(10),
};

/// Shows notifications; cheap to call from the UI thread. Its thread ends when this is dropped.
pub struct Notifier {
    tx: Sender<Notice>,
}

impl Notifier {
    /// `window` is the tray icon's window.
    #[cfg(windows)]
    pub fn new(window: isize) -> Self {
        Self::start(TIMING, move |notice| balloon::set(window, notice))
    }

    /// `set` shows a notice, or removes the current one (`None`); false when that did not work.
    fn start(timing: Timing, set: impl FnMut(Option<&Notice>) -> bool + Send + 'static) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || work(&rx, timing, set));
        Self { tx }
    }

    pub fn show(&self, notice: Notice) {
        let _ = self.tx.send(notice);
    }
}

fn work(rx: &Receiver<Notice>, timing: Timing, mut set: impl FnMut(Option<&Notice>) -> bool) {
    std::thread::sleep(timing.settle);
    while let Ok(first) = rx.recv() {
        let mut notice = first;
        loop {
            let shown = (0..timing.attempts).any(|i| {
                if i > 0 {
                    std::thread::sleep(timing.retry);
                }
                set(Some(&notice))
            });
            if !shown {
                break;
            }
            std::thread::sleep(timing.at_least);
            // Only the newest matters when several came in meanwhile.
            let newer = match rx.try_iter().last() {
                Some(n) => Ok(n),
                None => rx.recv_timeout(timing.at_most.saturating_sub(timing.at_least)),
            };
            match newer {
                Ok(n) => notice = n,
                Err(e) => {
                    set(None);
                    if e == RecvTimeoutError::Disconnected {
                        return;
                    }
                    break;
                }
            }
        }
    }
}

#[cfg(windows)]
mod balloon {
    use super::Notice;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_MODIFY, NOTIFYICONDATAW,
    };

    /// `tray-icon` numbers its icon from a counter it also uses for other things, and does not
    /// tell the number. The icon's window holds only this one icon and Windows refuses a number
    /// that does not exist on it, so the low numbers are simply tried.
    const ICON_IDS: std::ops::RangeInclusive<u32> = 1..=16;

    /// Show a notification on the icon of `window`, or remove the current one.
    pub fn set(window: isize, notice: Option<&Notice>) -> bool {
        // An empty text removes it.
        let (title, text) = notice.map_or(("", ""), |n| (n.title.as_str(), n.text.as_str()));
        ICON_IDS.into_iter().any(|icon| set_on(window, icon, title, text))
    }

    fn set_on(window: isize, icon: u32, title: &str, text: &str) -> bool {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(window as *mut _),
            uID: icon,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: Timing = Timing {
        settle: Duration::ZERO,
        retry: Duration::from_millis(1),
        attempts: 5,
        at_least: Duration::from_millis(150),
        at_most: Duration::from_millis(300),
    };
    const SOON: Duration = Duration::from_secs(10);

    fn notice(text: &str) -> Notice {
        Notice { title: "t".into(), text: text.into() }
    }

    /// A notifier whose notifications go to a channel: the text, or "-" when it is removed. The
    /// first `refusals` attempts fail.
    fn rig(mut refusals: u32) -> (Notifier, Receiver<String>) {
        let (tx, rx) = channel();
        let n = Notifier::start(FAST, move |n| {
            if refusals > 0 {
                refusals -= 1;
                return false;
            }
            tx.send(n.map_or("-".to_string(), |n| n.text.clone())).is_ok()
        });
        (n, rx)
    }

    #[test]
    fn a_notification_is_shown_then_removed() {
        let (n, rx) = rig(0);
        n.show(notice("a"));
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "a");
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "-");
        n.show(notice("b"));
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "b");
    }

    #[test]
    fn a_newer_one_replaces_it_and_only_the_last_is_removed() {
        let (n, rx) = rig(0);
        n.show(notice("a"));
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "a");
        n.show(notice("b"));
        n.show(notice("c"));
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "c", "only the newest, and no removal in between");
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "-");
    }

    #[test]
    fn it_is_tried_again_until_the_taskbar_accepts_it() {
        let (n, rx) = rig(3);
        n.show(notice("a"));
        assert_eq!(rx.recv_timeout(SOON).unwrap(), "a");
    }

    #[test]
    fn switches_name_the_output_in_use() {
        let to = Notice::switched(&Switched::ToHeadset("Speakers (PULSE)".into()));
        assert_eq!((to.title.as_str(), to.text.as_str()), ("Sound switched to the headset", "Output: Speakers (PULSE)"));
        let back = Notice::switched(&Switched::Back("TV".into()));
        assert_eq!((back.title.as_str(), back.text.as_str()), ("Sound switched back", "Output: TV"));
        assert!(!Notice::switched(&Switched::Back(String::new())).text.is_empty(), "an empty text would remove it");
    }
}
