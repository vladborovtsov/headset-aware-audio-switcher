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

    /// The dongle with this USB vendor and product id.
    pub fn from_vid_pid(vid: u16, pid: u16) -> Option<DongleKind> {
        DongleKind::ALL.into_iter().find(|k| k.vid_pid() == (vid, pid))
    }

    /// USB vendor and product id.
    pub fn vid_pid(self) -> (u16, u16) {
        match self {
            DongleKind::PsLink => (0x054C, 0x0ECC),
            DongleKind::PsPulse => (0x054C, 0x0D5E),
        }
    }

    /// Default text (case-insensitive) that the dongle's Windows output device name contains. It is
    /// only a fallback for when the output cannot be traced to its USB ids (see
    /// [`DongleNames::classify`]); names differ between Windows versions, drivers and languages.
    /// `devices` lists the real names and `--adapter-name` / `--pulse-name` override it.
    pub fn default_audio_name(self) -> &'static str {
        match self {
            DongleKind::PsLink => "playstation link",
            DongleKind::PsPulse => "wireless stereo headset",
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

    /// The dongle an output device belongs to. The USB ids of the device behind the output, when they
    /// are known, decide: they do not change with the USB port, the Windows language or a "2-" name
    /// prefix Windows adds when the same dongle shows up on another port. Otherwise the output's
    /// name is matched against each dongle's name text (first match in [`DongleKind::ALL`] order).
    pub fn classify(&self, device_name: &str, usb: Option<(u16, u16)>) -> Option<DongleKind> {
        if let Some((vid, pid)) = usb {
            if let Some(kind) = DongleKind::from_vid_pid(vid, pid) {
                return Some(kind);
            }
        }
        let name = device_name.to_lowercase();
        DongleKind::ALL.into_iter().find(|k| {
            let pattern = self.get(*k).to_lowercase();
            !pattern.is_empty() && name.contains(&pattern)
        })
    }
}

/// Extract the USB vendor and product id from a Windows device path or id such as
/// `\\?\usb#vid_054c&pid_0d5e&mi_00#7&2a&0&0000#{...}`.
pub fn parse_usb_ids(path: &str) -> Option<(u16, u16)> {
    let p = path.to_lowercase();
    let hex4 = |key: &str| {
        let i = p.find(key)? + key.len();
        u16::from_str_radix(p.get(i..i + 4)?, 16).ok()
    };
    Some((hex4("vid_")?, hex4("pid_")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_names_are_matched_per_dongle() {
        let n = DongleNames::default();
        assert_eq!(n.classify("Speakers (PlayStation Link Adapter)", None), Some(DongleKind::PsLink));
        // As Windows names the PULSE dongle's output (seen on a real machine), also with the
        // "2-" prefix it gets on another USB port.
        assert_eq!(n.classify("Speakers (Wireless Stereo Headset)", None), Some(DongleKind::PsPulse));
        assert_eq!(n.classify("Speakers (2- Wireless Stereo Headset)", None), Some(DongleKind::PsPulse));
        assert_eq!(n.classify("LG TV (NVIDIA High Definition Audio)", None), None);
    }

    #[test]
    fn usb_ids_decide_before_the_name() {
        let n = DongleNames::default();
        assert_eq!(n.classify("Some other name", Some((0x054C, 0x0D5E))), Some(DongleKind::PsPulse));
        assert_eq!(n.classify("Speakers (PlayStation Link Adapter)", Some((0x054C, 0x0D5E))), Some(DongleKind::PsPulse));
        // Ids of something else: the name fallback still applies.
        assert_eq!(n.classify("Speakers (PlayStation Link Adapter)", Some((0x1234, 0x5678))), Some(DongleKind::PsLink));
        assert_eq!(n.classify("Realtek Speakers", Some((0x10EC, 0x0899))), None);
    }

    #[test]
    fn usb_ids_are_read_from_windows_paths() {
        assert_eq!(parse_usb_ids(r"\\?\usb#vid_054c&pid_0d5e&mi_00#7&2a1b&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global"), Some((0x054C, 0x0D5E)));
        assert_eq!(parse_usb_ids(r"USB\VID_054C&PID_0ECC\5&1&0&2"), Some((0x054C, 0x0ECC)));
        assert_eq!(parse_usb_ids(r"\\?\hdaudio#func_01&ven_10ec#4&1"), None);
        assert_eq!(parse_usb_ids("vid_05"), None);
        assert_eq!(parse_usb_ids(""), None);
    }

    #[test]
    fn an_empty_pattern_matches_nothing() {
        let n = DongleNames { ps_link: String::new(), ps_pulse: "wireless stereo headset".into() };
        assert_eq!(n.classify("Speakers (PlayStation Link)", None), None);
        assert_eq!(n.classify("anything", None), None);
    }

    #[test]
    fn the_first_matching_dongle_wins() {
        let n = DongleNames { ps_link: "headset".into(), ps_pulse: "wireless headset".into() };
        assert_eq!(n.classify("Wireless Headset", None), Some(DongleKind::PsLink));
    }

    #[test]
    fn ids_are_distinct_and_round_trip() {
        assert_ne!(DongleKind::PsLink.vid_pid(), DongleKind::PsPulse.vid_pid());
        for k in DongleKind::ALL {
            let (v, p) = k.vid_pid();
            assert_eq!(DongleKind::from_vid_pid(v, p), Some(k));
        }
        assert_eq!(DongleKind::from_vid_pid(1, 2), None);
    }
}
