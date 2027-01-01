# AGENTS.md

Guide for AI coding agents (and humans) working in this repository.

## What this is

`headset-aware-audio-switcher` makes a USB headset dongle (PlayStation Link adapter `054c:0ecc`, older PULSE dongle `054c:0d5e`, PDP RiffMaster guitar dongles `0e6f:024a` PS4 / `0e6f:0249` PS5)
the default Windows output **only while a headset is actually connected to it**, and restores the
previous output (e.g. the TV) when no headset is. Dongles can be plugged in together; **the headset
that connected last wins** (`Switcher`). Dongles differ: some always expose an audio output, some only
while a headset is on, some are polled, some push events. Two programs share one library:

- `headset-aware-audio-switcher.exe` — command line (`run`, `monitor`, `status`, `devices`, `update`).
- `headset-aware-audio-switcher-gui.exe` — egui tray app, same job plus a window.

Windows is the target; the logic is plain Rust and is developed and tested on Linux.
Planned, not built: more dongles (PDP, DualSense over USB), microphone switching, headset buttons/mute
(the PULSE dongle's report already carries mic mute, volume and Game/Chat; unused so far).
Device research is in `docs/OBSERVATIONS.md` (PS Link adapter), `docs/OBSERVATIONS-ps-pulse-dongle.md` (older
PULSE dongle) and `docs/OBSERVATIONS-pdp-riffmaster-guitar.md` (PDP guitar); read them before touching detection. To research another
dongle, follow `docs/RESEARCH-GUIDE.md` (read-only methods only).

## Layout

```text
src/lib.rs            library root (everything below except main.rs and gui/)
src/main.rs           CLI
src/engine.rs         watcher: events -> Switcher -> Status snapshot (Core = pure logic; start() = Windows wiring)
src/switcher.rs       switching policy behind AudioBackend / SavedStore traits
src/dongle.rs         DongleKind (one variant per supported dongle), output-name matching
src/headset.rs        PS Link: decode HID feature reports -> HeadsetState
src/poller.rs         PS Link: polling loop + debouncer
src/pulse.rs          PULSE dongle: decode input reports 0xB0, Tracker (link up/down + grace)
src/pdp.rs            PDP guitar dongle: byte 30 of gamepad report 0x01 = headset plugged in, debounced
src/input.rs          generic listen loop (open, read, Decoder, reopen) for dongles that push reports; run_units = one
                      listener per physical unit of a model
src/usb_win.rs        Windows: composite USB device behind an interface/instance id (ties an output to its dongle)
src/detect.rs         one detector thread per dongle kind -> Event::Headset(kind, state)
src/update.rs         release parsing, SHA-256 + Ed25519 verification, all-or-nothing exe swap
src/store.rs          config dir + saved output
src/testing.rs        shared test doubles (cfg(test))
src/audio_win.rs, hid_win.rs, http_win.rs, single_instance.rs, update_task.rs   Windows only
src/hid_linux.rs      /dev/hidraw source, to test against real hardware on Linux
src/gui/              egui app: view.rs (pure, tested headless), app.rs, tray.rs, autostart.rs, cloak.rs, notify.rs, win_main.rs, args.rs
docs/                 OBSERVATIONS.md + OBSERVATIONS-ps-pulse-dongle.md (device research), RESEARCH-GUIDE.md (how to research a new dongle),
                      RELEASING.md (release + signing)
research/             Python sniffing tools and redacted captures
scripts/              gen-third-party.py (+ license-texts/)
```

## Commands

```bash
cargo test --locked                                              # all logic + headless GUI view tests (Linux)
cargo check --locked --target x86_64-pc-windows-msvc --all-targets   # type-checks the Windows-only code
cargo build --locked --release --target x86_64-pc-windows-gnu --bins # cross-build exes with mingw (needs gcc-mingw-w64-x86-64)
python3 scripts/gen-third-party.py                               # after changing dependencies
```

CI (`.github/workflows/ci.yml`) runs the same on Linux and a real Windows runner. Always use `--locked`;
commit `Cargo.lock` changes.

## Rules that matter

- **No guessing outputs.** With no remembered output the program must not pick one (an early version
  picked an unrelated device). See `Switcher::restore`.
- **State lives next to the exe** in an `appdata` folder on Windows (`~/.config/headset-aware-audio-switcher`
  elsewhere). Never write to `%APPDATA%` or the registry. The only thing outside is the opt-in Startup shortcut.
- **PS Link detection is polling**: the adapter sends no events. Connected = HID feature report `0x82`,
  `b1 == 0x01 && (b2 & 0x10) != 0`, 250 ms poll, 2-sample debounce. Don't reintroduce the "ear count"
  idea; it was disproven (see OBSERVATIONS).
- **PULSE detection is listening**: its state cannot be read. Input report `0xB0`, byte 5: `0x5a` link up,
  `0x5b` link lost (acted on only after a 2 s grace, flapping links are common), `0x11..=0x15` control used
  (implies linked). Before the first report its state is unknown and counts as "no headset". Evidence and
  limits in `docs/OBSERVATIONS-ps-pulse-dongle.md`. Not verified on Windows.
- **PDP guitar detection (PS4 and PS5 models, separate kinds) is listening to a continuous stream**: report `0x01` (~34/s), `byte 30 & 0x60` = headset
  plugged into the guitar's jack, 4 identical reports to accept a change. The dongle exists on USB only while the
  guitar is on; absent = "no headset". Never send output/feature reports to it. Verified on Windows for the PS4 model (two at once); PS5 model only on Linux.
- **A dongle is a `DongleId` = model + unit** (`dongle.rs`): detectors report per unit (`Detected::Unit`), the switcher
  keeps a connect-ordered list of ids and `pick_output` finds each id's output; an empty unit matches any output of the
  model (one dongle per model, or the device-tree lookup failed). Verified on Windows with two same-model guitars.
- **One watcher at a time** (named mutex); the CLI `run` and the GUI both take it.
- **Adding a dongle**: new `DongleKind` variant (ids, default output-name text), a detector module, a branch in
  `detect::spawn` (push dongles: a `Decoder` for `input::run`), `input_collection()` for the Windows HID path, tests with captured bytes, a research doc. The switcher,
  engine and GUI need no change beyond the variant.
- **Updater trust model**: HTTPS to GitHub only, asset URLs must start with `ASSET_URL_PREFIX`, the zip must
  match its `.sha256` **and** carry a valid Ed25519 `.sig` for `PUBLIC_KEY_HEX`. Never weaken this or add an
  automatic install: the background check only notifies.
- **eframe shows every window after its first painted frame**, even one created hidden. A minimized start hides it
  again in the next frame (`HiddenStart`, by frame number, not UI pass) and cloaks it meanwhile (`cloak.rs`).
- **Notifications are tray balloons** (`notify.rs`, one thread for all of them, so a newer one replaces the older; on `tray-icon`'s window; the icon's number is not exposed, so the
  low numbers are tried: assuming 1 was the 0.4.1 bug, it is 2). The WinRT toast API would need a registry entry or Start menu shortcut, which the rules
  forbid.
- **Output switches are reported by result** (`SwitchWatch` in `engine.rs` -> `Status::switched`), not from the
  switcher's own calls: when a dongle's output vanishes with its headset, Windows moves the output by itself.
- **Detectors report `Detected::Unit` before `Detected::Headset`**; the other order re-applies the rules with a
  headset that is already gone.
- **egui font gotcha**: the bundled font lacks many symbols (e.g. U+25CF). Paint shapes instead of using
  glyphs. egui_kittest panics on missing glyphs, which is how this was found.
- Keep Windows-only code behind `cfg(windows)` so Linux builds and tests keep working; test logic through
  traits/mocks (`AudioBackend`, `SavedStore`, `Http`, `FeatureSource`).

## Secrets and privacy

- The release signing private key is never in the repo. Never commit, print or log it, or write down where it is
  kept. Only the public half (`PUBLIC_KEY_HEX` in `src/update.rs`) is in the source; CI reads the private half
  from a repository secret.
- `research/captures.private/`, `dist/`, `target/` and `appdata/` are git-ignored. Tracked captures have device
  serial-like bytes (`0xb0`, `0xd0`, `0xf9`, `0xff`) zeroed.
- Network requests carry only `headset-aware-audio-switcher/<version>` as the User-Agent. Never put the user's
  name, email or machine details in requests, logs, commits to public docs, or captures.

## Working agreements

- Commit only when asked; **push and tag only when asked** (a `v*` tag publishes a public GitHub Release).
- Commit messages end with the attribution line required by the session (e.g. `Co-Authored-By: ...`).
- Releases: bump `version` in `Cargo.toml`, commit, push, then `git tag -a vX.Y.Z -m vX.Y.Z && git push origin vX.Y.Z`.
  CI checks the tag matches `Cargo.toml`, signs the zip, and publishes. Details in `docs/RELEASING.md`.
- Poll GitHub release assets by URL, not the API: anonymous API calls are limited to 60/hour per IP and a
  CI-watching loop can exhaust it (and make `update` fail with HTTP 403 for everyone on that network).
- What cannot be verified on Linux: real HID/audio behaviour on Windows, the tray, the window, the Startup
  shortcut, and the real update flow. Say so explicitly and ask the user to try those; do not claim them tested.
- Docs: keep `README.md` in step with behaviour changes (commands, flags, locations); research facts go in
  `docs/OBSERVATIONS.md` with the evidence, and corrections replace wrong claims instead of piling up.
