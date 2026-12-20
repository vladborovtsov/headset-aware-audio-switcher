//! Polls the PlayStation Link adapter and reports debounced state changes.

use crate::headset::{read_state, FeatureSource, HeadsetState};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Emits a state only after it has been seen `need` times in a row, and only when it differs
/// from the last emitted one.
pub struct Debouncer {
    need: u32,
    emitted: Option<HeadsetState>,
    candidate: Option<HeadsetState>,
    count: u32,
}

impl Debouncer {
    pub fn new(need: u32) -> Self {
        Self { need: need.max(1), emitted: None, candidate: None, count: 0 }
    }

    pub fn push(&mut self, sample: HeadsetState) -> Option<HeadsetState> {
        if self.candidate.as_ref() == Some(&sample) {
            self.count += 1;
        } else {
            self.candidate = Some(sample.clone());
            self.count = 1;
        }
        if self.count >= self.need && self.emitted.as_ref() != Some(&sample) {
            self.emitted = Some(sample.clone());
            return Some(sample);
        }
        None
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PollConfig {
    pub interval: Duration,
    /// Identical consecutive samples required before a change is reported.
    pub debounce: u32,
}

/// Opens (or re-opens) the adapter's HID interface.
pub type Opener = dyn FnMut() -> io::Result<Box<dyn FeatureSource>>;

/// Poll until `stop` is set, calling `on_change` for every debounced change. An adapter that
/// cannot be opened or read is reported as [`HeadsetState::unreadable`] and re-opened on the
/// next tick.
pub fn run(open: &mut Opener, cfg: &PollConfig, stop: &AtomicBool, on_change: &mut dyn FnMut(&HeadsetState)) {
    let mut source: Option<Box<dyn FeatureSource>> = None;
    let mut deb = Debouncer::new(cfg.debounce);
    while !stop.load(Ordering::Relaxed) {
        if source.is_none() {
            source = open().ok();
        }
        let sample = match source.as_mut().map(|s| read_state(s.as_mut())) {
            Some(Ok(state)) => state,
            Some(Err(_)) => {
                source = None; // force a re-open next tick
                HeadsetState::unreadable()
            }
            None => HeadsetState::unreadable(),
        };
        if let Some(state) = deb.push(sample) {
            on_change(&state);
        }
        std::thread::sleep(cfg.interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(connected: bool, b2: u8) -> HeadsetState {
        HeadsetState { connected, name: String::new(), detail: b2.to_string(), readable: true, known: true }
    }

    #[test]
    fn needs_consecutive_samples() {
        let mut d = Debouncer::new(2);
        assert_eq!(d.push(st(false, 0)), None);
        assert_eq!(d.push(st(false, 0)), Some(st(false, 0))); // initial state reported once
        assert_eq!(d.push(st(false, 0)), None);
    }

    #[test]
    fn single_glitch_is_ignored() {
        let mut d = Debouncer::new(2);
        d.push(st(false, 0));
        d.push(st(false, 0));
        assert_eq!(d.push(st(true, 0x10)), None); // one odd sample
        assert_eq!(d.push(st(false, 0)), None); // back again, nothing new to report
    }

    #[test]
    fn real_change_is_reported_once() {
        let mut d = Debouncer::new(2);
        d.push(st(false, 0));
        d.push(st(false, 0));
        assert_eq!(d.push(st(true, 0x10)), None);
        assert_eq!(d.push(st(true, 0x10)), Some(st(true, 0x10)));
        assert_eq!(d.push(st(true, 0x10)), None);
    }

    #[test]
    fn debounce_of_one_reports_immediately() {
        let mut d = Debouncer::new(1);
        assert_eq!(d.push(st(true, 0x10)), Some(st(true, 0x10)));
    }

    #[test]
    fn unreadable_adapter_is_reported() {
        let mut d = Debouncer::new(2);
        d.push(st(true, 0x10));
        d.push(st(true, 0x10));
        d.push(HeadsetState::unreadable());
        assert_eq!(d.push(HeadsetState::unreadable()), Some(HeadsetState::unreadable()));
    }
}
