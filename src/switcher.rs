//! The switching policy, independent of the operating system.
//!
//! Goal: a dongle's output is the default output only while a headset is connected to that dongle;
//! otherwise the default is whatever the user last had (the "saved" device). With several dongles
//! plugged in, the headset that connected last wins; when it goes away the previous one takes over
//! again, and when none is left the saved output is restored.
//!
//! The rules are idempotent, so Windows' notifications about changes we caused ourselves do
//! not need special handling.

use crate::dongle::{DongleId, DongleKind};
use std::fmt::Display;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The dongle model this output belongs to, if it is one of a dongle's outputs.
    pub dongle: Option<DongleKind>,
    /// Which physical dongle of that model (see [`DongleId::unit`]); `None` when it could not be
    /// worked out.
    pub unit: Option<String>,
}

/// True when `dev` is an output of the dongle `id`. A dongle or output whose unit is not known
/// matches every unit of its model.
pub fn owns(id: &DongleId, dev: &Device) -> bool {
    dev.dongle == Some(id.kind) && (id.unit.is_empty() || dev.unit.as_deref().map_or(true, |u| u == id.unit))
}

/// The output of dongle `id` among `devices`: the one whose unit is the same, otherwise (units not
/// known on one side) the first output of the model.
pub fn pick_output<'a>(devices: impl IntoIterator<Item = &'a Device>, id: &DongleId) -> Option<&'a Device> {
    let of_model: Vec<&Device> = devices.into_iter().filter(|d| d.dongle == Some(id.kind)).collect();
    of_model
        .iter()
        .find(|d| !id.unit.is_empty() && d.unit.as_deref() == Some(id.unit.as_str()))
        .or_else(|| of_model.iter().find(|d| owns(id, d)))
        .copied()
}

impl Device {
    /// True for an output that belongs to any dongle.
    pub fn is_adapter(&self) -> bool {
        self.dongle.is_some()
    }
}

/// What the policy needs from the audio system.
pub trait AudioBackend {
    /// Current default render device (console role).
    fn default_render(&self) -> Option<Device>;
    /// All active render devices.
    fn list(&self) -> Vec<Device>;
    /// A dongle's render endpoint, if it is present and active.
    fn find_dongle(&self, id: &DongleId) -> Option<Device>;
    /// Any active render device that belongs to no dongle, used when nothing was saved.
    fn first_non_adapter(&self) -> Option<Device>;
    /// Make `id` the default for all roles.
    fn set_default(&self, id: &str) -> Result<(), String>;
}

/// Remembers the last non-adapter default across restarts.
pub trait SavedStore {
    fn load(&self) -> Option<String>;
    fn save(&self, id: &str);
}

pub struct Switcher<B: AudioBackend, S: SavedStore> {
    backend: B,
    store: S,
    saved: Option<String>,
    /// Dongles that have a headset connected, in the order they connected (last = newest).
    connected: Vec<DongleId>,
    /// When false the output is left alone (paused); state is still tracked.
    enabled: bool,
    log: Box<dyn Fn(&dyn Display)>,
}

impl<B: AudioBackend, S: SavedStore> Switcher<B, S> {
    pub fn new(backend: B, store: S, log: Box<dyn Fn(&dyn Display)>) -> Self {
        let saved = store.load();
        Self { backend, store, saved, connected: Vec::new(), enabled: true, log }
    }

    /// Call once at start-up, before the first headset state arrives.
    pub fn init(&mut self) {
        if let Some(cur) = self.backend.default_render() {
            if !cur.is_adapter() {
                self.remember(&cur);
            }
        }
        // Headset state is unknown here, so nothing is switched yet: the first poll decides.
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Id of the output that is restored when no headset is connected.
    pub fn saved(&self) -> Option<&str> {
        self.saved.as_deref()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Pause (false) or resume (true) switching. While paused the default output is never
    /// changed, but the output the user chooses is still remembered. Resuming applies the rules
    /// to the current situation.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            (self.log)(&if enabled { "switching resumed" } else { "switching paused" });
            self.reconcile();
        }
    }

