//! headset-aware-audio-switcher — make a USB headset dongle (PlayStation Link adapter for now)
//! the default output only while a headset is actually connected to it, and go back to the
//! previous output when it disconnects.
//!
//! The crate is shared by two programs: the command-line tool (`src/main.rs`) and the tray GUI
//! (`src/gui/`). Everything that does not touch Windows APIs is plain Rust and tested on any OS.

pub mod engine;
pub mod event;
pub mod headset;
pub mod poller;
pub mod store;
pub mod switcher;
#[cfg(test)]
mod testing;
pub mod update;

#[cfg(windows)]
pub mod audio_win;
#[cfg(unix)]
pub mod hid_linux;
#[cfg(windows)]
pub mod hid_win;
#[cfg(windows)]
pub mod http_win;
#[cfg(windows)]
pub mod single_instance;
#[cfg(windows)]
pub mod update_task;

use headset::FeatureSource;
use std::io;

/// Open the adapter's HID interface for the current platform.
#[cfg(windows)]
pub fn open_hid() -> io::Result<Box<dyn FeatureSource>> {
    hid_win::open()
}

/// Open the adapter's HID interface for the current platform.
#[cfg(unix)]
pub fn open_hid() -> io::Result<Box<dyn FeatureSource>> {
    hid_linux::open()
}
