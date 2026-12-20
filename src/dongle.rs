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
    /// PDP RiffMaster guitar for PS4 (USB `0e6f:024a`). It only shows up on USB while the guitar is
    /// on, and streams gamepad input reports; a status byte says whether a headset is plugged
    /// into the guitar's jack.
    PdpGuitarPs4,
    /// PDP RiffMaster guitar for PS5 (USB `0e6f:0249`): the same idea, a different model.
    PdpGuitarPs5,
}

impl DongleKind {
    pub const ALL: [DongleKind; 4] =
        [DongleKind::PsLink, DongleKind::PsPulse, DongleKind::PdpGuitarPs4, DongleKind::PdpGuitarPs5];

    /// Short name for logs and the user interface.
    pub fn label(self) -> &'static str {
        match self {
            DongleKind::PsLink => "PlayStation Link adapter",
            DongleKind::PsPulse => "PULSE wireless dongle",
            DongleKind::PdpGuitarPs4 => "PDP RiffMaster guitar (PS4)",
            DongleKind::PdpGuitarPs5 => "PDP RiffMaster guitar (PS5)",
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
            DongleKind::PdpGuitarPs4 => (0x0E6F, 0x024A),
            DongleKind::PdpGuitarPs5 => (0x0E6F, 0x0249),
        }
    }

    /// The HID collection to listen to for dongles that push input reports: usage page and, if
    /// needed, usage. Windows exposes every top-level collection as its own device, so this picks
    /// the one that carries the report. `None` for a dongle that is polled instead.
    pub fn input_collection(self) -> Option<(u16, Option<u16>)> {
        match self {
            DongleKind::PsLink => None,
            DongleKind::PsPulse => Some((0xFF01, None)),
            // The only collection on the usage page 0x01 is the gamepad one that carries the report.
            DongleKind::PdpGuitarPs4 | DongleKind::PdpGuitarPs5 => Some((0x0001, None)),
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
            DongleKind::PdpGuitarPs4 => "guitar for ps4",
            DongleKind::PdpGuitarPs5 => "guitar for ps5",
        }
    }
}

impl fmt::Display for DongleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One physical dongle: its model plus which USB device it is. Two dongles of the same model (say
/// two PDP guitars in PS4 mode) differ only in `unit`.
///
/// `unit` is a key that the HID side and the audio side can both work out, so that a dongle's
/// headset state can be matched with its own output: the composite USB device they both belong to
/// (on Windows its instance id, e.g. `USB\VID_0E6F&PID_024A\<serial>`). Empty when it is not known
/// (and for dongles that exist once, like the PlayStation Link adapter); an empty unit matches any
/// output of the model, which is the behaviour for one dongle per model.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DongleId {
    pub kind: DongleKind,
    pub unit: String,
}

impl DongleId {
    /// The dongle of this model whose unit is not known (or that exists only once).
    pub fn of(kind: DongleKind) -> Self {
        Self { kind, unit: String::new() }
    }

    pub fn new(kind: DongleKind, unit: impl Into<String>) -> Self {
        Self { kind, unit: unit.into() }
    }
}

/// The short tail of a unit key, to compare the two sides in diagnostics without printing a serial
/// number in full.
pub fn unit_tag(key: &str) -> String {
    let n = key.chars().count();
    if n > 6 {
        format!("…{}", key.chars().skip(n - 6).collect::<String>())
    } else {
        key.to_string()
    }
}

/// The Windows device instance id (`USB\VID_054C&PID_0D5E&MI_00\7&2A&0&0000`) that a device
/// interface path (`\\?\usb#vid_054c&pid_0d5e&mi_00#7&2a&0&0000#{guid}\global`, possibly with a
/// `{2}.` prefix as audio topologies give it) stands for. An instance id is returned as it is.
/// Upper case, since Windows compares them without regard to case.
pub fn instance_id(path: &str) -> Option<String> {
    let p = path.trim();
    if let Some(i) = p.find(r"\\?\") {
        let rest = &p[i + 4..];
        let rest = rest.split("#{").next().unwrap_or(rest);
        let id = rest.replace('#', "\\");
        return id.contains('\\').then(|| id.to_uppercase());
    }
    (p.contains('\\') && !p.contains('#')).then(|| p.to_uppercase())
}

/// True for the instance id of a whole USB device (as opposed to one of the interfaces `&MI_xx` of
/// a composite device): the parent that the audio and HID interfaces of one dongle share.
pub fn is_composite_usb_id(id: &str) -> bool {
    let id = id.to_uppercase();
    id.starts_with("USB\\VID_") && !id.contains("&MI_")
}

