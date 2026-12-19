//! headset-aware-audio-switcher — make the PlayStation Link adapter the default output only while a headset
//! is actually connected to it, and go back to the previous output when it disconnects.

#[cfg_attr(not(windows), allow(dead_code))]
mod event;
mod headset;
mod poller;
#[cfg_attr(not(windows), allow(dead_code))]
mod store;
#[cfg_attr(not(windows), allow(dead_code))]
mod switcher;
#[cfg_attr(not(windows), allow(dead_code))]
mod update;

#[cfg(windows)]
mod audio_win;
#[cfg(unix)]
mod hid_linux;
#[cfg(windows)]
mod hid_win;
#[cfg(windows)]
mod http_win;

use headset::{read_state, FeatureSource};
use poller::PollConfig;
use std::fmt::Display;
use std::io;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static START: OnceLock<Instant> = OnceLock::new();

fn log(msg: &dyn Display) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f32();
    println!("[{t:8.1}s] {msg}");
}

#[cfg(windows)]
fn open_hid() -> io::Result<Box<dyn FeatureSource>> {
    hid_win::open()
}

#[cfg(unix)]
fn open_hid() -> io::Result<Box<dyn FeatureSource>> {
    hid_linux::open()
}

const HELP: &str = "\
headset-aware-audio-switcher - default output = PlayStation Link adapter only while a headset is connected

USAGE:
    headset-aware-audio-switcher [COMMAND] [OPTIONS]

COMMANDS:
    run        Watch the headset and switch the default output (Windows). This is the default.
    monitor    Only print headset state changes; never touches audio settings.
    status     Print the headset state once. Exit code 0 = connected, 1 = not connected,
               2 = adapter not readable.
    devices    List active output devices and mark the default and the adapter (Windows).
    update     Check GitHub for a newer release and, after asking, install it (Windows).
               Releases are verified (SHA-256 + Ed25519 signature) before anything is replaced.
               With --check only report. Exit code 0 = up to date, 10 = update available.
    version    Print the version (also --version, -V).
    help       Show this text.

OPTIONS:
    --adapter-name <text>   Output device whose name contains this text (case-insensitive)
                            is treated as the adapter.  [default: playstation link]
    --interval-ms <n>       Poll interval.  [default: 250]
    --debounce <n>          Identical samples in a row needed to accept a change.  [default: 2]
    --no-update-check       Do not look for new releases in the background while running.
                            By default 'run' asks GitHub about once a day and prints a notice;
                            it never installs anything by itself.
    --check                 With 'update': only report whether a newer version exists.
    -y, --yes               With 'update': install without asking.
";

struct Options {
    command: String,
    adapter_name: String,
    interval: Duration,
    debounce: u32,
    no_update_check: bool,
    check_only: bool,
    yes: bool,
}

