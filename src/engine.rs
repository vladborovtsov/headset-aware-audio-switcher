//! The watcher: turns headset, device and user events into [`Switcher`] calls and publishes a
//! [`Status`] snapshot that a user interface can show.
//!
//! [`Core`] is plain logic (tested with a fake audio system on any OS). On Windows, [`start`]
//! wires it to the real audio system and the HID poller on background threads; both the CLI
//! `run` command and the GUI use it.

use crate::dongle::{DongleId, DongleKind};
use crate::event::{Command, Event};
use crate::headset::HeadsetState;
use crate::switcher::{AudioBackend, Device, SavedStore, Switcher};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Display;
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::OnceLock;
use std::time::Instant;

/// How many log lines are kept for the GUI.
pub const LOG_LINES: usize = 200;

/// What a user interface shows. Replaced piecewise by the engine thread; read by cloning.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// Last debounced state of every dongle that has reported (none until its first report).
    pub headsets: BTreeMap<DongleKind, HeadsetState>,
    /// The dongle whose headset connected last (the one that owns the output), if any is connected.
    pub active: Option<DongleKind>,
    pub default_output: Option<Device>,
    /// Id of the output restored when no headset is connected.
    pub saved: Option<String>,
    /// Active output devices.
    pub devices: Vec<Device>,
    /// True while at least one dongle has an output device.
    pub adapter_present: bool,
    pub paused: bool,
    /// False once the engine has stopped.
    pub running: bool,
    pub log: VecDeque<String>,
    /// The last time the output moved to a headset or back, with a number that goes up each time
    /// (so a user interface can tell a new one from one it has already shown).
    pub switched: Option<(u64, Switched)>,
}

/// The output moved because of a headset. Carries the name of the output now in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switched {
    ToHeadset(String),
    Back(String),
}

/// Notices when the output has moved to a headset or back, by looking at the result after every
/// event. Going by the result and not by what the switcher did also covers a dongle whose output
/// disappears together with the headset (a guitar being switched off): there Windows moves the
/// output by itself and the switcher has nothing left to do.
#[derive(Default)]
struct SwitchWatch {
    /// Id of the dongle output in use, while one is.
    dongle_output: Option<String>,
}

impl SwitchWatch {
    /// Take the situation as it is, without reporting anything: at start-up and while paused.
    fn accept(&mut self, default: Option<&Device>) {
        self.dongle_output = default.filter(|d| d.is_adapter()).map(|d| d.id.clone());
    }

    /// `has_headset`: the default output belongs to a dongle with a headset connected.
    /// `any_headset`: a headset is connected to some dongle.
    fn observe(&mut self, default: Option<&Device>, devices: &[Device], has_headset: bool, any_headset: bool) -> Option<Switched> {
        let now = default?;
        if now.is_adapter() {
            // A dongle without a headset is not reported: the switcher is about to undo it.
            if !has_headset || self.dongle_output.as_ref() == Some(&now.id) {
                return None;
            }
            self.dongle_output = Some(now.id.clone());
            return Some(Switched::ToHeadset(now.name.clone()));
        }
        if !any_headset {
            return self.dongle_output.take().map(|_| Switched::Back(now.name.clone()));
        }
        // A normal output although a headset is connected. If the dongle's output is still there,
        // the user picked this one, which is no news to them. If it is gone, the "disconnected"
        // is about to follow and will be reported then.
        if devices.iter().any(|d| Some(&d.id) == self.dongle_output.as_ref()) {
            self.dongle_output = None;
        }
        None
    }
}

pub type Shared = Arc<Mutex<Status>>;
/// Receives every log line (already time-stamped). Called from the engine thread.
pub type Sink = Arc<dyn Fn(&str) + Send + Sync>;
/// Called after the status changed, e.g. to repaint a window.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub fn lock(status: &Shared) -> MutexGuard<'_, Status> {
    status.lock().unwrap_or_else(|e| e.into_inner())
}

