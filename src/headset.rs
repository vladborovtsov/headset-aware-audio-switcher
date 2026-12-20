//! The PlayStation Link adapter: decoding its feature reports into a headset state.
//!
//! See `docs/OBSERVATIONS.md` for how these values were found.

use std::fmt;
use std::io;

pub const VID: u16 = 0x054C;
pub const PID: u16 = 0x0ECC;

/// Feature report holding the link state.
pub const REPORT_STATE: u8 = 0x82;
/// Feature report holding the connected headset's name (NUL-terminated ASCII).
pub const REPORT_NAME: u8 = 0xA0;

/// Anything that can read a HID feature report. `buf[0]` of the result is the report id.
pub trait FeatureSource {
    fn get_feature(&mut self, report_id: u8) -> io::Result<Vec<u8>>;
}

/// What a dongle says about the headset behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadsetState {
    /// True while a headset link is up.
    pub connected: bool,
    /// Headset name when the dongle tells it; empty when none is known.
    pub name: String,
    /// The raw values the decision was based on, kept for logging.
    pub detail: String,
    /// False when the dongle could not be read at all (unplugged, no access).
    pub readable: bool,
    /// False while the dongle is readable but has not said anything yet. Dongles that only
    /// report changes (see `pulse.rs`) are in this state after start-up; `connected` is false.
    pub known: bool,
}

impl HeadsetState {
    /// State used when the dongle cannot be read.
    pub fn unreadable() -> Self {
        Self { connected: false, name: String::new(), detail: String::new(), readable: false, known: false }
    }

    /// A dongle that can be read but has not reported a state yet.
    pub fn waiting() -> Self {
        Self { connected: false, name: String::new(), detail: String::new(), readable: true, known: false }
    }

    /// Decode raw reports. `state` is report `0x82` (report id first), `name` is `0xA0`.
    pub fn decode(state: &[u8], name: &[u8]) -> Self {
        let b1 = state.get(1).copied().unwrap_or(0);
        let b2 = state.get(2).copied().unwrap_or(0);
        let connected = b1 == 0x01 && (b2 & 0x10) != 0;
        // Skip the report id, stop at the first NUL.
        let raw = name.get(1..).unwrap_or(&[]);
        let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
        let name = String::from_utf8_lossy(&raw[..end]).trim().to_string();
        Self { connected, name, detail: format!("0x82 = {b1:02x} {b2:02x}"), readable: true, known: true }
    }
}

impl fmt::Display for HeadsetState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.readable {
            return write!(f, "dongle not readable");
        }
        if !self.known {
            return write!(f, "waiting for the first report");
        }
        let label = if self.connected { "CONNECTED" } else { "disconnected" };
        write!(f, "{label}")?;
        if !self.name.is_empty() {
            write!(f, " name={:?}", self.name)?;
        }
        if !self.detail.is_empty() {
            write!(f, " ({})", self.detail)?;
        }
        Ok(())
    }
}

/// Read the state once. A failure to read `0x82` is an error; a missing name is not.
pub fn read_state(src: &mut dyn FeatureSource) -> io::Result<HeadsetState> {
    let state = src.get_feature(REPORT_STATE)?;
    let name = src.get_feature(REPORT_NAME).unwrap_or_default();
    Ok(HeadsetState::decode(&state, &name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: u8, rest: &[u8]) -> Vec<u8> {
        let mut v = vec![id];
        v.extend_from_slice(rest);
        v.resize(34, 0);
        v
    }

    fn name_report(name: &str) -> Vec<u8> {
        let mut v = vec![REPORT_NAME];
        v.extend_from_slice(name.as_bytes());
        v.resize(63, 0);
        v
    }

    #[test]
    fn nothing_connected() {
        let s = HeadsetState::decode(&report(0x82, &[0x00, 0x00, 0x0f]), &name_report(""));
        assert!(!s.connected);
        assert_eq!(s.name, "");
    }

    #[test]
    fn one_device_connected() {
        let s = HeadsetState::decode(&report(0x82, &[0x01, 0x10, 0x0f]), &name_report("PULSE Elite"));
        assert!(s.connected);
        assert_eq!(s.name, "PULSE Elite");
    }

    #[test]
    fn connected_with_both_link_bits() {
        // 0x30 was seen with both Explore ears and also with the Elite; still just "connected".
        let s = HeadsetState::decode(&report(0x82, &[0x01, 0x30, 0x0f]), &name_report("PULSE Explore"));
        assert!(s.connected);
    }

    #[test]
    fn just_dropped_is_not_connected() {
        // Observed right after power-off: byte 1 still 01, link bit cleared, name still cached.
        let s = HeadsetState::decode(&report(0x82, &[0x01, 0x20, 0x0f]), &name_report("PULSE Explore"));
        assert!(!s.connected);
        assert_eq!(s.name, "PULSE Explore");
    }

    #[test]
    fn name_before_flags_is_not_connected() {
        // The name shows up ~270 ms before 0x82 flips.
        let s = HeadsetState::decode(&report(0x82, &[0x00, 0x00, 0x0f]), &name_report("PULSE Elite"));
        assert!(!s.connected);
    }

    #[test]
    fn short_or_empty_reports_do_not_panic() {
        let s = HeadsetState::decode(&[], &[]);
        assert!(!s.connected);
        let s = HeadsetState::decode(&[0x82], &[0xA0]);
        assert!(!s.connected);
        assert_eq!(s.name, "");
    }

    struct Fake(Vec<(u8, io::Result<Vec<u8>>)>);
    impl FeatureSource for Fake {
        fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
            let i = self.0.iter().position(|(k, _)| *k == id).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            std::mem::replace(&mut self.0[i].1, Err(io::Error::from(io::ErrorKind::NotFound)))
        }
    }

    #[test]
    fn read_state_tolerates_missing_name() {
        let mut f = Fake(vec![(0x82, Ok(report(0x82, &[0x01, 0x10])))]);
        let s = read_state(&mut f).unwrap();
        assert!(s.connected);
        assert_eq!(s.name, "");
    }

    #[test]
    fn read_state_fails_without_state_report() {
        let mut f = Fake(vec![]);
        assert!(read_state(&mut f).is_err());
    }
}
