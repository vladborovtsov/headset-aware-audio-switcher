//! The older PULSE wireless headset dongle (USB `054c:0d5e`).
//!
//! Unlike the PlayStation Link adapter this dongle cannot be polled: its state is not readable and
//! it sends nothing while nothing changes. It pushes an 8-byte HID input report (`0xB0`) when the
//! link or a control on the headset changes, so the detector listens and keeps track.
//! See `docs/OBSERVATIONS-ps-pulse-dongle.md` for how these values were found.

use crate::headset::HeadsetState;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Input report that carries the headset's link state and controls.
pub const REPORT_ID: u8 = 0xB0;
/// Usage page of the HID collection that holds it (Windows exposes each collection separately).
pub const USAGE_PAGE: u16 = 0xFF01;

/// Event codes in byte 5 of the report.
const EV_LINK_STEP: u8 = 0x59;
const EV_LINK_UP: u8 = 0x5A;
const EV_LINK_DOWN: u8 = 0x5B;
const EV_VOLUME_UP: u8 = 0x11;
const EV_VOLUME_DOWN: u8 = 0x12;
const EV_GAME: u8 = 0x13;
const EV_CHAT: u8 = 0x14;
const EV_MIC: u8 = 0x15;

/// What one report says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The headset linked up (switch-on, or reconnect after a drop).
    LinkUp,
    /// The link was lost (switch-off, out of range).
    LinkDown,
    /// A step on the way to either; carries no decision.
    LinkStep,
    /// A control was used (volume, Game, Chat, mic). Only a linked headset sends these.
    Control,
    /// A report with a code this program does not know.
    Unknown(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub event: Event,
    /// Byte 4 bit 1: the mic switch is on "muted".
    pub mic_muted: bool,
    /// Headset volume, 0 to 6 (byte 7 / 10).
    pub volume: u8,
    /// Raw bytes 4 and 5, for the log.
    pub b4: u8,
    pub b5: u8,
}

/// Decode a report as read from the HID device (report id first). `None` for anything that is not
/// a complete `0xB0` report.
pub fn decode(raw: &[u8]) -> Option<Report> {
    if raw.len() < 8 || raw[0] != REPORT_ID {
        return None;
    }
    let (b4, b5, b7) = (raw[4], raw[5], raw[7]);
    let event = match b5 {
        EV_LINK_UP => Event::LinkUp,
        EV_LINK_DOWN => Event::LinkDown,
        EV_LINK_STEP => Event::LinkStep,
        EV_VOLUME_UP | EV_VOLUME_DOWN | EV_GAME | EV_CHAT | EV_MIC => Event::Control,
        other => Event::Unknown(other),
    };
    Some(Report { event, mic_muted: b4 & 0x02 != 0, volume: b7 / 10, b4, b5 })
}

/// Turns reports into debounced connected / disconnected states.
///
/// A link that drops is usually back a few seconds later, and switching the output twice for a
/// flicker would be worse than waiting. So `LinkDown` is only acted on when no `LinkUp` follows
/// within `down_grace`. Everything else is immediate.
pub struct Tracker {
    down_grace: Duration,
    /// What the headset is believed to be doing right now (`None` = nothing heard yet).
    believed: Option<bool>,
    /// What was last reported to the caller.
    emitted: Option<bool>,
    down_since: Option<Instant>,
}

impl Tracker {
    pub fn new(down_grace: Duration) -> Self {
        Self { down_grace, believed: None, emitted: None, down_since: None }
    }

    /// Forget everything (the dongle was unplugged or re-opened).
    pub fn reset(&mut self) {
        *self = Self::new(self.down_grace);
    }

    pub fn on_report(&mut self, report: &Report, now: Instant) -> Option<HeadsetState> {
        match report.event {
            Event::LinkUp | Event::Control => {
                self.down_since = None;
                self.believed = Some(true);
            }
            Event::LinkDown => {
                if self.down_since.is_none() {
                    self.down_since = Some(now);
                }
            }
            Event::LinkStep | Event::Unknown(_) => {}
        }
        self.emit(report)
    }

    /// Call regularly: reports a pending disconnect once the grace period has passed.
    pub fn on_tick(&mut self, now: Instant) -> Option<HeadsetState> {
        let since = self.down_since?;
        if now.duration_since(since) < self.down_grace {
            return None;
        }
        self.down_since = None;
        self.believed = Some(false);
        self.emit_state(false, "link lost")
    }

    /// How long the caller may wait for the next report before it has to call [`Tracker::on_tick`].
    pub fn next_wait(&self, now: Instant, at_most: Duration) -> Duration {
        match self.down_since {
            Some(since) => (since + self.down_grace).saturating_duration_since(now).min(at_most),
            None => at_most,
        }
    }

    fn emit(&mut self, report: &Report) -> Option<HeadsetState> {
        let connected = self.believed?;
        let detail = format!("0xB0 b4={:02x} b5={:02x} mic {} volume {}", report.b4, report.b5, if report.mic_muted { "muted" } else { "on" }, report.volume);
        self.emit_state(connected, &detail)
    }

