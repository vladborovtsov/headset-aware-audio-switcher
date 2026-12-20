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
    --minimized             Start hidden in the tray.
    --adapter-name <text>   Output device whose name contains this text (case-insensitive)
                            belongs to the PlayStation Link adapter.  [default: playstation link]
    --pulse-name <text>     Same for the older PULSE wireless dongle.  [default: wireless stereo headset]
    -V, --version           Print the version.
    -h, --help              Show this text.

The command-line tool (headset-aware-audio-switcher) does the same job without a window.
";

pub fn parse(args: impl IntoIterator<Item = String>) -> Parsed {
    let d = DongleNames::default();
    let mut out = Args { minimized: false, adapter_name: d.ps_link, pulse_name: d.ps_pulse };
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
        assert_eq!(p(&[]), Parsed::Run(Args { minimized: false, adapter_name: "playstation link".into(), pulse_name: "wireless stereo headset".into() }));
        assert_eq!(
            p(&["--minimized", "--adapter-name", "pdp", "--pulse-name", "pulse"]),
            Parsed::Run(Args { minimized: true, adapter_name: "pdp".into(), pulse_name: "pulse".into() })
        );
    }

    #[test]
    fn version_help_and_errors() {
        assert_eq!(p(&["--version"]), Parsed::Version);
        assert_eq!(p(&["-V"]), Parsed::Version);
        assert_eq!(p(&["-h"]), Parsed::Help);
        assert!(matches!(p(&["--adapter-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--pulse-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--bogus"]), Parsed::Error(e) if e.contains("--bogus")));
    }
}