    /// The user chose the output to use when no headset is connected. It is remembered, and used
    /// right away unless a headset is connected or switching is paused.
    pub fn set_return_device(&mut self, id: &str) {
        let name = self.backend.list().into_iter().find(|d| d.id == id).map(|d| d.name);
        let Some(name) = name else {
            (self.log)(&"that output is not available");
            return;
        };
        if self.saved.as_deref() != Some(id) {
            (self.log)(&format!("return output set to {name}"));
            self.store.save(id);
            self.saved = Some(id.to_string());
        }
        if self.connected.is_empty() && self.enabled {
            let already = self.backend.default_render().is_some_and(|d| d.id == id);
            if !already {
                self.set(id);
            }
        }
    }

    /// The models of the dongles with a headset connected, oldest first (once per dongle).
    pub fn connected(&self) -> Vec<DongleKind> {
        self.connected.iter().map(|id| id.kind).collect()
    }

    /// The model of the dongle whose headset connected last, if any is connected.
    pub fn newest(&self) -> Option<DongleKind> {
        self.connected.last().map(|id| id.kind)
    }

    /// True when `dev` is the output of a dongle that has a headset connected.
    pub fn has_headset(&self, dev: &Device) -> bool {
        self.connected.iter().any(|id| owns(id, dev))
    }

    /// A headset connected to, or disconnected from, the only dongle of this model (or one whose
    /// unit is not known). See [`Switcher::on_unit`].
    pub fn on_headset(&mut self, kind: DongleKind, connected: bool) {
        self.on_unit(DongleId::of(kind), connected);
    }

    /// A headset connected to, or disconnected from, the dongle `id`. A headset that connects goes
    /// to the front of the line; a repeated "connected" for a dongle that already had one changes
    /// nothing.
    pub fn on_unit(&mut self, id: DongleId, connected: bool) {
        let was = self.connected.contains(&id);
        if connected && !was {
            self.connected.push(id);
        } else if !connected && was {
            self.connected.retain(|k| *k != id);
        }
        // Also runs when nothing changed: the first report of a dongle that has no headset still
        // has to undo Windows picking its output at start-up. The rules are idempotent.
        self.reconcile();
    }

    /// An audio endpoint appeared, disappeared or changed state.
    pub fn on_devices_changed(&mut self) {
        self.reconcile();
    }

    /// Windows says the default output changed.
    pub fn on_default_changed(&mut self) {
        let Some(cur) = self.backend.default_render() else { return };
        match cur.dongle {
            None => {
                // The user (or we) moved to a normal device: that is the one to return to.
                self.remember(&cur);
            }
            Some(kind) if self.enabled && !self.has_headset(&cur) => {
                // Windows auto-selected a freshly plugged-in dongle that has no headset on it.
                (self.log)(&format!("{} became default without a headset; switching away", kind.label()));
                self.reconcile();
            }
            Some(_) => {}
        }
    }

    /// The output that should be the default right now: the newest connected headset's dongle that
    /// has an output. A dongle that is connected but has no output yet (some only show one while a
    /// headset is on) is skipped; it is picked up when its output appears.
    fn target(&self) -> Option<(DongleKind, Device)> {
        self.connected.iter().rev().find_map(|id| self.backend.find_dongle(id).map(|d| (id.kind, d)))
    }

    fn reconcile(&mut self) {
        let cur = self.backend.default_render();
        if !self.connected.is_empty() {
            if let Some(c) = cur.as_ref().filter(|c| !c.is_adapter()) {
                self.remember(c);
            }
            if !self.enabled {
                return;
            }
            if let Some((kind, dev)) = self.target() {
                if cur.as_ref().map(|c| &c.id) != Some(&dev.id) {
                    (self.log)(&format!("headset connected ({}): default output -> {}", kind.label(), dev.name));
                    self.set(&dev.id);
                }
            }
            // No output yet: on_devices_changed() retries when it shows up.
        } else if self.enabled && cur.as_ref().is_some_and(|c| c.is_adapter()) {
            (self.log)(&"no headset connected: leaving the dongle's output");
            self.restore();
        }
    }

