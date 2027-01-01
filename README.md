# headset-aware-audio-switcher

Windows background tool (command line **and** tray app): make a headset dongle — the **PlayStation
Link adapter**, the older **PULSE wireless dongle** or the **PDP RiffMaster guitar** dongles (PS4 and
PS5 models; a headset plugged into the guitar) — the default sound output **only while a headset is actually
connected to it**, and switch back to the previous output (e.g. the TV) when the headset
disconnects. Several dongles can be plugged in at once: **the headset that connected last gets
the output**, and when it goes away the other one takes over if it is still on.

Without it, Windows makes a dongle the default the moment it is plugged in — because it
enumerates as a USB audio device whether or not a headset is paired.

> **Status:** the PlayStation Link adapter works on a real Windows machine (headset connect ->
> adapter becomes the default, disconnect -> previous output restored). The PULSE dongle support
> was tried on Windows. The PDP guitar dongles were tried on Windows with two guitars in PS4 mode at
> once (each headset switches to its own guitar's output, the last one connected wins); the PS5 mode
> was captured on Linux only. Early version, see
> [Status](#status).

## Disclaimer

An unofficial, independent project. It is not affiliated with, endorsed by or supported by Sony
Interactive Entertainment. "PlayStation", "PULSE" and "PlayStation Link" are trademarks of
their owners and are used here only to say which hardware this works with. The device behaviour
described in `docs/OBSERVATIONS.md` was found by observing a device the author owns through its
standard USB/HID interface; no Sony software, firmware or documentation was used, copied or
decompiled. Use at your own risk — see the [license](LICENSE).

## How it works

1. **Detect the headset**, separately for each dongle, because they behave differently:
   - *PlayStation Link adapter*: it sends no events, so the tool polls two HID feature reports
     (`0x82` link state, `0xA0` headset name) every 250 ms.
     See [`docs/OBSERVATIONS.md`](docs/OBSERVATIONS.md).
   - *PULSE wireless dongle*: its state cannot be read; it pushes an input report when the link or
     a control changes, so the tool listens. A link that is lost counts as a disconnect only
     after 2 s (`--pulse-grace-ms`), so a short drop does not flip the output. Right after
     start-up its state is **unknown** until the headset reports something (switch it off and
     on); until then it is treated as "no headset".
     See [`docs/OBSERVATIONS-ps-pulse-dongle.md`](docs/OBSERVATIONS-ps-pulse-dongle.md).
   - *PDP RiffMaster guitar dongles (PS4 and PS5 models)*: two guitars of the same model are both listened to (a
     headset on either counts; see Known limits). Each only exists on USB while the guitar is on, and then streams
     the guitar's gamepad report about 34 times a second; one byte of it says whether a headset is
     plugged into the guitar's jack. A change must hold for 4 reports (about 120 ms, `--pdp-debounce`).
     See [`docs/OBSERVATIONS-pdp-riffmaster-guitar.md`](docs/OBSERVATIONS-pdp-riffmaster-guitar.md).
2. **Switch the output.** Windows has no supported API to change the default output device, so
   the tool uses the undocumented `IPolicyConfig` COM interface (same as SoundSwitch/NirCmd),
   and listens to `IMMNotificationClient` to see when Windows changes the default itself.
3. **Policy** ([`src/switcher.rs`](src/switcher.rs)):
   - Always remember the last default output that does *not* belong to a dongle.
   - A dongle becomes the default while it has no headset (Windows' auto-switch on plug-in) →
     switch straight back to the remembered device (or to the dongle whose headset is on).
   - A headset connects → make that dongle's output the default (all three roles). With two
     headsets on, the newest one wins.
   - A headset disconnects → the other connected headset's dongle takes over; if none is left,
     restore the remembered device.
   - A dongle that only shows an audio output while a headset is on is fine: the switch happens
     when its output appears.
   - If you pick another output yourself while a headset is on, that choice is respected.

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
headset-aware-audio-switcher status          # print each dongle's state once (exit 0 connected, 1 none connected, 2 no dongle)
headset-aware-audio-switcher devices         # list output devices, marking the default and each dongle's output
headset-aware-audio-switcher update          # look for a newer release and, after asking, install it
headset-aware-audio-switcher --version       # print the version

--adapter-name <text>          # output whose name contains this is the PlayStation Link adapter's
                               # (case-insensitive, default: "playstation link")
--pulse-name <text>            # same for the PULSE dongle (default: "wireless stereo headset")
--interval-ms <n>              # PlayStation Link poll interval, default 250
--debounce <n>                 # identical samples needed to accept a change, default 2
--pulse-grace-ms <n>           # PULSE: a lost link must last this long to count, default 2000
--pdp-ps4-name <text>          # same for the PDP guitar for PS4 (default: "guitar for ps4")
--pdp-ps5-name <text>          # same for the PDP guitar for PS5 (default: "guitar for ps5")
--pdp-debounce <n>             # PDP: identical reports needed to accept a plug/unplug, default 4
--no-update-check              # 'run': do not look for new releases in the background
--check                        # 'update': only report (exit 0 up to date, 10 update available)
-y, --yes                      # 'update': install without asking
```

First thing to try on Windows, before `run`:

1. `headset-aware-audio-switcher devices` — each dongle's output should be tagged with its name.
   An output is matched to a dongle by the USB ids of the device behind it (`USB 054c:0d5e`
   is shown next to it), which do not change with the USB port or the Windows language. If the
   ids cannot be read, the output's name is used instead: pass `--adapter-name "<part of that name>"`
   (PlayStation Link, default `playstation link`) or `--pulse-name "<part of that name>"`
   (PULSE, default `wireless stereo headset`; Windows shows `Speakers (Wireless Stereo Headset)`,
   or `Speakers (2- Wireless Stereo Headset)` when the dongle was moved to another USB port).
2. `headset-aware-audio-switcher status` — with a PlayStation Link headset on, expect `CONNECTED`;
   with it off, `disconnected`. The PULSE dongle only says that it is plugged in. If a dongle
   says `not readable`, its HID path could not be opened (see [Known risks](#known-risks)).
3. `headset-aware-audio-switcher monitor` — turn the headsets on and off and watch the lines.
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
- **Window**: headset status per dongle, current output, a picker for **the output to use when no headset
  is connected** (this is the "return to" device; choosing one applies it right away), *Pause
  switching*, *Start with Windows*, an update button and a log.
- **Closing the window hides it to the tray**; use *Quit* (window or tray menu) to stop it.
  *Start minimized to tray* (or `--minimized`) starts it with only the tray icon; click the icon to open the window.
  The option is remembered as a file `appdata\start_minimized` next to the exe.
- **Start with Windows** is opt-in and creates one shortcut (`headset-aware-audio-switcher.lnk`,
  starting the GUI with `--minimized`) in your Startup folder (`shell:startup`). There is no
  registry entry; delete the shortcut to undo. It points at the exe where it is now, so if you
  move the exe, switch the option off and on again.
- **Notify when started with Windows** (off by default): after a start through *Start with Windows* (or any start
  with `--minimized`) a Windows notification says the program is running in the tray. The program removes it
  after about 10 seconds; no notification is shown for a start you make yourself. It is attached to the tray
  icon, so nothing is registered in Windows, and it follows Windows' notification and Focus settings. The option
  is the file `appdata\notify_on_start` next to the exe.
- **Notify when the output is switched** (on by default): a silent Windows notification names the output now in use
  when the sound moves to a headset and when it moves back. Nothing is shown for an output you pick yourself, for a
  dongle plugged in without a headset, or while switching is paused. Like the other notification it is removed after
  about 10 seconds and follows Windows' notification settings, so Do Not Disturb (which Windows can turn on by itself
  during games) may hold it back. Turning it off creates the file `appdata\no_switch_notification`.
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
src/dongle.rs      the supported dongles and how their output names are matched
src/headset.rs     PlayStation Link: decode feature reports -> headset state (pure, tested)
src/poller.rs      PlayStation Link: polling loop + debouncer (tested)
src/pulse.rs       PULSE dongle: decode input reports, track link up/down with a grace time (tested)
src/pdp.rs         PDP guitar dongle: headset-plugged flag in the gamepad report (tested)
src/input.rs       listen loop shared by the dongles that push input reports
src/detect.rs      one detector thread per dongle
src/switcher.rs    the switching policy, behind an AudioBackend trait (tested with a mock)
src/audio_win.rs   WASAPI enumeration, default-change notifications, IPolicyConfig  [Windows]
src/hid_win.rs     HID feature / input reports via the hidapi crate                  [Windows]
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
docs/OBSERVATIONS-ps-pulse-dongle.md  the older PULSE dongle (054c:0d5e), measured
docs/OBSERVATIONS-pdp-riffmaster-guitar.md  the PDP RiffMaster guitar dongles (0e6f:024a PS4, 0e6f:0249 PS5), measured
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
- **PULSE dongle on Windows** has not been tried. Its input report `0xB0` sits in the HID collection
  with usage page `0xFF01`, which Windows lists as a separate device; if the tool cannot open it,
  `status` says `not readable`. Its state is unknown until the headset first reports something,
  and the way its output is recognised (USB ids, with the name as a fallback) has only been seen on one machine.
- **Two dongles of the same model** (e.g. two PDP guitars in PS4 mode) are told apart by the USB device
  they are: the HID interface and the audio output of one dongle share a parent in the Windows device tree, and
  that parent is the key (`devices` and `status` show its last six characters as `unit …xxxxxx`, they should
  agree). Tried on Windows with two PDP guitars in PS4 mode: each headset switched to its own guitar's output
  and the last one connected won. If the key cannot be worked out, a dongle falls back to "the first output of its
  model", which is right for one dongle per model and may pick the wrong guitar with two.
- **PDP guitar dongles on Windows**: the PS4 mode works (two guitars at once). The PS5 mode, a guitar being
  switched off and on while the program runs, and headphones without a microphone were not tried there. The guitar's
  gamepad collection is read (usage page `0x01`); `status` says `not readable` if that cannot be opened. The audio
  output Windows creates for it is recognised by its USB ids (name fallback `guitar for ps4` / `guitar for ps5`).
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
