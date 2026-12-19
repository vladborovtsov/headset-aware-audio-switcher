//! The switching policy, independent of the operating system.
//!
//! Goal: the adapter is the default output only while a headset is connected to it; otherwise
//! the default is whatever the user last had (the "saved" device).
//!
//! The rules are idempotent, so Windows' notifications about changes we caused ourselves do
//! not need special handling.

use std::fmt::Display;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_adapter: bool,
}

/// What the policy needs from the audio system.
pub trait AudioBackend {
    /// Current default render device (console role).
    fn default_render(&self) -> Option<Device>;
    /// All active render devices.
    fn list(&self) -> Vec<Device>;
    /// The adapter's render endpoint, if it is present and active.
    fn find_adapter(&self) -> Option<Device>;
    /// Any active render device that is not the adapter, used when nothing was saved.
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
    headset: bool,
    /// When false the output is left alone (paused); state is still tracked.
    enabled: bool,
    log: Box<dyn Fn(&dyn Display)>,
}

impl<B: AudioBackend, S: SavedStore> Switcher<B, S> {
    pub fn new(backend: B, store: S, log: Box<dyn Fn(&dyn Display)>) -> Self {
        let saved = store.load();
        Self { backend, store, saved, headset: false, enabled: true, log }
    }

    /// Call once at start-up, before the first headset state arrives.
    pub fn init(&mut self) {
        if let Some(cur) = self.backend.default_render() {
            if !cur.is_adapter {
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
        if !self.headset && self.enabled {
            let already = self.backend.default_render().is_some_and(|d| d.id == id);
            if !already {
                self.set(id);
            }
        }
    }

    /// The headset state changed.
    pub fn on_headset(&mut self, connected: bool) {
        self.headset = connected;
        self.reconcile();
    }

    /// An audio endpoint appeared, disappeared or changed state.
    pub fn on_devices_changed(&mut self) {
        self.reconcile();
    }

    /// Windows says the default output changed.
    pub fn on_default_changed(&mut self) {
        let Some(cur) = self.backend.default_render() else { return };
        if !cur.is_adapter {
            // The user (or we) moved to a normal device: that is the one to return to.
            self.remember(&cur);
        } else if !self.headset && self.enabled {
            // Windows auto-selected the freshly plugged-in adapter, but no headset is on it.
            (self.log)(&"adapter became default without a headset; switching back");
            self.restore();
        }
    }

    fn reconcile(&mut self) {
        let cur = self.backend.default_render();
        if self.headset {
            if let Some(c) = cur.as_ref().filter(|c| !c.is_adapter) {
                self.remember(c);
            }
            if !self.enabled {
                return;
            }
            if let Some(adapter) = self.backend.find_adapter() {
                if cur.as_ref().map(|c| &c.id) != Some(&adapter.id) {
                    (self.log)(&format!("headset connected: default output -> {}", adapter.name));
                    self.set(&adapter.id);
                }
            }
            // No adapter endpoint yet: on_devices_changed() retries when it shows up.
        } else if self.enabled && cur.as_ref().is_some_and(|c| c.is_adapter) {
            (self.log)(&"headset not connected: leaving the adapter");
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
        sw.on_headset(false);
        plug_adapter(&m, &mut sw);
        assert_eq!(m.current().as_deref(), Some("tv"));
        assert_eq!(mem.load().as_deref(), Some("tv"));
    }

    #[test]
    fn headset_connect_switches_and_disconnect_restores() {
        let (m, _mem, mut sw) = setup();
        sw.on_headset(false);
        plug_adapter(&m, &mut sw);
        sw.on_headset(true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_default_changed(); // echo of our own change
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn headset_connected_before_endpoint_appears() {
        let (m, _mem, mut sw) = setup();
        sw.on_headset(true); // HID is up, audio endpoint not yet
        assert_eq!(m.current().as_deref(), Some("tv"));
        m.add("ps", true);
        sw.on_devices_changed();
        assert_eq!(m.current().as_deref(), Some("ps"));
    }

    #[test]
    fn windows_auto_switch_is_left_alone_when_headset_already_connected() {
        let (m, _mem, mut sw) = setup();
        sw.on_headset(true);
        plug_adapter(&m, &mut sw);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn manual_choice_while_headset_connected_is_respected_and_remembered() {
        let (m, mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        // User picks the monitor on purpose.
        m.windows_sets_default("monitor");
        sw.on_default_changed();
        assert_eq!(m.current().as_deref(), Some("monitor"));
        assert_eq!(mem.load().as_deref(), Some("monitor"));
        // Headset leaves: default is not the adapter, nothing to undo.
        let before = m.calls().len();
        sw.on_headset(false);
        assert_eq!(m.calls().len(), before);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn restores_to_last_device_the_user_used() {
        let (m, _mem, mut sw) = setup();
        m.windows_sets_default("monitor");
        sw.on_default_changed();
        plug_adapter(&m, &mut sw);
        sw.on_headset(true);
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn saved_device_that_vanished_falls_back() {
        let (m, _mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(true);
        m.remove("tv"); // TV switched off / unplugged while the headset is in use
        sw.on_headset(false);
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
        sw.on_headset(false);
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
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        assert!(m.calls().is_empty());
        // The user picks the TV; from then on it is the way back.
        m.windows_sets_default("tv");
        sw.on_default_changed();
        sw.on_headset(true);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn no_other_device_means_no_switch() {
        let m = Mock::default();
        m.add("ps", true);
        m.windows_sets_default("ps");
        let mut sw = Switcher::new(m.clone(), Mem::default(), Box::new(|_| {}));
        sw.init();
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        assert!(m.calls().is_empty());
    }

    #[test]
    fn repeated_events_do_not_repeat_switches() {
        let (m, _mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(true);
        let n = m.calls().len();
        sw.on_headset(true);
        sw.on_devices_changed();
        sw.on_default_changed();
        assert_eq!(m.calls().len(), n);
    }

    #[test]
    fn paused_switcher_never_touches_the_output_but_keeps_tracking() {
        let (m, mem, mut sw) = setup();
        sw.set_enabled(false);
        plug_adapter(&m, &mut sw); // Windows auto-selects the adapter; we must not undo it
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.on_headset(true);
        sw.on_headset(false);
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
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("ps"));
        sw.set_enabled(true); // adapter is default but no headset: leave it
        assert_eq!(m.current().as_deref(), Some("tv"));
        sw.set_enabled(false);
        sw.on_headset(true);
        assert_eq!(m.current().as_deref(), Some("tv"));
        sw.set_enabled(true); // headset present: take the adapter
        assert_eq!(m.current().as_deref(), Some("ps"));
    }

    #[test]
    fn choosing_the_return_output_applies_it_when_no_headset() {
        let (m, mem, mut sw) = setup();
        sw.on_headset(false);
        sw.set_return_device("monitor");
        assert_eq!(m.current().as_deref(), Some("monitor"));
        assert_eq!(mem.load().as_deref(), Some("monitor"));
        assert_eq!(sw.saved(), Some("monitor"));
    }

    #[test]
    fn choosing_the_return_output_during_a_call_only_remembers_it() {
        let (m, mem, mut sw) = setup();
        plug_adapter(&m, &mut sw);
        sw.on_headset(true);
        sw.set_return_device("monitor");
        assert_eq!(m.current().as_deref(), Some("ps"), "headset keeps the output");
        assert_eq!(mem.load().as_deref(), Some("monitor"));
        sw.on_headset(false);
        assert_eq!(m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn unknown_return_output_is_ignored() {
        let (m, mem, mut sw) = setup();
        sw.on_headset(false);
        sw.set_return_device("nope");
        assert_eq!(sw.saved(), Some("tv"));
        assert_eq!(mem.load().as_deref(), Some("tv"));
        assert!(m.calls().is_empty());
    }
}
