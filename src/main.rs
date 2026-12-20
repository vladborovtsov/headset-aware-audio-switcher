//! headset-aware-audio-switcher — make a headset dongle (PlayStation Link adapter, older PULSE
//! dongle) the default output only while a headset is actually connected to it, and go back to the
//! previous output when none is. With several dongles the headset that connected last wins.

use headset_aware_audio_switcher::detect::{self, DetectConfig};
use headset_aware_audio_switcher::dongle::{DongleKind, DongleNames};
use headset_aware_audio_switcher::engine::elapsed_secs;
use headset_aware_audio_switcher::headset::read_state;
use headset_aware_audio_switcher::poller::PollConfig;
use headset_aware_audio_switcher::pulse::PulseConfig;
use headset_aware_audio_switcher::pdp;
use headset_aware_audio_switcher::{open_hid, open_input_unit, update};
use std::fmt::Display;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

fn log(msg: &dyn Display) {
    println!("[{:8.1}s] {msg}", elapsed_secs());
}

const HELP: &str = "\
headset-aware-audio-switcher - default output = a headset dongle only while a headset is connected to it

USAGE:
    headset-aware-audio-switcher [COMMAND] [OPTIONS]

COMMANDS:
    run        Watch the headsets and switch the default output (Windows). This is the default.
               Supported: PlayStation Link adapter, older PULSE wireless dongle, PDP RiffMaster
               guitar dongles (PS4 and PS5 models). If several are plugged in, the headset that connected last gets
               the output.
    monitor    Only print headset state changes; never touches audio settings.
    status     Print each dongle's state once. Exit code 0 = a headset is connected, 1 = dongles
               found but none connected (or the PULSE dongle, whose state cannot be read, only
               reports changes: use 'monitor'), 2 = no dongle found. The PDP guitar dongle only
               exists while the guitar is on.
    devices    List active output devices and mark the default and each dongle's output (Windows).
    update     Check GitHub for a newer release and, after asking, install it (Windows).
               Releases are verified (SHA-256 + Ed25519 signature) before anything is replaced.
               With --check only report. Exit code 0 = up to date, 10 = update available.
    version    Print the version (also --version, -V).
    help       Show this text.

OPTIONS:
    --adapter-name <text>   Output device whose name contains this text (case-insensitive)
                            belongs to the PlayStation Link adapter.  [default: playstation link]
    --pulse-name <text>     Same for the older PULSE wireless dongle.  [default: wireless stereo headset]
    --pdp-ps4-name <text>   Same for the PDP RiffMaster guitar for PS4.  [default: guitar for ps4]
    --pdp-ps5-name <text>   Same for the PDP RiffMaster guitar for PS5.  [default: guitar for ps5]
    --interval-ms <n>       Poll interval of the PlayStation Link adapter.  [default: 250]
    --debounce <n>          Identical samples in a row needed to accept a change.  [default: 2]
    --pulse-grace-ms <n>    The PULSE dongle must report a lost link for this long before it
                            counts as a disconnect (short drops are ignored).  [default: 2000]
    --pdp-debounce <n>      Identical guitar reports (about 30 ms each) in a row needed to accept
                            a headset being plugged in or out.  [default: 4]
    --no-update-check       Do not look for new releases in the background while running.
                            By default 'run' asks GitHub about once a day and prints a notice;
                            it never installs anything by itself.
    --check                 With 'update': only report whether a newer version exists.
    -y, --yes               With 'update': install without asking.
";

struct Options {
    command: String,
    names: DongleNames,
    interval: Duration,
    debounce: u32,
    pulse_grace: Duration,
    pdp_debounce: u32,
    no_update_check: bool,
    check_only: bool,
    yes: bool,
}

fn parse_args() -> Result<Options, String> {
    let mut opts = Options {
        command: String::new(),
        names: DongleNames::default(),
        interval: Duration::from_millis(250),
        debounce: 2,
        pulse_grace: PulseConfig::default().down_grace,
        pdp_debounce: pdp::DEFAULT_DEBOUNCE,
        no_update_check: false,
        check_only: false,
        yes: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--adapter-name" => opts.names.ps_link = value("--adapter-name")?,
            "--pulse-name" => opts.names.ps_pulse = value("--pulse-name")?,
            "--pdp-ps4-name" => opts.names.pdp_ps4 = value("--pdp-ps4-name")?,
            "--pdp-ps5-name" => opts.names.pdp_ps5 = value("--pdp-ps5-name")?,
            "--pdp-debounce" => {
                opts.pdp_debounce = value("--pdp-debounce")?.parse().map_err(|_| "--pdp-debounce must be a number")?;
            }
            "--pulse-grace-ms" => {
                let ms: u64 = value("--pulse-grace-ms")?.parse().map_err(|_| "--pulse-grace-ms must be a number")?;
                opts.pulse_grace = Duration::from_millis(ms);
            }
            "--interval-ms" => {
                let ms: u64 = value("--interval-ms")?.parse().map_err(|_| "--interval-ms must be a number")?;
                opts.interval = Duration::from_millis(ms.max(20));
            }
            "--debounce" => {
                opts.debounce = value("--debounce")?.parse().map_err(|_| "--debounce must be a number")?;
            }
            "--no-update-check" => opts.no_update_check = true,
            "--check" => opts.check_only = true,
            "-y" | "--yes" => opts.yes = true,
            "-V" | "--version" => opts.command = "version".into(),
            "-h" | "--help" => opts.command = "help".into(),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s if opts.command.is_empty() => opts.command = s.to_string(),
            s => return Err(format!("unexpected argument {s}")),
        }
    }
    if opts.command.is_empty() {
        opts.command = "run".into();
    }
    Ok(opts)
}

