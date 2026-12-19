//! Command-line arguments of the GUI exe.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Start hidden in the tray (what the Startup shortcut uses).
    pub minimized: bool,
    /// Output device whose name contains this text is the adapter.
    pub adapter_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    Run(Args),
    Version,
    Help,
    Error(String),
}

pub const HELP: &str = "\
headset-aware-audio-switcher-gui - tray app: default output = PlayStation Link adapter only while a headset is connected

USAGE:
    headset-aware-audio-switcher-gui [OPTIONS]

OPTIONS:
    --minimized             Start hidden in the tray.
    --adapter-name <text>   Output device whose name contains this text (case-insensitive)
                            is treated as the adapter.  [default: playstation link]
    -V, --version           Print the version.
    -h, --help              Show this text.

The command-line tool (headset-aware-audio-switcher) does the same job without a window.
";

pub fn parse(args: impl IntoIterator<Item = String>) -> Parsed {
    let mut out = Args { minimized: false, adapter_name: "playstation link".into() };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--minimized" => out.minimized = true,
            "--adapter-name" => match it.next() {
                Some(v) => out.adapter_name = v,
                None => return Parsed::Error("--adapter-name needs a value".into()),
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
        assert_eq!(p(&[]), Parsed::Run(Args { minimized: false, adapter_name: "playstation link".into() }));
        assert_eq!(p(&["--minimized", "--adapter-name", "pdp"]), Parsed::Run(Args { minimized: true, adapter_name: "pdp".into() }));
    }

    #[test]
    fn version_help_and_errors() {
        assert_eq!(p(&["--version"]), Parsed::Version);
        assert_eq!(p(&["-V"]), Parsed::Version);
        assert_eq!(p(&["-h"]), Parsed::Help);
        assert!(matches!(p(&["--adapter-name"]), Parsed::Error(_)));
        assert!(matches!(p(&["--bogus"]), Parsed::Error(e) if e.contains("--bogus")));
    }
}
