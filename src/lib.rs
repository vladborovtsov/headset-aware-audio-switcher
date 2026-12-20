//! headset-aware-audio-switcher — make a USB headset dongle (PlayStation Link adapter or the older
//! PULSE dongle, possibly both at once) the default output only while a headset is actually
//! connected to it, and go back to the previous output when none is.
//!
//! The crate is shared by two programs: the command-line tool (`src/main.rs`) and the tray GUI
//! (`src/gui/`). Everything that does not touch Windows APIs is plain Rust and tested on any OS.

pub mod detect;
pub mod dongle;
pub mod engine;
pub mod event;
pub mod headset;
pub mod input;
pub mod pdp;
pub mod poller;
pub mod pulse;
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
pub mod usb_win;
#[cfg(windows)]
pub mod update_task;

use headset::FeatureSource;
use input::ReportSource;
use std::io;

/// Open the PlayStation Link adapter's HID interface (feature reports) for the current platform.
#[cfg(windows)]
pub fn open_hid() -> io::Result<Box<dyn FeatureSource>> {
    hid_win::open()
}

/// Open the PlayStation Link adapter's HID interface (feature reports) for the current platform.
#[cfg(unix)]
pub fn open_hid() -> io::Result<Box<dyn FeatureSource>> {
    hid_linux::open()
}

/// Open the HID interface of the first dongle of a model that pushes input reports (PULSE, PDP).
#[cfg(windows)]
pub fn open_input(kind: dongle::DongleKind) -> io::Result<Box<dyn ReportSource>> {
    hid_win::open_input(kind)
}

/// Open the HID interface of the first dongle of a model that pushes input reports (PULSE, PDP).
#[cfg(unix)]
pub fn open_input(kind: dongle::DongleKind) -> io::Result<Box<dyn ReportSource>> {
    hid_linux::open_input(kind)
}

/// Every dongle of a model that is plugged in now (one name per physical unit, so several dongles
/// of the same model can be listened to separately).
#[cfg(windows)]
pub fn input_units(kind: dongle::DongleKind) -> Vec<String> {
    hid_win::input_units(kind)
}

/// Every dongle of a model that is plugged in now (one name per physical unit, so several dongles
/// of the same model can be listened to separately).
#[cfg(unix)]
pub fn input_units(kind: dongle::DongleKind) -> Vec<String> {
    hid_linux::input_units(kind)
}

/// The key that ties a dongle named by [`input_units`] to its audio output (see
/// [`dongle::DongleId`]): on Windows the composite USB device of its HID interface, when that can be
/// worked out.
#[cfg(windows)]
pub fn unit_key(_kind: dongle::DongleKind, unit: &str) -> Option<String> {
    hid_win::unit_key(unit)
}

/// The key that ties a dongle named by [`input_units`] to its audio output: on Linux the name
/// (the USB device) already is one.
#[cfg(unix)]
pub fn unit_key(_kind: dongle::DongleKind, unit: &str) -> Option<String> {
    Some(unit.to_string())
}

/// Open one dongle named by [`input_units`].
#[cfg(windows)]
pub fn open_input_unit(kind: dongle::DongleKind, unit: &str) -> io::Result<Box<dyn ReportSource>> {
    hid_win::open_input_unit(kind, unit)
}

/// Open one dongle named by [`input_units`].
#[cfg(unix)]
pub fn open_input_unit(kind: dongle::DongleKind, unit: &str) -> io::Result<Box<dyn ReportSource>> {
    hid_linux::open_input_unit(kind, unit)
}