fn parse_args() -> Result<Options, String> {
    let mut opts = Options {
        command: String::new(),
        adapter_name: "playstation link".into(),
        interval: Duration::from_millis(250),
        debounce: 2,
        no_update_check: false,
        check_only: false,
        yes: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--adapter-name" => opts.adapter_name = value("--adapter-name")?,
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
    let state = open_hid().and_then(|mut src| read_state(src.as_mut()));
    match state {
        Ok(s) => {
            println!("{s}");
            ExitCode::from(if s.connected { 0 } else { 1 })
        }
        Err(e) => {
            println!("adapter not readable: {e}");
            ExitCode::from(2)
        }
    }
}

fn poll_config(opts: &Options) -> PollConfig {
    PollConfig { interval: opts.interval, debounce: opts.debounce }
}

fn monitor(opts: &Options) {
    let stop = AtomicBool::new(false);
    log(&format_args!("headset-aware-audio-switcher {}", update::VERSION));
    log(&"watching the adapter (Ctrl-C to stop)");
    poller::run(&mut open_hid, &poll_config(opts), &stop, &mut |s| log(&format_args!("headset: {s}")));
}

#[cfg(windows)]
fn devices(opts: &Options) -> ExitCode {
    use switcher::AudioBackend;
    let audio = match audio_win::WinAudio::new(&opts.adapter_name) {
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
        if d.is_adapter {
            tags.push("adapter");
        }
        println!("{:<9} {}\n          {}", tags.join(","), d.name, d.id);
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
    use event::Event;
    use std::sync::mpsc::channel;
    use std::sync::Arc;

    log(&format_args!("headset-aware-audio-switcher {}", update::VERSION));
    if let Ok(exe) = std::env::current_exe() {
        update::remove_backup(&exe); // left over from an earlier update
    }
    let mut audio = match audio_win::WinAudio::new(&opts.adapter_name) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: cannot open the Windows audio services: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (tx, rx) = channel();
    if let Err(e) = audio.watch(tx.clone()) {
        eprintln!("error: cannot watch audio device changes: {e}");
        return ExitCode::FAILURE;
    }

    let mut sw = switcher::Switcher::new(audio, store::FileStore::default_location(), Box::new(|m| log(m)));
    sw.init();

    let cfg = poll_config(opts);
    let poll_tx = tx.clone();
    std::thread::spawn(move || {
        let stop = Arc::new(AtomicBool::new(false));
        poller::run(&mut open_hid, &cfg, &stop, &mut |s| {
            log(&format_args!("headset: {s}"));
            let _ = poll_tx.send(Event::Headset(s.clone()));
        });
    });

    if !opts.no_update_check {
        spawn_update_check();
    }

    log(&"running (Ctrl-C to stop)");
    let mut last: Option<bool> = None;
    for ev in rx {
        match ev {
            Event::Headset(s) => {
                // Only the connected/not-connected edge matters, not name or flag changes.
                if last != Some(s.connected) {
                    last = Some(s.connected);
                    sw.on_headset(s.connected);
                }
            }
            Event::DefaultChanged => sw.on_default_changed(),
            Event::DevicesChanged => sw.on_devices_changed(),
        }
    }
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

#[cfg(windows)]
fn update_state_path() -> std::path::PathBuf {
    store::config_dir().join("update_state.txt")
}

/// Look for a new release now and then, and print a notice. Never installs anything.
#[cfg(windows)]
fn spawn_update_check() {
    use update::CheckState;
    std::thread::spawn(|| {
        let Some(current) = update::Version::current() else { return };
        let path = update_state_path();
        if let Some(newer) = CheckState::load(&path).newer_than(&current) {
            log(&update::notice(&current, &newer));
        }
        let http = match http_win::UreqHttp::new() {
            Ok(h) => h,
            Err(e) => return log(&format_args!("update check disabled: {e}")),
        };
        std::thread::sleep(Duration::from_secs(10)); // stay out of the way of start-up
        let mut warned = false;
        loop {
            if CheckState::load(&path).due(update::now_secs()) {
                match update::check_and_record(&http, &path, &current, update::now_secs()) {
                    Ok(Some(release)) => log(&update::notice(&current, &release.version)),
                    Ok(None) => {}
                    Err(e) if !warned => {
                        warned = true; // once per run is enough while offline
                        log(&format_args!("could not check for updates: {e}"));
                    }
                    Err(_) => {}
                }
            }
            std::thread::sleep(Duration::from_secs(60 * 60));
        }
    });
}

#[cfg(windows)]
fn confirm(question: &str) -> bool {
    use std::io::Write;
    print!("{question} [y/N] ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    io::stdin().read_line(&mut line).is_ok() && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(windows)]
fn update_cmd(opts: &Options) -> ExitCode {
    let Some(current) = update::Version::current() else {
        eprintln!("error: this build has an unreadable version ({})", update::VERSION);
        return ExitCode::FAILURE;
    };
    let http = match http_win::UreqHttp::new() {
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
    update::CheckState { checked_at: update::now_secs(), latest: Some(release.version) }.save(&update_state_path());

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
    let exe_bytes = match update::download_verified(&http, &release, update::PUBLIC_KEY_HEX) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: not installing: {e}");
            return ExitCode::FAILURE;
        }
    };
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: cannot locate the running program: {e}");
            return ExitCode::FAILURE;
        }
    };
    match update::replace_exe_at(&exe, &exe_bytes) {
        Ok(()) => {
            println!("verified and installed version {}.", release.version);
            println!("Restart the program to use it (the previous copy is kept as {} until then).", update::backup_path(&exe).display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: could not replace {}: {e}", exe.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn update_cmd(_: &Options) -> ExitCode {
    eprintln!("error: 'update' is only available on Windows");
    ExitCode::FAILURE
}
