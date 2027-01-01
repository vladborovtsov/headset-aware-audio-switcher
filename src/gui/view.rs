//! The window contents. Pure egui: it takes plain data and returns what the user asked for, so
//! it can be tested without a window (see the tests below) on any OS.

use egui::{Color32, RichText, Ui};
use headset_aware_audio_switcher::dongle::DongleKind;
use headset_aware_audio_switcher::engine::Status;

/// What the update line shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateUi {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// A newer version exists.
    Available(String),
    Installing,
    /// Installed this version; it runs after a restart.
    Installed(String),
    Failed(String),
}

/// Something the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    SetReturnDevice(String),
    Pause(bool),
    SetAutostart(bool),
    SetStartMinimized(bool),
    SetNotifyOnStart(bool),
    SetNotifyOnSwitch(bool),
    CheckUpdate,
    InstallUpdate,
    HideToTray,
    Quit,
}

pub struct ViewModel<'a> {
    pub status: &'a Status,
    pub version: &'a str,
    pub update: &'a UpdateUi,
    pub autostart: bool,
    pub start_minimized: bool,
    pub notify_on_start: bool,
    pub notify_on_switch: bool,
    /// An error to show, e.g. when "Start with Windows" could not be changed.
    pub message: Option<&'a str>,
}

/// When to hide the window of a minimized start: eframe shows it after painting the first frame,
/// so it has to be hidden in a *later* frame. (egui may run the UI more than once within a frame,
/// which is why this goes by frame number and not by call.)
#[derive(Debug, Default)]
pub struct HiddenStart {
    first_frame: Option<u64>,
}

impl HiddenStart {
    /// Call from every UI pass with the current frame number; true once the window can be hidden.
    pub fn should_hide(&mut self, frame: u64) -> bool {
        frame > *self.first_frame.get_or_insert(frame)
    }
}

const GREEN: Color32 = Color32::from_rgb(46, 160, 67);
const GREY: Color32 = Color32::from_rgb(140, 140, 140);
const AMBER: Color32 = Color32::from_rgb(210, 150, 30);

/// The headline: is a headset connected, and to which dongle (the newest one owns the output).
pub fn headset_line(status: &Status) -> (String, Color32) {
    if let Some(kind) = status.active {
        let name = status.headsets.get(&kind).map(|h| h.name.as_str()).unwrap_or("");
        let text = if name.is_empty() { format!("Headset connected: {}", kind.label()) } else { format!("Headset connected: {name} ({})", kind.label()) };
        return (text, GREEN);
    }
    if status.headsets.is_empty() {
        return ("Waiting for the first reading...".into(), GREY);
    }
    if status.headsets.values().all(|h| !h.readable) {
        return ("No dongle found - is one plugged in?".into(), AMBER);
    }
    ("No headset connected".into(), GREY)
}

/// What one dongle is doing, for its row in the window.
pub fn dongle_status(status: &Status, kind: DongleKind) -> String {
    let state = match status.headsets.get(&kind) {
        None => "checking...".to_string(),
        Some(h) if !h.readable => "not found (not plugged in, or switched off)".to_string(),
        // Some dongles only report changes, so right after start-up their state is not known.
        Some(h) if !h.known => "plugged in, state unknown until the headset reports (switch it off and on)".to_string(),
        Some(h) if h.connected && !h.name.is_empty() => format!("headset connected: {}", h.name),
        Some(h) if h.connected => "headset connected".to_string(),
        Some(_) => "no headset".to_string(),
    };
    let output = status.devices.iter().any(|d| d.dongle == Some(kind));
    if output {
        format!("{state}; output present")
    } else {
        state
    }
}

/// Text of the "return to" picker: the remembered output's name.
pub fn return_device_label(status: &Status) -> String {
    match status.saved.as_deref() {
        None => "(not chosen yet)".into(),
        Some(id) => match status.devices.iter().find(|d| d.id == id) {
            Some(d) => d.name.clone(),
            None => "(not available right now)".into(),
        },
    }
}