    fn remember(&mut self, dev: &Device) {
        if self.saved.as_deref() != Some(dev.id.as_str()) {
            (self.log)(&format!("remembering default output: {}", dev.name));
            self.store.save(&dev.id);
            self.saved = Some(dev.id.clone());
        }
    }

    fn restore(&mut self) {
        let Some(id) = self.saved.clone() else {
            // Never seen a non-adapter default, so there is nothing sensible to go back to.
            // Guessing could pick an odd device (a controller's headphone jack, say); once the
            // user picks their normal output it is remembered and used from then on.
            (self.log)(&"no previous output known yet; select your normal output once and it will be remembered");
            return;
        };
        if self.set(&id) {
            (self.log)(&"restored the previous output");
            return;
        }
        // The remembered device is gone (TV switched off, cable pulled): use any other one.
        if let Some(fallback) = self.backend.first_non_adapter() {
            (self.log)(&format!("saved output not available; falling back to {}", fallback.name));
            self.set(&fallback.id);
        } else {
            (self.log)(&"no other output device available to switch to");
        }
    }

    fn set(&self, id: &str) -> bool {
        match self.backend.set_default(id) {
            Ok(()) => true,
            Err(e) => {
                (self.log)(&format!("could not set default output: {e}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Mem, Mock};

    const LINK: DongleKind = DongleKind::PsLink;
    const PULSE: DongleKind = DongleKind::PsPulse;

    fn setup() -> (Mock, Mem, Switcher<Mock, Mem>) {
        let m = Mock::default();
        m.add("tv", false);
        m.add("monitor", false);
        m.windows_sets_default("tv");
        let mem = Mem::default();
        let mut sw = Switcher::new(m.clone(), mem.clone(), Box::new(|_| {}));
        sw.init();
        (m, mem, sw)
    }

    /// Simulates what Windows does when the adapter is plugged in.
    fn plug_adapter(m: &Mock, sw: &mut Switcher<Mock, Mem>) {
        m.add("ps", true);
        m.windows_sets_default("ps");
        sw.on_devices_changed();
        sw.on_default_changed();
    }

    #[test]
    fn plugging_in_without_headset_goes_back_to_tv() {
        let (m, mem, mut sw) = setup();
        sw.on_headset(LINK, false);
        plug_adapter(&m, &mut sw);
        assert_eq!(m.current().as_deref(), Some("tv"));
        assert_eq!(mem.load().as_deref(), Some("tv"));
    }

    #[test]
    fn headset_connect_switches_and_disconnect_restores() {
        let (m, _mem, mut sw) = setup();
        sw.on_headset(LINK, false);
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_default_changed(); // echo of our own change
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn headset_connected_before_endpoint_appears() {
        let (m, _mem, mut sw) = setup();
        sw.on_headset(LINK, true); // HID is up, audio endpoint not yet
        assert_eq!(m.current().as_deref(), Some("tv"));
        m.add("ps", true);
        sw.on_devices_changed();
        assert_eq!(m.current().as_deref(), Some("ps"));
    }

    #[test]
    fn windows_auto_switch_is_left_alone_when_headset_already_connected() {
        let (m, _mem, mut sw) = setup();
        sw.on_headset(LINK, true);
        plug_adapter(&m, &mut sw);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn manual_choice_while_headset_connected_is_respected_and_remembered() {
        let (m, mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        // User picks the monitor on purpose.
        m.windows_sets_default("monitor");
        sw.on_default_changed();
        assert_eq!(m.current().as_deref(), Some("monitor"));
        assert_eq!(mem.load().as_deref(), Some("monitor"));
        // Headset leaves: default is not the adapter, nothing to undo.
        let before = m.calls().len();
        sw.on_headset(LINK, false);
        assert_eq!(m.calls().len(), before);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn restores_to_last_device_the_user_used() {
        let (m, _mem, mut sw) = setup();
        m.windows_sets_default("monitor");
        sw.on_default_changed();
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, true);
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn saved_device_that_vanished_falls_back() {
        let (m, _mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, true);
        m.remove("tv"); // TV switched off / unplugged while the headset is in use
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn saved_device_survives_restart() {
        let m = Mock::default();
        m.add("tv", false);
        m.add("ps", true);
        m.windows_sets_default("ps"); // adapter is already default when the program starts
        let mem = Mem::default();
        mem.save("tv");
        let mut sw = Switcher::new(m.clone(), mem, Box::new(|_| {}));
        sw.init();
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn never_saved_output_is_not_guessed() {
        // Adapter is already the default at start-up and nothing was ever remembered: do not
        // pick an arbitrary device, wait until the user chooses one.
        let m = Mock::default();
        m.add("other-device", false);
        m.add("tv", false);
        m.add("ps", true);
        m.windows_sets_default("ps");
        let mut sw = Switcher::new(m.clone(), Mem::default(), Box::new(|_| {}));
        sw.init();
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        assert!(m.calls().is_empty());
        // The user picks the TV; from then on it is the way back.
        m.windows_sets_default("tv");
        sw.on_default_changed();
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn no_other_device_means_no_switch() {
        let m = Mock::default();
        m.add("ps", true);
        m.windows_sets_default("ps");
        let mut sw = Switcher::new(m.clone(), Mem::default(), Box::new(|_| {}));
        sw.init();
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        assert!(m.calls().is_empty());
    }

    #[test]
    fn repeated_events_do_not_repeat_switches() {
        let (m, _mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, true);
        let n = m.calls().len();
        sw.on_headset(LINK, true);
        sw.on_devices_changed();
        sw.on_default_changed();
        assert_eq!(m.calls().len(), n);
    }

    #[test]
    fn paused_switcher_never_touches_the_output_but_keeps_tracking() {
        let (m, mem, mut sw) = setup();
        sw.set_enabled(false);
        plug_adapter(&m, &mut sw); // Windows auto-selects the adapter; we must not undo it
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(LINK, true);
        sw.on_headset(LINK, false);
        assert!(m.calls().is_empty());
        // The user's own choice is still remembered while paused.
        m.windows_sets_default("monitor");
        sw.on_default_changed();
        assert_eq!(mem.load().as_deref(), Some("monitor"));
    }

    #[test]
    fn resuming_applies_the_rules_to_the_current_state() {
        let (m, _mem, mut sw) = setup();
        sw.set_enabled(false);
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.set_enabled(true); // adapter is default but no headset: leave it
        assert_eq!(m.current().as_deref(), Some("tv"));
        sw.set_enabled(false);
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("tv"));
        sw.set_enabled(true); // headset present: take the adapter
        assert_eq!(m.current().as_deref(), Some("ps"));
    }

    #[test]
    fn choosing_the_return_output_applies_it_when_no_headset() {
        let (m, mem, mut sw) = setup();
        sw.on_headset(LINK, false);
        sw.set_return_device("monitor");
        assert_eq!(m.current().as_deref(), Some("monitor"));
        assert_eq!(mem.load().as_deref(), Some("monitor"));
        assert_eq!(sw.saved(), Some("monitor"));
    }

    #[test]
    fn choosing_the_return_output_during_a_call_only_remembers_it() {
        let (m, mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(LINK, true);
        sw.set_return_device("monitor");
        assert_eq!(m.current().as_deref(), Some("ps"), "headset keeps the output");
        assert_eq!(mem.load().as_deref(), Some("monitor"));
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn unknown_return_output_is_ignored() {
        let (m, mem, mut sw) = setup();
        sw.on_headset(LINK, false);
        sw.set_return_device("nope");
        assert_eq!(sw.saved(), Some("tv"));
        assert_eq!(mem.load().as_deref(), Some("tv"));
        assert!(m.calls().is_empty());
    }

    fn setup_two_dongles() -> (Mock, Mem, Switcher<Mock, Mem>) {
        let (m, mem, mut sw) = setup();
        m.add_for("ps", Some(LINK));
        m.add_for("pulse", Some(PULSE));
        sw.on_devices_changed();
        (m, mem, sw)
    }

    #[test]
    fn the_headset_that_connected_last_wins() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(PULSE, true);
        assert_eq!(m.current().as_deref(), Some("pulse"));
        assert_eq!(sw.newest(), Some(PULSE));
        assert_eq!(sw.connected(), vec![LINK, PULSE]);
    }

    #[test]
    fn the_other_headset_takes_over_when_the_winner_leaves() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true);
        sw.on_headset(PULSE, false);
        assert_eq!(m.current().as_deref(), Some("ps"), "the older headset is still on");
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("tv"), "nobody left: back to the saved output");
    }

    #[test]
    fn an_older_headset_leaving_changes_nothing() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true);
        let calls = m.calls().len();
        sw.on_headset(LINK, false);
        assert_eq!(m.current().as_deref(), Some("pulse"));
        assert_eq!(m.calls().len(), calls);
    }

    #[test]
    fn reconnecting_the_older_headset_makes_it_the_newest() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true);
        sw.on_headset(LINK, false);
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        assert_eq!(sw.connected(), vec![PULSE, LINK]);
    }

    #[test]
    fn a_repeated_connected_report_does_not_change_the_order() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true);
        sw.on_headset(LINK, true);
        assert_eq!(m.current().as_deref(), Some("pulse"));
        assert_eq!(sw.connected(), vec![LINK, PULSE]);
    }

    #[test]
    fn a_dongle_without_an_output_yet_is_skipped_until_it_appears() {
        // Some dongles only show an audio output while a headset is on.
        let (m, _mem, mut sw) = setup();
        m.add_for("ps", Some(LINK));
        sw.on_devices_changed();
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true); // newest, but its output does not exist yet
        assert_eq!(m.current().as_deref(), Some("ps"));
        m.add_for("pulse", Some(PULSE));
        sw.on_devices_changed();
        assert_eq!(m.current().as_deref(), Some("pulse"));
    }

    #[test]
    fn plugging_a_second_dongle_does_not_steal_the_output() {
        let (m, _mem, mut sw) = setup();
        m.add_for("ps", Some(LINK));
        sw.on_devices_changed();
        sw.on_headset(LINK, true);
        // Windows selects the freshly plugged-in PULSE dongle, which has no headset.
        m.add_for("pulse", Some(PULSE));
        m.windows_sets_default("pulse");
        sw.on_devices_changed();
        sw.on_default_changed();
        assert_eq!(m.current().as_deref(), Some("ps"));
    }

    #[test]
    fn a_dongle_selected_by_windows_without_any_headset_goes_back_to_the_saved_output() {
        let (m, _mem, mut sw) = setup_two_dongles();
        m.windows_sets_default("pulse");
        sw.on_default_changed();
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn manual_choice_of_another_dongle_output_is_left_alone() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true);
        m.windows_sets_default("ps"); // the user picks the older headset on purpose
        sw.on_default_changed();
        assert_eq!(m.current().as_deref(), Some("ps"));
    }

    #[test]
    fn paused_with_two_dongles_changes_nothing() {
        let (m, _mem, mut sw) = setup_two_dongles();
        sw.set_enabled(false);
        sw.on_headset(LINK, true);
        sw.on_headset(PULSE, true);
        assert!(m.calls().is_empty());
        sw.set_enabled(true);
        assert_eq!(m.current().as_deref(), Some("pulse"));
    }

    // ---- two dongles of the same model: each has its own output ----

    const GUITAR: DongleKind = DongleKind::PdpGuitarPs4;

    fn two_guitars() -> (Mock, Mem, Switcher<Mock, Mem>) {
        let (m, mem, sw) = setup();
        m.add_unit("guitar-a", GUITAR, "A");
        m.add_unit("guitar-b", GUITAR, "B");
        (m, mem, sw)
    }

    #[test]
    fn the_output_of_the_guitar_with_the_headset_is_used() {
        let (m, _mem, mut sw) = two_guitars();
        sw.on_unit(DongleId::new(GUITAR, "B"), true);
        assert_eq!(m.current().as_deref(), Some("guitar-b"));
        sw.on_unit(DongleId::new(GUITAR, "B"), false);
        assert_eq!(m.current().as_deref(), Some("tv"));
        sw.on_unit(DongleId::new(GUITAR, "A"), true);
        assert_eq!(m.current().as_deref(), Some("guitar-a"));
    }

    #[test]
    fn with_two_guitars_the_newest_headset_wins_and_the_other_takes_over_again() {
        let (m, _mem, mut sw) = two_guitars();
        sw.on_unit(DongleId::new(GUITAR, "A"), true);
        sw.on_unit(DongleId::new(GUITAR, "B"), true);
        assert_eq!(m.current().as_deref(), Some("guitar-b"));
        assert_eq!(sw.connected(), vec![GUITAR, GUITAR]);
        sw.on_unit(DongleId::new(GUITAR, "B"), false);
        assert_eq!(m.current().as_deref(), Some("guitar-a"), "A still has its headset");
        sw.on_unit(DongleId::new(GUITAR, "A"), false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn windows_choosing_the_guitar_without_a_headset_is_undone() {
        let (m, _mem, mut sw) = two_guitars();
        sw.on_unit(DongleId::new(GUITAR, "A"), true);
        m.windows_sets_default("guitar-b"); // the other guitar has no headset
        sw.on_default_changed();
        assert_eq!(m.current().as_deref(), Some("guitar-a"));
    }

    #[test]
    fn a_unit_without_a_known_key_uses_the_first_output_of_its_model() {
        let (m, _mem, mut sw) = two_guitars();
        sw.on_headset(GUITAR, true);
        assert_eq!(m.current().as_deref(), Some("guitar-a"));
    }

    #[test]
    fn an_output_without_a_known_unit_is_used_for_any_unit_of_its_model() {
        let (m, _mem, mut sw) = setup();
        m.add_for("guitar", Some(GUITAR));
        sw.on_unit(DongleId::new(GUITAR, "A"), true);
        assert_eq!(m.current().as_deref(), Some("guitar"));
    }

    #[test]
    fn a_guitar_whose_output_is_missing_does_not_borrow_the_other_ones() {
        let (m, _mem, mut sw) = setup();
        m.add_unit("guitar-b", GUITAR, "B");
        sw.on_unit(DongleId::new(GUITAR, "A"), true); // A has no output (yet)
        assert_eq!(m.current().as_deref(), Some("tv"));
        m.add_unit("guitar-a", GUITAR, "A");
        sw.on_devices_changed();
        assert_eq!(m.current().as_deref(), Some("guitar-a"));
    }

    #[test]
    fn outputs_are_picked_by_unit_then_by_model() {
        let dev = |id: &str, kind, unit: Option<&str>| Device { id: id.into(), name: id.into(), dongle: Some(kind), unit: unit.map(Into::into) };
        let devices = [dev("a", GUITAR, Some("A")), dev("b", GUITAR, Some("B")), dev("p", PULSE, None)];
        let pick = |id: DongleId| pick_output(&devices, &id).map(|d| d.id.clone());
        assert_eq!(pick(DongleId::new(GUITAR, "B")).as_deref(), Some("b"));
        assert_eq!(pick(DongleId::new(GUITAR, "C")), None, "known units, none matches");
        assert_eq!(pick(DongleId::of(GUITAR)).as_deref(), Some("a"), "unit unknown: first of the model");
        assert_eq!(pick(DongleId::new(PULSE, "X")).as_deref(), Some("p"), "output of unknown unit");
        assert_eq!(pick(DongleId::of(LINK)), None);
    }
}
