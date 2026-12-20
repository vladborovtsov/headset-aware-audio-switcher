//! The PDP RiffMaster guitar dongles (USB `0e6f:024a` for PS4, `0e6f:0249` for PS5).
//!
//! The dongle only appears on USB while the guitar is on. It then streams the guitar's gamepad
//! input report (`0x01`, 64 bytes, about 34 per second even when nothing is touched). Byte 30 of
//! that report shows whether something is plugged into the guitar's headphone jack: `0x00` when
//! nothing is, `0x60` with a headset (the PS5 model idles at `0x08` and reads `0x68`; same bits). The state is therefore always known as soon as the dongle
//! is there, so (unlike the PULSE dongle) nothing has to be waited for.
//! See `docs/OBSERVATIONS-pdp-riffmaster-guitar.md` for how this was found.

use crate::headset::HeadsetState;
use crate::input::Decoder;
use std::time::Instant;

/// The gamepad input report.
pub const REPORT_ID: u8 = 0x01;
/// Index of the status byte in the report (report id included as byte 0).
pub const STATUS_BYTE: usize = 30;
/// Bits of the status byte set while something is plugged into the jack. Both bits were set for a
/// headset with and for one without a microphone; any of them counts.
pub const PLUGGED_MASK: u8 = 0x60;
/// Reports are 64 bytes long; anything shorter than the status byte is not this report.
const MIN_LEN: usize = STATUS_BYTE + 1;

/// True while the report says a headset is plugged into the guitar. `None` for anything that is
/// not a complete gamepad report.
pub fn plugged(raw: &[u8]) -> Option<bool> {
    if raw.len() < MIN_LEN || raw[0] != REPORT_ID {
        return None;
    }
    Some(raw[STATUS_BYTE] & PLUGGED_MASK != 0)
}

/// Reports a change only after the same value was seen `need` reports in a row (about 30 ms each),
/// so contact bounce when a plug goes in does not flip the output.
pub struct Tracker {
    need: u32,
    candidate: Option<bool>,
    count: u32,
    emitted: Option<bool>,
}

/// Identical reports needed in a row: about 120 ms at the observed report rate.
pub const DEFAULT_DEBOUNCE: u32 = 4;

impl Tracker {
    pub fn new(need: u32) -> Self {
        Self { need: need.max(1), candidate: None, count: 0, emitted: None }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.need);
    }

    pub fn on_report(&mut self, raw: &[u8]) -> Option<HeadsetState> {
        let plugged = plugged(raw)?;
        if self.candidate == Some(plugged) {
            self.count += 1;
        } else {
            self.candidate = Some(plugged);
            self.count = 1;
        }
        if self.count >= self.need && self.emitted != Some(plugged) {
            self.emitted = Some(plugged);
            let detail = format!("0x01 b{STATUS_BYTE}={:02x}", raw[STATUS_BYTE]);
            return Some(HeadsetState { connected: plugged, name: String::new(), detail, readable: true, known: true });
        }
        None
    }
}

/// [`Tracker`] as an [`Decoder`], for the generic listen loop.
pub struct PdpDecoder {
    tracker: Tracker,
}

impl PdpDecoder {
    pub fn new(debounce: u32) -> Self {
        Self { tracker: Tracker::new(debounce) }
    }
}

impl Decoder for PdpDecoder {
    fn on_report(&mut self, raw: &[u8], _now: Instant) -> Option<HeadsetState> {
        self.tracker.on_report(raw)
    }
    fn reset(&mut self) {
        self.tracker.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64-byte gamepad report with the given status byte; the rest is what an idle guitar sent.
    fn report(status: u8) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = REPORT_ID;
        r[1] = 0x80; // sticks centred
        r[5] = 0x0f; // hat released
        r[STATUS_BYTE] = status;
        r
    }

    #[test]
    fn the_status_byte_tells_whether_a_headset_is_plugged_in() {
        // Values from research/captures/pdp_riffmaster_guitar.log (two plug/unplug rounds).
        assert_eq!(plugged(&report(0x00)), Some(false));
        assert_eq!(plugged(&report(0x60)), Some(true));
        assert_eq!(plugged(&report(0x20)), Some(true), "either bit counts");
        assert_eq!(plugged(&report(0x01)), Some(false), "other bits do not count");
    }

    #[test]
    fn the_ps5_guitar_uses_the_same_bits_on_top_of_a_different_idle_value() {
        // research/captures/pdp_riffmaster_ps5_guitar.log: byte 30 goes 08 -> 68 -> 08.
        assert_eq!(plugged(&report(0x08)), Some(false));
        assert_eq!(plugged(&report(0x68)), Some(true));
    }

    #[test]
    fn other_or_short_reports_are_ignored() {
        assert_eq!(plugged(&[]), None);
        assert_eq!(plugged(&report(0x60)[..30]), None);
        let mut other = report(0x60);
        other[0] = 0x05;
        assert_eq!(plugged(&other), None);
    }

    #[test]
    fn the_first_decision_comes_after_the_debounce_count() {
        let mut t = Tracker::new(3);
        assert_eq!(t.on_report(&report(0x00)), None);
        assert_eq!(t.on_report(&report(0x00)), None);
        let s = t.on_report(&report(0x00)).unwrap();
        assert!(s.known && s.readable && !s.connected);
        assert_eq!(t.on_report(&report(0x00)), None, "reported once");
    }

    #[test]
    fn plugging_and_unplugging_are_reported_once_each() {
        let mut t = Tracker::new(2);
        t.on_report(&report(0x00));
        t.on_report(&report(0x00));
        t.on_report(&report(0x60));
        let plug = t.on_report(&report(0x60)).unwrap();
        assert!(plug.connected);
        assert!(plug.detail.contains("60"));
        assert_eq!(t.on_report(&report(0x60)), None);
        t.on_report(&report(0x00));
        let unplug = t.on_report(&report(0x00)).unwrap();
        assert!(!unplug.connected);
    }

    #[test]
    fn contact_bounce_is_ignored() {
        let mut t = Tracker::new(3);
        for _ in 0..3 {
            t.on_report(&report(0x00));
        }
        for status in [0x60, 0x00, 0x60, 0x00, 0x60] {
            assert_eq!(t.on_report(&report(status)), None);
        }
        // Settles as plugged.
        t.on_report(&report(0x60));
        assert!(t.on_report(&report(0x60)).unwrap().connected);
    }

    #[test]
    fn other_reports_between_samples_do_not_break_the_count() {
        let mut t = Tracker::new(2);
        t.on_report(&report(0x00));
        let mut other = report(0x60);
        other[0] = 0xE0;
        assert_eq!(t.on_report(&other), None);
        assert!(t.on_report(&report(0x00)).is_some());
    }

    #[test]
    fn a_reset_forgets_the_old_state() {
        let mut t = Tracker::new(1);
        assert!(t.on_report(&report(0x60)).unwrap().connected);
        t.reset();
        assert!(t.on_report(&report(0x60)).is_some(), "reported again after the dongle came back");
    }
}
