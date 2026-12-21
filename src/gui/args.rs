//! Command-line arguments of the GUI exe.

use headset_aware_audio_switcher::dongle::DongleNames;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Start hidden in the tray (what the Startup shortcut uses).
    pub minimized: bool,
    /// Output device whose name contains this text belongs to the PlayStation Link adapter.
    pub adapter_name: String,
    /// Output device whose name contains this text belongs to the PULSE dongle.
    pub pulse_name: String,
    /// Output device whose name contains this text belongs to the PDP guitar for PS4 / PS5.
    pub pdp_ps4_name: String,
    pub pdp_ps5_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    Run(Args),
    Version,
    Help,
    Error(String),
}

pub const HELP: &str = "\
headset-aware-audio-switcher-gui - tray app: default output = a headset dongle only while a headset is connected to it

USAGE:
    headset-aware-audio-switcher-gui [OPTIONS]

OPTIONS:
    --minimized             Start hidden in the tray (also the \"Start minimized to tray\" option).
    --adapter-name <text>   Output device whose name contains this text (case-insensitive)
                            belongs to the PlayStation Link adapter.  [default: playstation link]
    --pulse-name <text>     Same for the older PULSE wireless dongle.  [default: wireless stereo headset]
    --pdp-ps4-name <text>   Same for the PDP RiffMaster guitar for PS4.  [default: guitar for ps4]
    --pdp-ps5-name <text>   Same for the PDP RiffMaster guitar for PS5.  [default: guitar for ps5]
    -V, --version           Print the version.
    -h, --help              Show this text.

The command-line tool (headset-aware-audio-switcher) does the same job without a window.
";

pub fn parse(args: impl IntoIterator<Item = String>) -> Parsed {
    let d = DongleNames::default();
    let mut out = Args { minimized: false, adapter_name: d.ps_link, pulse_name: d.ps_pulse, pdp_ps4_name: d.pdp_ps4, pdp_ps5_name: d.pdp_ps5 };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--minimized" => out.minimized = true,
            "--adapter-name" => match it.next() {
                Some(v) => out.adapter_name = v,
                None => return Parsed::Error("--adapter-name needs a value".into()),
            },
            "--pulse-name" => match it.next() {
                Some(v) => out.pulse_name = v,
                None => return Parsed::Error("--pulse-name needs a value".into()),
            },
            "--pdp-ps4-name" => match it.next() {
                Some(v) => out.pdp_ps4_name = v,
                None => return Parsed::Error("--pdp-ps4-name needs a value".into()),
            },
            "--pdp-ps5-name" => match it.next() {
                Some(v) => out.pdp_ps5_name = v,
                None => return Parsed::Error("--pdp-ps5-name needs a value".into()),
            },
            "-V" | "--version" => return Parsed::Version,
            "-h" | "--help" => return Parsed::Help,
            other => return Parsed::Error(format!("unknown option {other}")),
        }
    }
    Parsed::Run(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Parsed {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults_and_options() {
        assert_eq!(p(&[]), Parsed::Run(Args { minimized: false, adapter_name: "playstation link".into(), pulse_name: "wireless stereo headset".into(), pdp_ps4_name: "guitar for ps4".into(), pdp_ps5_name: "guitar for ps5".into() }));
        assert_eq!(
            p(&["--minimized", "--adapter-name", "link", "--pulse-name", "pulse", "--pdp-ps4-name", "g4", "--pdp-ps5-name", "g5"]),
            Parsed::Run(Args { minimized: true, adapter_name: "link".into(), pulse_name: "pulse".into(), pdp_ps4_name: "g4".into(), pdp_ps5_name: "g5".into() })
        );
    }

    #[test]
    fn version_help_and_errors() {
        assert_eq!(p(&["--version"]), Parsed::Version);
        assert_eq!(p(&["-V"]), Parsed::Version);
        assert_eq!(p(&["-h"]), Parsed::Help);
        assert!(matches!(p(&["--adapter-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--pulse-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--pdp-ps4-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--pdp-ps5-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--bogus"]), Parsed::Error(e) if e.contains("--bogus")));
    }
}