pub fn update_line(update: &UpdateUi) -> (String, Option<(&'static str, Action)>) {
    match update {
        UpdateUi::Idle => (String::new(), Some(("Check for updates", Action::CheckUpdate))),
        UpdateUi::Checking => ("Checking for updates...".into(), None),
        UpdateUi::UpToDate => ("You have the latest version.".into(), Some(("Check again", Action::CheckUpdate))),
        UpdateUi::Available(v) => (format!("Version {v} is available."), Some(("Download and install", Action::InstallUpdate))),
        UpdateUi::Installing => ("Downloading and verifying...".into(), None),
        UpdateUi::Installed(v) => (format!("Version {v} installed. Quit and start the program again to use it."), None),
        UpdateUi::Failed(e) => (format!("Update failed: {e}"), Some(("Try again", Action::CheckUpdate))),
    }
}

pub fn show(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let mut actions = Vec::new();
    let status = vm.status;

    // The buttons live in a bottom panel so they stay visible however long the log is or how
    // small the window is; everything else scrolls above them.
    egui::Panel::bottom("buttons").show(ui, |ui| {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Hide to tray").clicked() {
                actions.push(Action::HideToTray);
            }
            if ui.button("Quit").clicked() {
                actions.push(Action::Quit);
            }
        });
        ui.add_space(6.0);
    });

    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Headset-aware audio switcher");
            ui.label(RichText::new(format!("v{}", vm.version)).weak());
        });
        ui.add_space(6.0);

        let (text, color) = headset_line(status);
        ui.horizontal(|ui| {
            // Painted, because the bundled font has no "bullet" glyph.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 6.0, color);
            ui.label(RichText::new(text).color(color).size(16.0));
        });
        ui.add_space(4.0);

        egui::Grid::new("details").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Current output:");
            ui.label(status.default_output.as_ref().map_or("(none)", |d| d.name.as_str()));
            ui.end_row();

            for kind in DongleKind::ALL {
                ui.label(format!("{}:", kind.label()));
                ui.label(dongle_status(status, kind));
                ui.end_row();
            }

            let caption = ui.label("Without a headset use:");
            let picker = egui::ComboBox::from_id_salt("return_device").selected_text(return_device_label(status)).width(320.0).show_ui(ui, |ui| {
                for d in status.devices.iter().filter(|d| !d.is_adapter()) {
                    let selected = status.saved.as_deref() == Some(d.id.as_str());
                    if ui.selectable_label(selected, &d.name).clicked() && !selected {
                        actions.push(Action::SetReturnDevice(d.id.clone()));
                    }
                }
            });
            picker.response.labelled_by(caption.id);
            ui.end_row();
        });
        ui.add_space(6.0);

        let mut paused = status.paused;
        if ui.checkbox(&mut paused, "Pause switching").changed() {
            actions.push(Action::Pause(paused));
        }
        ui.horizontal(|ui| {
            let mut autostart = vm.autostart;
            if ui.checkbox(&mut autostart, "Start with Windows").changed() {
                actions.push(Action::SetAutostart(autostart));
            }
            let mut minimized = vm.start_minimized;
            if ui.checkbox(&mut minimized, "Start minimized to tray").changed() {
                actions.push(Action::SetStartMinimized(minimized));
            }
        });
        let mut notify = vm.notify_on_start;
        if ui.checkbox(&mut notify, "Notify when started with Windows").changed() {
            actions.push(Action::SetNotifyOnStart(notify));
        }
        let mut notify = vm.notify_on_switch;
        if ui.checkbox(&mut notify, "Notify when the output is switched").changed() {
            actions.push(Action::SetNotifyOnSwitch(notify));
        }
        if let Some(m) = vm.message {
            ui.colored_label(Color32::from_rgb(200, 60, 50), m);
        }
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            let (text, button) = update_line(vm.update);
            if !text.is_empty() {
                ui.label(text);
            }
            if let Some((label, action)) = button {
                if ui.button(label).clicked() {
                    actions.push(action);
                }
            }
        });
        ui.add_space(6.0);

        egui::CollapsingHeader::new("Log").show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(200.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                for line in &status.log {
                    ui.monospace(line);
                }
            });
        });
        });
    });
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;
    use headset_aware_audio_switcher::headset::HeadsetState;
    use headset_aware_audio_switcher::switcher::Device;

    fn dev(id: &str, name: &str, adapter: bool) -> Device {
        Device { id: id.into(), name: name.into(), dongle: adapter.then_some(DongleKind::PsLink), unit: None }
    }

    fn headset(connected: bool, readable: bool, name: &str) -> HeadsetState {
        let mut s = HeadsetState::unreadable();
        s.readable = readable;
        s.known = readable;
        s.connected = connected;
        s.name = name.into();
        s
    }

    fn sample() -> Status {
        Status {
            headsets: [(DongleKind::PsLink, headset(true, true, "PULSE Elite"))].into(),
            active: Some(DongleKind::PsLink),
            default_output: Some(dev("ps", "Speakers (PlayStation Link Adapter)", true)),
            saved: Some("tv".into()),
            devices: vec![dev("tv", "TV (HDMI)", false), dev("monitor", "Monitor", false), dev("ps", "Speakers (PlayStation Link Adapter)", true)],
            adapter_present: true,
            running: true,
            ..Default::default()
        }
    }

    struct State {
        status: Status,
        update: UpdateUi,
        autostart: bool,
        message: Option<String>,
        actions: Vec<Action>,
    }

    fn harness(status: Status, update: UpdateUi) -> Harness<'static, State> {
        Harness::new_ui_state(
            |ui, st: &mut State| {
                let vm = ViewModel { status: &st.status, version: "9.9.9", update: &st.update, autostart: st.autostart, start_minimized: false, notify_on_start: false, notify_on_switch: true, message: st.message.as_deref() };
                let a = show(ui, &vm);
                st.actions.extend(a);
            },
            State { status, update, autostart: false, message: None, actions: vec![] },
        )
    }

    #[test]
    fn headset_line_covers_every_state() {
        let link = DongleKind::PsLink;
        let mut s = Status::default();
        assert!(headset_line(&s).0.contains("Waiting"));
        s.headsets.insert(link, headset(false, false, ""));
        assert!(headset_line(&s).0.contains("No dongle found"));
        s.headsets.insert(link, headset(false, true, ""));
        assert_eq!(headset_line(&s).0, "No headset connected");
        s.headsets.insert(link, headset(true, true, ""));
        s.active = Some(link);
        assert_eq!(headset_line(&s).0, "Headset connected: PlayStation Link adapter");
        s.headsets.insert(link, headset(true, true, "PULSE Explore"));
        assert_eq!(headset_line(&s).0, "Headset connected: PULSE Explore (PlayStation Link adapter)");
    }

    #[test]
    fn the_headline_names_the_dongle_that_owns_the_output() {
        let mut s = Status::default();
        s.headsets.insert(DongleKind::PsLink, headset(true, true, ""));
        s.headsets.insert(DongleKind::PsPulse, headset(true, true, ""));
        s.active = Some(DongleKind::PsPulse);
        assert_eq!(headset_line(&s).0, "Headset connected: PULSE wireless dongle");
    }

    #[test]
    fn dongle_status_explains_each_state() {
        let pulse = DongleKind::PsPulse;
        let mut s = sample();
        assert_eq!(dongle_status(&s, pulse), "checking...");
        s.headsets.insert(pulse, headset(false, false, ""));
        assert!(dongle_status(&s, pulse).contains("not found"));
        let mut waiting = headset(false, true, "");
        waiting.known = false;
        s.headsets.insert(pulse, waiting);
        assert!(dongle_status(&s, pulse).contains("state unknown"));
        s.headsets.insert(pulse, headset(false, true, ""));
        assert_eq!(dongle_status(&s, pulse), "no headset");
        s.headsets.insert(pulse, headset(true, true, ""));
        assert_eq!(dongle_status(&s, pulse), "headset connected");
        // The sample has an output for the PlayStation Link adapter only.
        assert_eq!(dongle_status(&s, DongleKind::PsLink), "headset connected: PULSE Elite; output present");
    }

    #[test]
    fn return_device_label_names_the_saved_output() {
        let mut s = sample();
        assert_eq!(return_device_label(&s), "TV (HDMI)");
        s.saved = Some("gone".into());
        assert!(return_device_label(&s).contains("not available"));
        s.saved = None;
        assert!(return_device_label(&s).contains("not chosen"));
    }

    #[test]
    fn update_line_offers_the_right_button() {
        assert_eq!(update_line(&UpdateUi::Idle).1.unwrap().1, Action::CheckUpdate);
        assert_eq!(update_line(&UpdateUi::Available("1.2.3".into())).1.unwrap().1, Action::InstallUpdate);
        assert!(update_line(&UpdateUi::Available("1.2.3".into())).0.contains("1.2.3"));
        assert!(update_line(&UpdateUi::Checking).1.is_none());
        assert!(update_line(&UpdateUi::Installing).1.is_none());
        assert!(update_line(&UpdateUi::Installed("1.2.3".into())).0.contains("again"));
        assert!(update_line(&UpdateUi::Failed("offline".into())).0.contains("offline"));
    }

    #[test]
    fn window_shows_status_and_version() {
        let mut h = harness(sample(), UpdateUi::Idle);
        h.run();
        h.get_by_label_contains("Headset connected: PULSE Elite");
        h.get_by_label_contains("v9.9.9");
        h.get_by_label("headset connected: PULSE Elite; output present");
        assert_eq!(h.query_all_by_label("checking...").count(), 3, "the three dongles that have not reported yet");
        h.get_by_label("Speakers (PlayStation Link Adapter)");
    }

    #[test]
    fn a_minimized_start_hides_the_window_only_after_the_first_frame() {
        let mut start = HiddenStart::default();
        assert!(!start.should_hide(0));
        assert!(!start.should_hide(0), "a second pass of the same frame");
        assert!(start.should_hide(1));
    }

    #[test]
    fn clicking_the_checkboxes_and_buttons_produces_actions() {
        let mut h = harness(sample(), UpdateUi::Available("1.0.0".into()));
        h.run();
        h.get_by_label("Pause switching").click();
        h.run();
        h.get_by_label("Start with Windows").click();
        h.run();
        h.get_by_label("Start minimized to tray").click();
        h.run();
        h.get_by_label("Notify when started with Windows").click();
        h.run();
        h.get_by_label("Notify when the output is switched").click();
        h.run();
        h.get_by_label("Download and install").click();
        h.run();
        h.get_by_label("Hide to tray").click();
        h.run();
        h.get_by_label("Quit").click();
        h.run();
        assert_eq!(
            h.state().actions,
            vec![
                Action::Pause(true),
                Action::SetAutostart(true),
                Action::SetStartMinimized(true),
                Action::SetNotifyOnStart(true),
                Action::SetNotifyOnSwitch(false),
                Action::InstallUpdate,
                Action::HideToTray,
                Action::Quit
            ]
        );
    }

    #[test]
    fn picking_another_return_output_produces_an_action() {
        let mut h = harness(sample(), UpdateUi::Idle);
        h.run();
        h.get_by_label("Without a headset use:").click(); // open the drop-down
        h.run();
        // The adapter's own output is not offered; the other outputs are.
        assert!(h.query_by_label("TV (HDMI)").is_some());
        assert!(h.query_by_label("Monitor").is_some());
        assert!(h.query_all_by_label("Speakers (PlayStation Link Adapter)").count() == 1, "only the 'Current output' line");
        h.get_by_label("Monitor").click();
        h.run();
        assert_eq!(h.state().actions, vec![Action::SetReturnDevice("monitor".into())]);
    }

    #[test]
    fn reselecting_the_current_return_output_does_nothing() {
        let mut h = harness(sample(), UpdateUi::Idle);
        h.run();
        h.get_by_label("Without a headset use:").click();
        h.run();
        h.get_by_label("TV (HDMI)").click(); // already the chosen one
        h.run();
        assert!(h.state().actions.is_empty());
    }

    #[test]
    fn an_error_message_is_shown() {
        let mut h = harness(sample(), UpdateUi::Idle);
        h.state_mut().message = Some("cannot write the shortcut".into());
        h.run();
        h.get_by_label("cannot write the shortcut");
    }

    #[test]
    fn buttons_stay_visible_with_a_long_log_in_a_small_window() {
        let mut s = sample();
        for i in 0..300 {
            s.log.push_back(format!("[{i:8.1}s] a fairly long log line that will not fit the window width at all"));
        }
        let mut h = Harness::builder().with_size(egui::vec2(420.0, 400.0)).build_ui_state(
            |ui, st: &mut State| {
                let vm = ViewModel { status: &st.status, version: "9.9.9", update: &st.update, autostart: false, start_minimized: false, notify_on_start: false, notify_on_switch: true, message: None };
                let a = show(ui, &vm);
                st.actions.extend(a);
            },
            State { status: s, update: UpdateUi::Idle, autostart: false, message: None, actions: vec![] },
        );
        h.run();
        h.get_by_label("Log").scroll_to_me();
        h.run();
        h.get_by_label("Log").click(); // expand the log
        h.run();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 400.0));
        for name in ["Hide to tray", "Quit"] {
            let r = h.get_by_label(name).rect();
            assert!(screen.contains_rect(r), "{name} is outside the window: {r:?}");
        }
        h.get_by_label("Quit").click();
        h.run();
        assert_eq!(h.state().actions, vec![Action::Quit]);
    }

    #[test]
    fn log_lines_are_listed() {
        let mut s = sample();
        s.log.push_back("[   1.0s] hello".into());
        let mut h = harness(s, UpdateUi::Idle);
        h.run();
        h.get_by_label("Log").click();
        h.run();
        h.get_by_label("[   1.0s] hello");
    }
}