    fn emit_state(&mut self, connected: bool, detail: &str) -> Option<HeadsetState> {
        if self.emitted == Some(connected) {
            return None;
        }
        self.emitted = Some(connected);
        Some(HeadsetState { connected, name: String::new(), detail: detail.to_string(), readable: true, known: true })
    }
}

/// Anything that delivers the dongle's input reports.
pub trait ReportSource {
    /// Wait up to `timeout` for one report. `Ok(None)` means nothing arrived in time; an error
    /// means the dongle is gone.
    fn read(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>>;
}

/// Opens (or re-opens) the dongle's HID interface.
pub type Opener = dyn FnMut() -> io::Result<Box<dyn ReportSource>>;

#[derive(Debug, Clone, Copy)]
pub struct PulseConfig {
    /// How long a lost link may stay lost before it counts as a disconnect.
    pub down_grace: Duration,
}

impl Default for PulseConfig {
    fn default() -> Self {
        Self { down_grace: Duration::from_millis(2000) }
    }
}

/// How often a closed dongle is looked for again.
const REOPEN_EVERY: Duration = Duration::from_secs(1);
/// Longest single wait, so `stop` is noticed promptly.
const MAX_WAIT: Duration = Duration::from_millis(250);

/// Listen until `stop` is set, calling `on_change` whenever the reported state changes. A dongle
/// that cannot be opened or read is reported as [`HeadsetState::unreadable`] and looked for again.
/// A freshly opened one is "waiting" until its first report, since its state cannot be read.
pub fn run(open: &mut Opener, cfg: &PulseConfig, stop: &AtomicBool, on_change: &mut dyn FnMut(&HeadsetState)) {
    let mut tracker = Tracker::new(cfg.down_grace);
    let mut source: Option<Box<dyn ReportSource>> = None;
    let mut last: Option<HeadsetState> = None;
    let mut report = |state: HeadsetState, on_change: &mut dyn FnMut(&HeadsetState)| {
        if last.as_ref() != Some(&state) {
            last = Some(state.clone());
            on_change(&state);
        }
    };
    while !stop.load(Ordering::Relaxed) {
        if source.is_none() {
            match open() {
                Ok(s) => {
                    source = Some(s);
                    tracker.reset();
                    report(HeadsetState::waiting(), on_change);
                }
                Err(_) => {
                    report(HeadsetState::unreadable(), on_change);
                    std::thread::sleep(REOPEN_EVERY);
                    continue;
                }
            }
        }
        let now = Instant::now();
        let wait = tracker.next_wait(now, MAX_WAIT);
        match source.as_mut().expect("opened above").read(wait) {
            Ok(Some(raw)) => {
                if let Some(r) = decode(&raw) {
                    if let Some(state) = tracker.on_report(&r, Instant::now()) {
                        report(state, on_change);
                    }
                }
            }
            Ok(None) => {}
            Err(_) => {
                source = None;
                report(HeadsetState::unreadable(), on_change);
                continue;
            }
        }
        if let Some(state) = tracker.on_tick(Instant::now()) {
            report(state, on_change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn rep(b4: u8, b5: u8) -> Vec<u8> {
        vec![0xB0, 0x02, 0x32, 0x50, b4, b5, 0x11, 0x28]
    }

    fn decoded(b4: u8, b5: u8) -> Report {
        decode(&rep(b4, b5)).unwrap()
    }

    const GRACE: Duration = Duration::from_millis(2000);

    #[test]
    fn decodes_the_captured_reports() {
        // Bytes taken from research/captures/pulse_0d5e_buttons.log.
        assert_eq!(decoded(0xed, 0x59).event, Event::LinkStep);
        assert_eq!(decoded(0xed, 0x5a).event, Event::LinkUp);
        assert_eq!(decoded(0xe1, 0x5b).event, Event::LinkDown);
        assert_eq!(decoded(0xed, 0x13).event, Event::Control);
        assert_eq!(decoded(0xed, 0x11).event, Event::Control);
        assert_eq!(decoded(0xed, 0x77).event, Event::Unknown(0x77));
    }

    #[test]
    fn decodes_mic_and_volume() {
        assert!(!decoded(0xed, 0x15).mic_muted);
        assert!(decoded(0xef, 0x15).mic_muted);
        let r = decode(&[0xB0, 0x03, 0x64, 0x50, 0xed, 0x11, 0x11, 0x32]).unwrap();
        assert_eq!(r.volume, 5);
    }

    #[test]
    fn ignores_other_or_short_reports() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[0xB0, 1, 2]), None);
        assert_eq!(decode(&[0x01, 0, 0, 0, 0, 0x5a, 0, 0]), None);
    }

    #[test]
    fn switch_on_connects_and_switch_off_disconnects_after_the_grace_time() {
        let t0 = Instant::now();
        let mut t = Tracker::new(GRACE);
        assert_eq!(t.on_report(&decoded(0xed, 0x59), t0), None, "a step alone decides nothing");
        let up = t.on_report(&decoded(0xed, 0x5a), t0).unwrap();
        assert!(up.connected && up.known && up.readable);

        assert_eq!(t.on_report(&decoded(0xe9, 0x59), t0 + Duration::from_secs(60)), None);
        assert_eq!(t.on_report(&decoded(0xe1, 0x5b), t0 + Duration::from_secs(60)), None, "wait out the grace time");
        assert_eq!(t.on_tick(t0 + Duration::from_secs(61)), None);
        let down = t.on_tick(t0 + Duration::from_secs(62)).unwrap();
        assert!(!down.connected && down.known);
        assert_eq!(t.on_tick(t0 + Duration::from_secs(70)), None, "reported once");
    }

    #[test]
    fn a_short_drop_is_not_a_disconnect() {
        let t0 = Instant::now();
        let mut t = Tracker::new(GRACE);
        t.on_report(&decoded(0xed, 0x5a), t0);
        t.on_report(&decoded(0xe5, 0x5b), t0 + Duration::from_secs(10)); // link lost
        t.on_report(&decoded(0xed, 0x59), t0 + Duration::from_secs(11)); // back within 2 s
        assert_eq!(t.on_report(&decoded(0xed, 0x5a), t0 + Duration::from_secs(11)), None);
        assert_eq!(t.on_tick(t0 + Duration::from_secs(20)), None);
    }

    #[test]
    fn a_control_report_proves_the_link_is_up() {
        let t0 = Instant::now();
        let mut t = Tracker::new(GRACE);
        // The program started with the headset already on: nothing is known until it is used.
        let s = t.on_report(&decoded(0xed, 0x11), t0).unwrap();
        assert!(s.connected);
        assert_eq!(t.on_report(&decoded(0xed, 0x13), t0), None, "no change, nothing to report");
    }

    #[test]
    fn a_link_loss_first_is_reported_as_disconnected() {
        let t0 = Instant::now();
        let mut t = Tracker::new(GRACE);
        t.on_report(&decoded(0xe1, 0x5b), t0);
        let s = t.on_tick(t0 + GRACE).unwrap();
        assert!(!s.connected && s.known);
    }

    #[test]
    fn an_unknown_code_changes_nothing() {
        let t0 = Instant::now();
        let mut t = Tracker::new(GRACE);
        assert_eq!(t.on_report(&decoded(0xed, 0x77), t0), None);
        t.on_report(&decoded(0xed, 0x5a), t0);
        assert_eq!(t.on_report(&decoded(0xed, 0x77), t0), None);
    }

    #[test]
    fn next_wait_shrinks_while_a_disconnect_is_pending() {
        let t0 = Instant::now();
        let mut t = Tracker::new(GRACE);
        assert_eq!(t.next_wait(t0, MAX_WAIT), MAX_WAIT);
        t.on_report(&decoded(0xe1, 0x5b), t0);
        assert_eq!(t.next_wait(t0 + GRACE - Duration::from_millis(40), MAX_WAIT), Duration::from_millis(40));
        assert_eq!(t.next_wait(t0 + GRACE * 2, MAX_WAIT), Duration::ZERO);
    }

    /// Delivers scripted reads (an empty read waits out its timeout), then reports the dongle gone.
    struct Script(VecDeque<io::Result<Option<Vec<u8>>>>);
    impl ReportSource for Script {
        fn read(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
            let next = self.0.pop_front().unwrap_or_else(|| Err(io::Error::from(io::ErrorKind::BrokenPipe)));
            if let Ok(None) = next {
                std::thread::sleep(timeout);
            }
            next
        }
    }

    #[test]
    fn run_reports_waiting_connect_disconnect_and_unplug() {
        let cfg = PulseConfig { down_grace: Duration::from_millis(30) };
        let stop = AtomicBool::new(false);
        let script = Script(VecDeque::from([
            Ok(Some(rep(0xed, 0x59))),
            Ok(Some(rep(0xed, 0x5a))),
            Ok(Some(rep(0xe1, 0x5b))),
            Ok(None),
            Ok(None),
            Ok(None),
        ]));
        let mut once = Some(script);
        let mut open = move || -> io::Result<Box<dyn ReportSource>> {
            match once.take() {
                Some(s) => Ok(Box::new(s)),
                None => Err(io::Error::from(io::ErrorKind::NotFound)),
            }
        };
        let mut seen: Vec<&str> = Vec::new();
        run(&mut open, &cfg, &stop, &mut |s| {
            seen.push(match (s.readable, s.known, s.connected) {
                (false, _, _) => "unreadable",
                (true, false, _) => "waiting",
                (true, true, true) => "connected",
                (true, true, false) => "disconnected",
            });
            if !s.readable && seen.len() > 1 {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(seen, ["waiting", "connected", "disconnected", "unreadable"]);
    }
}