fn main() -> ExitCode {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}\n\n{HELP}");
            return ExitCode::from(64);
        }
    };
    match opts.command.as_str() {
        "help" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        "version" => {
            println!("headset-aware-audio-switcher {}", update::VERSION);
            ExitCode::SUCCESS
        }
        "update" => update_cmd(&opts),
        "status" => status(),
        "monitor" => {
            monitor(&opts);
            ExitCode::SUCCESS
        }
        "devices" => devices(&opts),
        "run" => run(&opts),
        other => {
            eprintln!("error: unknown command {other}\n\n{HELP}");
            ExitCode::from(64)
        }
    }
}

fn status() -> ExitCode {
    let mut connected = false;
    let mut found = false;
    match open_hid().and_then(|mut src| read_state(src.as_mut())) {
        Ok(s) => {
            found = true;
            connected |= s.connected;
            println!("{}: {s}", DongleKind::PsLink.label());
        }
        Err(e) => println!("{}: not readable: {e}", DongleKind::PsLink.label()),
    }
    let pulse_units = headset_aware_audio_switcher::input_units(DongleKind::PsPulse);
    if pulse_units.is_empty() {
        println!("{}: not readable: not found", DongleKind::PsPulse.label());
    }
    for (i, unit) in pulse_units.iter().enumerate() {
        let label = unit_label(DongleKind::PsPulse, i, pulse_units.len(), unit);
        match open_input_unit(DongleKind::PsPulse, unit) {
            Ok(_) => {
                found = true;
                println!("{label}: plugged in. Its state cannot be read, it only reports changes; use 'monitor' to watch it.");
            }
            Err(e) => println!("{label}: not readable: {e}"),
        }
    }
    for kind in [DongleKind::PdpGuitarPs4, DongleKind::PdpGuitarPs5] {
        let units = headset_aware_audio_switcher::input_units(kind);
        if units.is_empty() {
            println!("{}: not readable: not found (it only exists while the guitar is on)", kind.label());
        }
        for (i, unit) in units.iter().enumerate() {
            let label = unit_label(kind, i, units.len(), unit);
            match pdp_headset_plugged(kind, unit) {
                Ok(plugged) => {
                    found = true;
                    connected |= plugged;
                    println!(
                        "{label}: {}",
                        if plugged { "CONNECTED (headset plugged into the guitar)" } else { "disconnected (no headset in the guitar)" }
                    );
                }
                Err(e) => println!("{label}: not readable: {e}"),
            }
        }
    }
    ExitCode::from(if connected {
        0
    } else if found {
        1
    } else {
        2
    })
}

/// Name of one of several dongles of the same model ("PDP RiffMaster guitar (PS4) #2").
fn unit_label(kind: DongleKind, index: usize, count: usize, unit: &str) -> String {
    let key = headset_aware_audio_switcher::unit_key(kind, unit).map(|k| headset_aware_audio_switcher::dongle::unit_tag(&k));
    let tag = key.map_or(String::new(), |k| format!(" [unit {k}]"));
    if count > 1 {
        format!("{} #{}{tag}", kind.label(), index + 1)
    } else {
        format!("{}{tag}", kind.label())
    }
}

/// Read a guitar dongle's report stream until one gamepad report has arrived.
fn pdp_headset_plugged(kind: DongleKind, unit: &str) -> std::io::Result<bool> {
    let mut src = open_input_unit(kind, unit)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if let Some(raw) = src.read(Duration::from_millis(250))? {
            if let Some(plugged) = pdp::plugged(&raw) {
                return Ok(plugged);
            }
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "no report arrived"))
}

fn detect_config(opts: &Options) -> DetectConfig {
    DetectConfig {
        poll: PollConfig { interval: opts.interval, debounce: opts.debounce },
        pulse: PulseConfig { down_grace: opts.pulse_grace },
        pdp_debounce: opts.pdp_debounce,
    }
}

fn monitor(opts: &Options) {
    let stop = Arc::new(AtomicBool::new(false));
    log(&format_args!("headset-aware-audio-switcher {}", update::VERSION));
    log(&"watching the dongles (Ctrl-C to stop)");
    let handles = detect::spawn(detect_config(opts), stop, Arc::new(|d| {
        if let detect::Detected::Headset(kind, s) = d {
            log(&format_args!("{}: {s}", kind.label()));
        }
    }));
    for h in handles {
        let _ = h.join();
    }
}

