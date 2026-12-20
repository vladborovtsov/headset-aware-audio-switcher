# headset-aware-audio-switcher

Windows background tool (command line **and** tray app): make the **PlayStation Link adapter** the default sound
output **only while a headset is actually connected to it**, and switch back to the previous
output (e.g. the TV) when the headset disconnects.

Without it, Windows makes the adapter the default the moment it is plugged in — because it
enumerates as a USB audio device whether or not a headset is paired.

> **Status:** works on a real Windows machine (headset connect -> adapter becomes the
> default, disconnect -> previous output restored). Early version, see [Status](#status).

## Disclaimer

An unofficial, independent project. It is not affiliated with, endorsed by or supported by Sony
Interactive Entertainment. "PlayStation", "PULSE" and "PlayStation Link" are trademarks of
their owners and are used here only to say which hardware this works with. The device behaviour
described in `docs/OBSERVATIONS.md` was found by observing a device the author owns through its
standard USB/HID interface; no Sony software, firmware or documentation was used, copied or
decompiled. Use at your own risk — see the [license](LICENSE).

## How it works

1. **Detect the headset.** The adapter sends no events, so the tool polls two HID feature
   reports (`0x82` link state, `0xA0` headset name) every 250 ms. How this was found, and the
   values observed, are in [`docs/OBSERVATIONS.md`](docs/OBSERVATIONS.md).
2. **Switch the output.** Windows has no supported API to change the default output device, so
   the tool uses the undocumented `IPolicyConfig` COM interface (same as SoundSwitch/NirCmd),
   and listens to `IMMNotificationClient` to see when Windows changes the default itself.
3. **Policy** ([`src/switcher.rs`](src/switcher.rs)):
   - Always remember the last default output that is *not* the adapter.
   - Adapter becomes the default while no headset is connected (Windows' auto-switch on
     plug-in) → switch straight back to the remembered device.
   - Headset connects → make the adapter the default (all three roles).
   - Headset disconnects → restore the remembered device.
   - If you pick another output yourself while the headset is on, that choice is respected.

## Build

On Windows, with Rust installed (<https://rustup.rs>):

```powershell
cargo build --release
# -> target\release\headset-aware-audio-switcher.exe
```

Cross-compiling from Linux (what produced `dist/headset-aware-audio-switcher.exe`): install `mingw-w64`
(`gcc-mingw-w64-x86-64` on Debian/Ubuntu), `rustup target add x86_64-pc-windows-gnu`, then
`cargo build --release --target x86_64-pc-windows-gnu`. The exe only imports Windows system DLLs.

Run the tests (they cover decoding, debouncing, the switching policy and the update logic; no hardware or network needed):

```powershell
cargo test
```

## Use

```text
headset-aware-audio-switcher                 # same as 'run'
headset-aware-audio-switcher run             # watch the headset and switch the default output
headset-aware-audio-switcher monitor         # only print headset state changes, never touches audio
headset-aware-audio-switcher status          # print the headset state once (exit 0 connected, 1 not, 2 unreadable)
headset-aware-audio-switcher devices         # list output devices, marking the default and the adapter
headset-aware-audio-switcher update          # look for a newer release and, after asking, install it
headset-aware-audio-switcher --version       # print the version

--adapter-name <text>          # output whose name contains this is "the adapter"
                               # (case-insensitive, default: "playstation link")
--interval-ms <n>              # poll interval, default 250
--debounce <n>                 # identical samples needed to accept a change, default 2
--no-update-check              # 'run': do not look for new releases in the background
--check                        # 'update': only report (exit 0 up to date, 10 update available)
-y, --yes                      # 'update': install without asking
```

First thing to try on Windows, before `run`:

1. `headset-aware-audio-switcher devices` — the adapter's output should be tagged `adapter`. If it is not,
   look at the name Windows gave it and pass `--adapter-name "<part of that name>"`.
2. `headset-aware-audio-switcher status` — with the headset on, expect `CONNECTED`; with it off,
   `disconnected`. If it says `adapter not readable`, the HID path could not be opened
   (see [Known risks](#known-risks)).
3. `headset-aware-audio-switcher monitor` — turn the headset on and off and watch the lines.
4. `headset-aware-audio-switcher run`.

The remembered output is stored in `appdata\saved_default.txt` **next to the exe**, so it survives
restarts even if the adapter is already the default when the tool starts. The program keeps all
its state there (`saved_default.txt` and `update_state.txt`) and never writes to `%APPDATA%` or
the registry, so deleting the `appdata` folder resets it and moving the exe folder moves
everything. Keep the exe somewhere writable (not under `Program Files`). On Linux and macOS the
same files live in `$XDG_CONFIG_HOME/headset-aware-audio-switcher` (default
`~/.config/headset-aware-audio-switcher`).

To start the command-line version with Windows, put a shortcut to the exe in `shell:startup` (or
use Task Scheduler -> "At log on"). It is a console program; for a tray icon use the GUI below.

## GUI (tray app)

`headset-aware-audio-switcher-gui.exe` ships in the same zip, next to the command-line exe, and
does the same job with a window and a tray icon (built with [egui](https://github.com/emilk/egui)).
The command-line exe stays exactly as it was.

- **Tray icon**: green = headset connected, grey = none, amber = switching paused. Left-click
  opens the window; the right-click menu has *Show window*, *Pause switching* and *Quit*.
- **Window**: headset status, current output, a picker for **the output to use when no headset
  is connected** (this is the "return to" device; choosing one applies it right away), *Pause
  switching*, *Start with Windows*, an update button and a log.
- **Closing the window hides it to the tray**; use *Quit* (window or tray menu) to stop it.
  `--minimized` starts it hidden.
- **Start with Windows** is opt-in and creates one shortcut (`headset-aware-audio-switcher.lnk`,
  starting the GUI with `--minimized`) in your Startup folder (`shell:startup`). There is no
  registry entry; delete the shortcut to undo. It points at the exe where it is now, so if you
  move the exe, switch the option off and on again.
- **Only one watcher at a time**: the GUI and the command-line `run` refuse to start while the
  other is running, because two would fight over the default output.
- It keeps its state in the same `appdata` folder next to the exe as the command-line tool.
- If the window cannot open (machines without OpenGL 2, some remote sessions), a message says so;
  the command-line `run` does the same job.

## Updating

While `run` is active it asks GitHub about once a day whether a newer release exists, and prints
a line such as `update available: 0.2.0 (you have 0.1.0). Run ... update to install it.` It
**never installs anything by itself.** Turn the check off with `--no-update-check`. The request
goes to `api.github.com` and carries only the program name and version.

`headset-aware-audio-switcher update` shows the new version and release page, asks for
confirmation (or use `--yes`), then:

1. downloads the release archive from this repository's GitHub Releases only,
2. checks it against the published SHA-256 file **and** an Ed25519 signature made with the
   project's release key (its public half is built into the program, see `src/update.rs`),
3. only if both pass, swaps the programs: the zip holds both exes, and each one is renamed to
   `<exe>.old` while the new one is moved in (`.old` is deleted on the next start). It is all or
   nothing: if anything fails, the old exes stay. Updating from the command line also adds the GUI
   exe next to it if it was not there yet. The GUI has the same update button in its window.

Restart the program afterwards to run the new version. See [docs/RELEASING.md](docs/RELEASING.md)
for how releases are made and signed.

## Layout

```text
src/headset.rs     decode feature reports -> headset state (pure, tested)
src/poller.rs      polling loop + debouncer (tested)
src/switcher.rs    the switching policy, behind an AudioBackend trait (tested with a mock)
src/audio_win.rs   WASAPI enumeration, default-change notifications, IPolicyConfig  [Windows]
src/hid_win.rs     HID feature reports via the hidapi crate                          [Windows]
src/hid_linux.rs   same via /dev/hidraw, used to test against real hardware on Linux
src/lib.rs         shared library: everything below except main.rs and gui/
src/main.rs        the command-line program
src/engine.rs      the watcher: events -> switcher -> status snapshot for UIs (tested)
src/gui/           the egui tray app: view.rs (pure, tested headless), app.rs, tray.rs, autostart.rs  [Windows]
src/single_instance.rs  one watcher at a time (named mutex)                          [Windows]
src/update_task.rs background check / install glue shared by both programs           [Windows]
src/store.rs       remembers the last non-adapter default; settings folder
src/update.rs      release check, checksum + signature verification, exe swap (tested)
src/http_win.rs    HTTPS transport for the updater via ureq + Windows SChannel       [Windows]
scripts/           gen-third-party.py regenerates THIRD-PARTY-LICENSES.md
docs/OBSERVATIONS.md   what the adapter does, measured
docs/OBSERVATIONS-ps-pulse-dongle.md  the older PULSE dongle (054c:0d5e): researched, not supported yet
docs/RESEARCH-GUIDE.md  how to research another dongle by hand (read-only method, checklist, traps)
research/          Python scripts and raw captures used to find all of the above
```

## Status

| Part | State |
|---|---|
| Headset detection values | Measured on real hardware (Linux), two headsets |
| Decoding, debouncing, switching policy | Unit tests |
| Windows HID access | Run on Windows by the author: the adapter was read and both transitions were detected with a PULSE Elite |
| Windows audio switching (`IPolicyConfig`) | Run on Windows: default moved to the adapter on connect; log shows the switch back on disconnect |
| PULSE Explore on Windows | Not tried yet |

## Known risks

- **HID access on Windows.** The adapter's HID descriptor has several vendor collections;
  Windows lists each as its own device. The tool opens every `054c:0ecc` path and keeps the
  first that answers report `0x82`, trying buffer sizes 64/65/36/256. This worked on the
  machine it was tried on; other drivers or Windows versions may behave differently.
- **First run.** If the adapter is already the default when the tool starts and no previous
  output has been remembered, it does not guess where to go. Pick your normal output once
  (e.g. the TV); it is remembered in `appdata\saved_default.txt` next to the exe.
- **`IPolicyConfig` is undocumented.** It has worked unchanged since Windows 7, but Microsoft
  could change it.
- **Earbuds: one ear leaving a pair is not detected** (the adapter keeps reporting the link
  as up); the headset fully disconnecting is. Connection state does not distinguish ears.
- **Another program holding the HID interface** (e.g. Sony's own software) should not block
  read-only feature reports, but this has not been tried.
- **Roles.** Switching sets the default for console, multimedia and communications alike.
  The microphone (capture) default is not touched.

## License

MIT, see [`LICENSE`](LICENSE). Third-party crates linked into the Windows build and their
licenses are listed in [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md); ship that file
together with any binary you distribute.

## Releases

Pushing a tag such as `v0.1.0` runs [`.github/workflows/ci.yml`](.github/workflows/ci.yml), which
tests, builds the MSVC Windows executable on GitHub's runners, and attaches a zip (both exes,
`LICENSE`, `THIRD-PARTY-LICENSES.md`) plus a SHA-256 checksum to the GitHub release. Prefer those
over binaries built on someone's laptop. The exe is unsigned, so Windows SmartScreen may warn.
