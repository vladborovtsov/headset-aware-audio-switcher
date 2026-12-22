//! headset-aware-audio-switcher-gui — the tray app. It does the same job as the command-line
//! `run` command (see `headset_aware_audio_switcher::engine`) and adds a window and a tray icon.
//!
//! Windows only; elsewhere the executable just says so.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))] // the window code is only used on Windows; tests cover it everywhere

mod args;
mod view;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod cloak;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod win_main;

#[cfg(windows)]
fn main() {
    win_main::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("headset-aware-audio-switcher-gui is only available on Windows; use the command-line tool instead.");
    std::process::exit(1);
}
