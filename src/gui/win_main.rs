//! Start-up of the GUI exe (Windows).

use crate::app::App;
use crate::args::{self, Parsed};
use crate::tray::{icon_rgba, IconKind};
use eframe::egui;
use headset_aware_audio_switcher::single_instance::InstanceLock;
use headset_aware_audio_switcher::update;
use std::io::Write;
use windows::core::PCWSTR;
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

const TITLE: &str = "Headset-aware audio switcher";

fn message_box(text: &str) {
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let (text, title) = (wide(text), wide(TITLE));
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

/// A GUI-subsystem exe has no console of its own; `--version` and `--help` print into the
/// terminal that started it (if any).
fn print_to_parent_console(text: &str) {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

pub fn main() {
    let args = match args::parse(std::env::args().skip(1)) {
        Parsed::Run(a) => a,
        Parsed::Version => {
            print_to_parent_console(&format!("headset-aware-audio-switcher-gui {}\n", update::VERSION));
            return;
        }
        Parsed::Help => {
            print_to_parent_console(args::HELP);
            return;
        }
        Parsed::Error(e) => {
            print_to_parent_console(&format!("error: {e}\n\n{}", args::HELP));
            message_box(&format!("{e}\n\n{}", args::HELP));
            std::process::exit(64);
        }
    };

    if let Ok(exe) = std::env::current_exe() {
        update::remove_leftovers(&exe); // left over from an earlier update
    }
    // Two watchers would fight over the default output.
    let _lock = match InstanceLock::acquire() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            message_box("Headset-aware audio switcher is already running (look for its icon in the tray, or close the command-line version first).");
            return;
        }
        Err(e) => {
            message_box(&e);
            std::process::exit(1);
        }
    };

    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([540.0, 480.0])
        .with_min_inner_size([460.0, 320.0])
        .with_visible(!args.minimized)
        .with_icon(egui::IconData { rgba: icon_rgba(IconKind::Connected), width: 32, height: 32 });
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let result = eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(App::new(cc, &args)?))));
    if let Err(e) = result {
        message_box(&format!(
            "The window could not be opened:\n{e}\n\nThe command-line tool (headset-aware-audio-switcher.exe run) does the same job without a window."
        ));
        std::process::exit(1);
    }
}
