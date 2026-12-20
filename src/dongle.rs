//! The kinds of headset dongle the program knows about.
//!
//! Several dongles can be plugged in at once. Each one is watched on its own (how depends on the
//! device, see `headset.rs` and `pulse.rs`) and each owns at most one audio output. The switcher
//! follows the rule "the headset that connected last wins" (see `switcher.rs`).

use std::fmt;

/// One supported dongle. Adding a dongle means adding a variant here and a detector for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DongleKind {
    /// PlayStation Link adapter (USB `054c:0ecc`). Detected by polling HID feature reports.
    PsLink,
    /// Older PULSE wireless headset dongle (USB `054c:0d5e`). It pushes HID input reports when
    /// something changes and has to be listened to.
    PsPulse,
}

impl DongleKind {
    pub const ALL: [DongleKind; 2] = [DongleKind::PsLink, DongleKind::PsPulse];

    /// Short name for logs and the user interface.
    pub fn label(self) -> &'static str {
        match self {
            DongleKind::PsLink => "PlayStation Link adapter",
            DongleKind::PsPulse => "PULSE wireless dongle",
        }
    }

    /// USB vendor and product id.
    pub fn vid_pid(self) -> (u16, u16) {
        match self {
            DongleKind::PsLink => (0x054C, 0x0ECC),
            DongleKind::PsPulse => (0x054C, 0x0D5E),
        }
    }

    /// Default text (case-insensitive) that the dongle's Windows output device name contains. It
    /// comes from the USB product string, so it can differ between Windows versions and drivers;
    /// `devices` lists the real names and `--adapter-name` / `--pulse-name` override it.
    pub fn default_audio_name(self) -> &'static str {
        match self {
            DongleKind::PsLink => "playstation link",
            DongleKind::PsPulse => "wireless headset",
        }
    }
}

impl fmt::Display for DongleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// The text each dongle's output device name is matched against (case-insensitive substring).
/// An empty text matches nothing: that dongle then never gets an output of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DongleNames {
    pub ps_link: String,
    pub ps_pulse: String,
}

impl Default for DongleNames {
    fn default() -> Self {
        Self {
            ps_link: DongleKind::PsLink.default_audio_name().into(),
            ps_pulse: DongleKind::PsPulse.default_audio_name().into(),
        }
    }
}

impl DongleNames {
    pub fn get(&self, kind: DongleKind) -> &str {
        match kind {
            DongleKind::PsLink => &self.ps_link,
            DongleKind::PsPulse => &self.ps_pulse,
        }
    }

    /// The dongle whose name pattern matches an output device name. Dongles are tried in the order
    /// of [`DongleKind::ALL`]; the first match wins.
    pub fn classify(&self, device_name: &str) -> Option<DongleKind> {
        let name = device_name.to_lowercase();
        DongleKind::ALL.into_iter().find(|k| {
            let pattern = self.get(*k).to_lowercase();
            !pattern.is_empty() && name.contains(&pattern)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_names_are_matched_per_dongle() {
        let n = DongleNames::default();
        assert_eq!(n.classify("Speakers (PlayStation Link)"), Some(DongleKind::PsLink));
        assert_eq!(n.classify("Headset Earphone (Wireless Headset)"), Some(DongleKind::PsPulse));
        assert_eq!(n.classify("LG TV (NVIDIA High Definition Audio)"), None);
    }

    #[test]
    fn an_empty_pattern_matches_nothing() {
        let n = DongleNames { ps_link: String::new(), ps_pulse: "wireless headset".into() };
        assert_eq!(n.classify("Speakers (PlayStation Link)"), None);
        assert_eq!(n.classify("anything"), None);
    }

    #[test]
    fn the_first_matching_dongle_wins() {
        let n = DongleNames { ps_link: "headset".into(), ps_pulse: "wireless headset".into() };
        assert_eq!(n.classify("Wireless Headset"), Some(DongleKind::PsLink));
    }

    #[test]
    fn ids_are_distinct() {
        assert_ne!(DongleKind::PsLink.vid_pid(), DongleKind::PsPulse.vid_pid());
    }
}