/// The text each dongle's output device name is matched against (case-insensitive substring).
/// An empty text matches nothing: that dongle then never gets an output of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DongleNames {
    pub ps_link: String,
    pub ps_pulse: String,
    pub pdp_ps4: String,
    pub pdp_ps5: String,
}

impl Default for DongleNames {
    fn default() -> Self {
        Self {
            ps_link: DongleKind::PsLink.default_audio_name().into(),
            ps_pulse: DongleKind::PsPulse.default_audio_name().into(),
            pdp_ps4: DongleKind::PdpGuitarPs4.default_audio_name().into(),
            pdp_ps5: DongleKind::PdpGuitarPs5.default_audio_name().into(),
        }
    }
}

impl DongleNames {
    pub fn get(&self, kind: DongleKind) -> &str {
        match kind {
            DongleKind::PsLink => &self.ps_link,
            DongleKind::PsPulse => &self.ps_pulse,
            DongleKind::PdpGuitarPs4 => &self.pdp_ps4,
            DongleKind::PdpGuitarPs5 => &self.pdp_ps5,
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
        assert_eq!(n.classify("Headset Earphone (PDP RiffMaster Guitar for PS4)", None), Some(DongleKind::PdpGuitarPs4));
        assert_eq!(n.classify("Headset Earphone (2- PDP RiffMaster Guitar for PS5)", None), Some(DongleKind::PdpGuitarPs5));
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
        assert_eq!(n.classify("Speakers", Some((0x0E6F, 0x024A))), Some(DongleKind::PdpGuitarPs4));
        assert_eq!(n.classify("Speakers", Some((0x0E6F, 0x0249))), Some(DongleKind::PdpGuitarPs5));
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
    fn interface_paths_become_instance_ids() {
        assert_eq!(
            instance_id(r"\\?\usb#vid_0e6f&pid_024a&mi_00#7&2a1b&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global").as_deref(),
            Some(r"USB\VID_0E6F&PID_024A&MI_00\7&2A1B&0&0000")
        );
        // How an audio topology names the device behind a connector.
        assert_eq!(
            instance_id(r"{2}.\\?\usb#vid_054c&pid_0d5e&mi_00#6&20ff&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global").as_deref(),
            Some(r"USB\VID_054C&PID_0D5E&MI_00\6&20FF&0&0000")
        );
        assert_eq!(
            instance_id(r"\\?\hid#vid_0e6f&pid_024a&mi_03#8&2f1d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}").as_deref(),
            Some(r"HID\VID_0E6F&PID_024A&MI_03\8&2F1D&0&0000")
        );
        assert_eq!(instance_id(r"usb\vid_054c&pid_0ecc\5&1&0&2").as_deref(), Some(r"USB\VID_054C&PID_0ECC\5&1&0&2"));
        assert_eq!(instance_id("something else"), None);
        assert_eq!(instance_id(""), None);
    }

    #[test]
    fn only_a_whole_usb_device_is_a_composite_id() {
        assert!(is_composite_usb_id(r"USB\VID_0E6F&PID_024A\ABC123"));
        assert!(is_composite_usb_id(r"usb\vid_0e6f&pid_024a\abc123"));
        assert!(!is_composite_usb_id(r"USB\VID_0E6F&PID_024A&MI_00\7&2A1B&0&0000"));
        assert!(!is_composite_usb_id(r"HID\VID_0E6F&PID_024A&MI_03\8&2F1D&0&0000"));
    }

    #[test]
    fn unit_tags_hide_most_of_a_key() {
        assert_eq!(unit_tag("1-3.2"), "1-3.2");
        assert_eq!(unit_tag(r"USB\VID_0E6F&PID_024A\ABCDEF123456"), "…123456");
    }

    #[test]
    fn an_empty_pattern_matches_nothing() {
        let n = DongleNames { ps_link: String::new(), ps_pulse: "wireless stereo headset".into(), pdp_ps4: String::new(), pdp_ps5: String::new() };
        assert_eq!(n.classify("Speakers (PlayStation Link)", None), None);
        assert_eq!(n.classify("anything", None), None);
    }

    #[test]
    fn the_first_matching_dongle_wins() {
        let n = DongleNames { ps_link: "headset".into(), ps_pulse: "wireless headset".into(), pdp_ps4: String::new(), pdp_ps5: String::new() };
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

    #[test]
    fn polled_dongles_have_no_input_collection() {
        assert_eq!(DongleKind::PsLink.input_collection(), None);
        for k in [DongleKind::PsPulse, DongleKind::PdpGuitarPs4, DongleKind::PdpGuitarPs5] {
            assert!(k.input_collection().is_some());
        }
    }
}