#[cfg(windows)]
fn devices(opts: &Options) -> ExitCode {
    use headset_aware_audio_switcher::audio_win::WinAudio;
    use headset_aware_audio_switcher::switcher::AudioBackend;
    let audio = match WinAudio::new(opts.names.clone()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: cannot open the Windows audio services: {e}");
            return ExitCode::FAILURE;
        }
    };
    let default = audio.default_render().map(|d| d.id);
    for d in audio.list() {
        let mut tags = Vec::new();
        if Some(&d.id) == default.as_ref() {
            tags.push("default");
        }
        if let Some(kind) = d.dongle {
            tags.push(kind.label());
        }
        let mut usb = audio.usb_ids_of(&d.id).map_or("no USB ids".to_string(), |(v, p)| format!("USB {v:04x}:{p:04x}"));
        if let Some(unit) = &d.unit {
            usb.push_str(&format!(", unit {}", headset_aware_audio_switcher::dongle::unit_tag(unit)));
        }
        println!("{}  {}\n    {} ({usb})", if tags.is_empty() { "-".to_string() } else { tags.join(", ") }, d.name, d.id);
    }
    ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn devices(_: &Options) -> ExitCode {
    eprintln!("error: 'devices' is only available on Windows");
    ExitCode::FAILURE
}

#[cfg(windows)]
fn run(opts: &Options) -> ExitCode {
    use headset_aware_audio_switcher::engine::{self, EngineConfig};
    use headset_aware_audio_switcher::single_instance::InstanceLock;
    use std::sync::Arc;

    log(&format_args!("headset-aware-audio-switcher {}", update::VERSION));
    if let Ok(exe) = std::env::current_exe() {
        update::remove_leftovers(&exe); // left over from an earlier update
    }
    // Two watchers would fight over the default output.
    let _lock = match InstanceLock::acquire() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("error: headset-aware-audio-switcher is already running (in another console or as the GUI). Close it first.");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let cfg = EngineConfig { names: opts.names.clone(), detect: detect_config(opts) };
    let handle = match engine::start(cfg, Arc::new(|line| println!("{line}")), Arc::new(|| {})) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if !opts.no_update_check {
        spawn_update_check();
    }
    log(&"running (Ctrl-C to stop)");
    handle.join();
    ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn run(opts: &Options) -> ExitCode {
    eprintln!("note: switching audio is only implemented for Windows; running 'monitor' instead");
    monitor(opts);
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// Updates
// ---------------------------------------------------------------------------------------------

/// Look for a new release now and then, and print a notice. Never installs anything.
#[cfg(windows)]
fn spawn_update_check() {
    use headset_aware_audio_switcher::update_task::{self, UpdateEvent};
    update_task::spawn_background_check(|event| match event {
        UpdateEvent::Available(latest) => {
            if let Some(current) = update::Version::current() {
                log(&update::notice(&current, &latest));
            }
        }
        UpdateEvent::CheckFailed(e) => log(&format_args!("could not check for updates: {e}")),
        UpdateEvent::Disabled(e) => log(&format_args!("update check disabled: {e}")),
    });
}

#[cfg(windows)]
fn confirm(question: &str) -> bool {
    use std::io::Write;
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok() && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(windows)]
fn update_cmd(opts: &Options) -> ExitCode {
    use headset_aware_audio_switcher::http_win::UreqHttp;
    use headset_aware_audio_switcher::update_task;

    let Some(current) = update::Version::current() else {
        eprintln!("error: this build has an unreadable version ({})", update::VERSION);
        return ExitCode::FAILURE;
    };
    let http = match UreqHttp::new() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let release = match update::latest(&http) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: could not check for updates: {e}");
            return ExitCode::from(2);
        }
    };
    update::CheckState { checked_at: update::now_secs(), latest: Some(release.version) }.save(&update_task::state_path());

    if release.version <= current {
        println!("already up to date ({current})");
        return ExitCode::SUCCESS;
    }
    println!("new version available: {} (you have {current})", release.version);
    println!("release notes: {}", release.page_url);
    if opts.check_only {
        return ExitCode::from(10);
    }
    if !opts.yes && !confirm("Download and install it now?") {
        println!("not installed");
        return ExitCode::SUCCESS;
    }

    println!("downloading and verifying {} ...", release.zip.name);
    match update_task::install(&release, update::ExeKind::Cli) {
        Ok(files) => {
            println!("verified and installed version {}:", release.version);
            for f in &files {
                println!("  {}", f.display());
            }
            println!("Restart the program to use it (the previous copies are kept as *.old until then).");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn update_cmd(_: &Options) -> ExitCode {
    eprintln!("error: 'update' is only available on Windows");
    ExitCode::FAILURE
}