static START: OnceLock<Instant> = OnceLock::new();

/// Seconds since the program started logging (the time stamp in every log line).
pub fn elapsed_secs() -> f32 {
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// Time-stamps a message, keeps it in the status log and hands it to the sink.
#[derive(Clone)]
pub struct Logger {
    status: Shared,
    sink: Sink,
}

impl Logger {
    pub fn new(status: Shared, sink: Sink) -> Self {
        elapsed_secs(); // start the clock
        Self { status, sink }
    }

    pub fn line(&self, msg: &dyn Display) {
        let line = format!("[{:8.1}s] {msg}", elapsed_secs());
        {
            let mut st = lock(&self.status);
            st.log.push_back(line.clone());
            while st.log.len() > LOG_LINES {
                st.log.pop_front();
            }
        }
        (self.sink)(&line);
    }
}

pub struct Core<B: AudioBackend, S: SavedStore> {
    sw: Switcher<B, S>,
    status: Shared,
    notify: Notify,
    logger: Logger,
    last_connected: BTreeMap<DongleId, bool>,
    watch: SwitchWatch,
}

impl<B: AudioBackend, S: SavedStore> Core<B, S> {
    pub fn new(backend: B, store: S, status: Shared, sink: Sink, notify: Notify) -> Self {
        let logger = Logger::new(status.clone(), sink);
        let for_switcher = logger.clone();
        let sw = Switcher::new(backend, store, Box::new(move |m| for_switcher.line(m)));
        lock(&status).running = true;
        Self { sw, status, notify, logger, last_connected: BTreeMap::new(), watch: SwitchWatch::default() }
    }

    pub fn logger(&self) -> &Logger {
        &self.logger
    }

    /// Call once before the first event.
    pub fn init(&mut self) {
        self.sw.init();
        self.watch.accept(self.sw.backend().default_render().as_ref());
        self.refresh();
    }

    /// Handle one event; returns false when the engine should stop.
    pub fn handle(&mut self, ev: Event) -> bool {
        match ev {
            Event::Headset(kind, s) => {
                self.logger.line(&format_args!("{}: {s}", kind.label()));
                let connected = s.connected;
                lock(&self.status).headsets.insert(kind, s);
                if !connected {
                    // A first report of "no headset" must still undo Windows picking the output of a
                    // freshly plugged-in dongle at start-up (the rules are idempotent).
                    self.sw.on_devices_changed();
                }
            }
            Event::Unit(id, connected) => {
                // Only the connected/not-connected edge matters, not name or detail changes.
                if self.last_connected.insert(id.clone(), connected) != Some(connected) {
                    self.sw.on_unit(id, connected);
                    if let Some(active) = self.sw.newest() {
                        self.logger.line(&format_args!("headset in use: {}", active.label()));
                    }
                }
            }
            Event::DefaultChanged => self.sw.on_default_changed(),
            Event::DevicesChanged => self.sw.on_devices_changed(),
            Event::Command(Command::SetReturnDevice(id)) => self.sw.set_return_device(&id),
            Event::Command(Command::Pause(paused)) => self.sw.set_enabled(!paused),
            Event::Command(Command::Quit) => {
                lock(&self.status).running = false;
                (self.notify)();
                return false;
            }
        }
        self.refresh();
        true
    }

    fn refresh(&mut self) {
        // Ask the audio system first and take the lock afterwards: it can be slow, and the
        // logger needs the same lock.
        let default_output = self.sw.backend().default_render();
        let devices = self.sw.backend().list();
        let saved = self.sw.saved().map(str::to_string);
        let paused = !self.sw.enabled();
        let active = self.sw.newest();
        let switched = if paused {
            self.watch.accept(default_output.as_ref());
            None
        } else {
            let has_headset = default_output.as_ref().is_some_and(|d| self.sw.has_headset(d));
            self.watch.observe(default_output.as_ref(), &devices, has_headset, active.is_some())
        };
        {
            let mut st = lock(&self.status);
            if let Some(s) = switched {
                let number = st.switched.as_ref().map_or(1, |(n, _)| n + 1);
                st.switched = Some((number, s));
            }
            st.adapter_present = devices.iter().any(|d| d.is_adapter());
            st.active = active;
            st.default_output = default_output;
            st.devices = devices;
            st.saved = saved;
            st.paused = paused;
        }
        (self.notify)();
    }
}

// ---------------------------------------------------------------------------------------------
// Windows wiring
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
pub use win::{start, EngineConfig, EngineHandle};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::audio_win::WinAudio;
    use crate::detect::{self, DetectConfig};
    use crate::dongle::DongleNames;
    use crate::store::FileStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Sender};
    use std::thread::JoinHandle;

    pub struct EngineConfig {
        /// Which output device name belongs to which dongle.
        pub names: DongleNames,
        pub detect: DetectConfig,
    }

    /// Controls a running engine. Dropping it does not stop the engine; send [`Command::Quit`].
    pub struct EngineHandle {
        tx: Sender<Event>,
        status: Shared,
        stop_detectors: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    }

    impl EngineHandle {
        pub fn send(&self, command: Command) {
            let _ = self.tx.send(Event::Command(command));
        }

        pub fn status(&self) -> Status {
            lock(&self.status).clone()
        }

        /// Ask the engine to stop and wait for it.
        pub fn quit(mut self) {
            self.send(Command::Quit);
            self.stop_detectors.store(true, Ordering::Relaxed);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }

        /// Wait until the engine stops (it only does after `Quit`).
        pub fn join(mut self) {
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    /// Start watching. Returns once the audio services are connected, or the reason they are not.
    pub fn start(cfg: EngineConfig, sink: Sink, notify: Notify) -> Result<EngineHandle, String> {
        let status: Shared = Arc::new(Mutex::new(Status::default()));
        let (tx, rx) = channel::<Event>();
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let stop_detectors = Arc::new(AtomicBool::new(false));

        let thread_status = status.clone();
        let thread_tx = tx.clone();
        let thread_stop = stop_detectors.clone();
        let join = std::thread::spawn(move || {
            // COM objects must stay on the thread that created them.
            let mut audio = match WinAudio::new(cfg.names.clone()) {
                Ok(a) => a,
                Err(e) => return drop(ready_tx.send(Err(format!("cannot open the Windows audio services: {e}")))),
            };
            if let Err(e) = audio.watch(thread_tx.clone()) {
                return drop(ready_tx.send(Err(format!("cannot watch audio device changes: {e}"))));
            }
            let mut core = Core::new(audio, FileStore::default_location(), thread_status, sink, notify);
            core.init();

            let detect_tx = thread_tx;
            detect::spawn(
                cfg.detect,
                thread_stop,
                Arc::new(move |detected| {
                    let _ = detect_tx.send(match detected {
                        detect::Detected::Headset(kind, s) => Event::Headset(kind, s.clone()),
                        detect::Detected::Unit(id, connected) => Event::Unit(id, connected),
                    });
                }),
            );
            let _ = ready_tx.send(Ok(()));

            for ev in rx {
                if !core.handle(ev) {
                    break;
                }
            }
        });

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(EngineHandle { tx, status, stop_detectors, join: Some(join) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the watcher stopped while starting".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Mem, Mock};

    struct Rig {
        m: Mock,
        mem: Mem,
        status: Shared,
        core: Core<Mock, Mem>,
        notified: Arc<Mutex<u32>>,
        printed: Arc<Mutex<Vec<String>>>,
    }

    fn rig() -> Rig {
        let m = Mock::default();
        m.add("tv", false);
        m.add("monitor", false);
        m.windows_sets_default("tv");
        let mem = Mem::default();
        let status: Shared = Arc::new(Mutex::new(Status::default()));
        let notified = Arc::new(Mutex::new(0));
        let printed = Arc::new(Mutex::new(Vec::new()));
        let (n, p) = (notified.clone(), printed.clone());
        let mut core = Core::new(
            m.clone(),
            mem.clone(),
            status.clone(),
            Arc::new(move |l| p.lock().unwrap().push(l.to_string())),
            Arc::new(move || *n.lock().unwrap() += 1),
        );
        core.init();
        Rig { m, mem, status, core, notified, printed }
    }

    fn state(connected: bool) -> HeadsetState {
        let mut s = HeadsetState::unreadable();
        s.readable = true;
        s.known = true;
        s.connected = connected;
        s.name = "PULSE Elite".into();
        s
    }

    /// A dongle reports, the way the detectors do: the dongle's own state, then its model's.
    fn feed(core: &mut Core<Mock, Mem>, kind: DongleKind, connected: bool) -> bool {
        feed_unit(core, DongleId::of(kind), connected)
    }

    fn feed_unit(core: &mut Core<Mock, Mem>, id: DongleId, connected: bool) -> bool {
        let kind = id.kind;
        core.handle(Event::Unit(id, connected));
        core.handle(Event::Headset(kind, state(connected)))
    }

    #[test]
    fn status_follows_the_headset_and_the_default_output() {
        let mut r = rig();
        assert!(lock(&r.status).running);
        assert_eq!(lock(&r.status).default_output.as_ref().map(|d| d.id.as_str()), Some("tv"));
        assert_eq!(lock(&r.status).saved.as_deref(), Some("tv"));
        assert!(!lock(&r.status).adapter_present);

        r.m.add("ps", true);
        r.core.handle(Event::DevicesChanged);
        assert!(lock(&r.status).adapter_present);

        feed(&mut r.core, DongleKind::PsLink, true);
        let st = lock(&r.status).clone();
        assert!(st.headsets[&DongleKind::PsLink].connected);
        assert_eq!(st.active, Some(DongleKind::PsLink));
        assert_eq!(st.default_output.unwrap().id, "ps");

        feed(&mut r.core, DongleKind::PsLink, false);
        assert_eq!(lock(&r.status).default_output.as_ref().unwrap().id, "tv");
        assert_eq!(r.m.current().as_deref(), Some("tv"));
    }

    #[test]
    fn commands_reach_the_switcher() {
        let mut r = rig();
        feed(&mut r.core, DongleKind::PsLink, false);
        r.core.handle(Event::Command(Command::SetReturnDevice("monitor".into())));
        assert_eq!(r.m.current().as_deref(), Some("monitor"));
        assert_eq!(lock(&r.status).saved.as_deref(), Some("monitor"));
        assert_eq!(r.mem.load_for_test().as_deref(), Some("monitor"));

        r.core.handle(Event::Command(Command::Pause(true)));
        assert!(lock(&r.status).paused);
        r.m.add("ps", true);
        r.m.windows_sets_default("ps");
        r.core.handle(Event::DefaultChanged);
        assert_eq!(r.m.current().as_deref(), Some("ps"), "paused: the adapter stays default");
        r.core.handle(Event::Command(Command::Pause(false)));
        assert!(!lock(&r.status).paused);
        assert_eq!(r.m.current().as_deref(), Some("monitor"));
    }

    #[test]
    fn quit_stops_the_loop_and_marks_the_engine_stopped() {
        let mut r = rig();
        assert!(feed(&mut r.core, DongleKind::PsLink, false));
        assert!(!r.core.handle(Event::Command(Command::Quit)));
        assert!(!lock(&r.status).running);
    }

    #[test]
    fn log_is_stamped_bounded_and_forwarded() {
        let r = rig();
        for _ in 0..(LOG_LINES + 50) {
            r.core.logger().line(&"x");
        }
        let st = lock(&r.status);
        assert_eq!(st.log.len(), LOG_LINES);
        assert!(st.log.back().unwrap().starts_with('['));
        drop(st);
        assert!(r.printed.lock().unwrap().len() >= LOG_LINES + 50);
        assert!(*r.notified.lock().unwrap() >= 1);
    }

    #[test]
    fn repeated_headset_samples_log_but_do_not_switch_twice() {
        let mut r = rig();
        r.m.add("ps", true);
        feed(&mut r.core, DongleKind::PsLink, true);
        let calls = r.m.calls().len();
        feed(&mut r.core, DongleKind::PsLink, true);
        assert_eq!(r.m.calls().len(), calls);
    }

    #[test]
    fn two_dongles_the_newest_headset_owns_the_output() {
        let mut r = rig();
        r.m.add_for("ps", Some(DongleKind::PsLink));
        r.m.add_for("pulse", Some(DongleKind::PsPulse));
        r.core.handle(Event::DevicesChanged);

        feed(&mut r.core, DongleKind::PsLink, true);
        feed(&mut r.core, DongleKind::PsPulse, true);
        let st = lock(&r.status).clone();
        assert_eq!(st.active, Some(DongleKind::PsPulse));
        assert_eq!(st.default_output.unwrap().id, "pulse");
        assert!(st.headsets[&DongleKind::PsLink].connected && st.headsets[&DongleKind::PsPulse].connected);

        feed(&mut r.core, DongleKind::PsPulse, false);
        let st = lock(&r.status).clone();
        assert_eq!(st.active, Some(DongleKind::PsLink));
        assert_eq!(st.default_output.unwrap().id, "ps");

        feed(&mut r.core, DongleKind::PsLink, false);
        let st = lock(&r.status).clone();
        assert_eq!(st.active, None);
        assert_eq!(st.default_output.unwrap().id, "tv");
    }

    #[test]
    fn a_waiting_dongle_is_shown_but_does_not_count_as_connected() {
        let mut r = rig();
        r.core.handle(Event::Headset(DongleKind::PsPulse, HeadsetState::waiting()));
        let st = lock(&r.status).clone();
        assert!(!st.headsets[&DongleKind::PsPulse].known);
        assert_eq!(st.active, None);
    }

    #[test]
    fn two_guitars_of_one_model_are_followed_separately() {
        let mut r = rig();
        let g = DongleKind::PdpGuitarPs4;
        r.m.add_unit("guitar-a", g, "A");
        r.m.add_unit("guitar-b", g, "B");
        r.core.handle(Event::DevicesChanged);

        feed_unit(&mut r.core, DongleId::new(g, "A"), true);
        assert_eq!(r.m.current().as_deref(), Some("guitar-a"));
        feed_unit(&mut r.core, DongleId::new(g, "B"), true);
        assert_eq!(r.m.current().as_deref(), Some("guitar-b"));
        // The model's own state stays "connected" while either has a headset; the switching does not.
        feed_unit(&mut r.core, DongleId::new(g, "B"), false);
        assert_eq!(r.m.current().as_deref(), Some("guitar-a"));
        assert_eq!(lock(&r.status).active, Some(g));
        feed_unit(&mut r.core, DongleId::new(g, "A"), false);
        assert_eq!(r.m.current().as_deref(), Some("tv"));
        assert_eq!(lock(&r.status).active, None);
    }

    /// The switches reported so far: how many, and the last one.
    fn switched(r: &Rig) -> (u64, Option<Switched>) {
        match lock(&r.status).switched.clone() {
            Some((n, s)) => (n, Some(s)),
            None => (0, None),
        }
    }

    fn to(name: &str) -> Option<Switched> {
        Some(Switched::ToHeadset(name.into()))
    }

    fn back(name: &str) -> Option<Switched> {
        Some(Switched::Back(name.into()))
    }

    #[test]
    fn switching_to_a_headset_and_back_is_reported_once_each() {
        let mut r = rig();
        r.m.add("ps", true);
        r.core.handle(Event::DevicesChanged);
        feed(&mut r.core, DongleKind::PsLink, false);
        assert_eq!(switched(&r), (0, None));
        feed(&mut r.core, DongleKind::PsLink, true);
        assert_eq!(switched(&r), (1, to("ps")));
        r.core.handle(Event::DefaultChanged); // Windows telling us about our own change
        feed(&mut r.core, DongleKind::PsLink, true);
        assert_eq!(switched(&r), (1, to("ps")));
        feed(&mut r.core, DongleKind::PsLink, false);
        r.core.handle(Event::DefaultChanged);
        assert_eq!(switched(&r), (2, back("tv")));
    }

    #[test]
    fn moving_between_two_headsets_is_reported() {
        let mut r = rig();
        r.m.add_for("ps", Some(DongleKind::PsLink));
        r.m.add_for("pulse", Some(DongleKind::PsPulse));
        feed(&mut r.core, DongleKind::PsLink, true);
        feed(&mut r.core, DongleKind::PsPulse, true);
        assert_eq!(switched(&r), (2, to("pulse")));
        feed(&mut r.core, DongleKind::PsPulse, false);
        assert_eq!(switched(&r), (3, to("ps")));
    }

    #[test]
    fn a_dongle_plugged_in_without_a_headset_is_not_reported() {
        let mut r = rig();
        r.m.add("ps", true);
        r.m.windows_sets_default("ps");
        r.core.handle(Event::DefaultChanged);
        assert_eq!(r.m.current().as_deref(), Some("tv"));
        assert_eq!(switched(&r), (0, None));
    }

    #[test]
    fn an_output_that_vanishes_with_its_headset_is_reported_as_back() {
        // A guitar switched off: its output goes first, Windows picks the TV, then the headset's
        // "disconnected" arrives.
        let mut r = rig();
        let g = DongleKind::PdpGuitarPs4;
        r.m.add_unit("guitar", g, "A");
        feed_unit(&mut r.core, DongleId::new(g, "A"), true);
        assert_eq!(switched(&r), (1, to("guitar")));
        r.m.remove("guitar");
        r.m.windows_sets_default("tv");
        r.core.handle(Event::DevicesChanged);
        r.core.handle(Event::DefaultChanged);
        feed_unit(&mut r.core, DongleId::new(g, "A"), false);
        assert_eq!(switched(&r), (2, back("tv")));
    }

    #[test]
    fn the_users_own_choice_of_output_is_not_reported() {
        let mut r = rig();
        r.m.add("ps", true);
        feed(&mut r.core, DongleKind::PsLink, true);
        r.m.windows_sets_default("monitor");
        r.core.handle(Event::DefaultChanged);
        feed(&mut r.core, DongleKind::PsLink, false);
        assert_eq!(switched(&r), (1, to("ps")));
        r.core.handle(Event::Command(Command::SetReturnDevice("tv".into())));
        assert_eq!(switched(&r), (1, to("ps")));
    }

    #[test]
    fn nothing_is_reported_while_paused_but_the_switch_on_resuming_is() {
        let mut r = rig();
        r.m.add("ps", true);
        r.core.handle(Event::Command(Command::Pause(true)));
        feed(&mut r.core, DongleKind::PsLink, true);
        assert_eq!(switched(&r), (0, None));
        r.core.handle(Event::Command(Command::Pause(false)));
        assert_eq!(switched(&r), (1, to("ps")));
    }

    #[test]
    fn starting_with_the_headset_already_in_use_is_not_reported() {
        let mut r = rig();
        r.m.add("ps", true);
        r.m.windows_sets_default("ps");
        r.core.init();
        r.core.handle(Event::Unit(DongleId::of(DongleKind::PsLink), true));
        assert_eq!(r.m.current().as_deref(), Some("ps"));
        assert_eq!(switched(&r), (0, None));
    }
}
