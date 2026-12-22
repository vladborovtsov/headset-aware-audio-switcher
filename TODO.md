# TODO

Open items, newest thinking first. Delete an item when it is done; put research facts in `docs/`, not here.

## To verify on real hardware

- **Start notification on Windows** (released in 0.4.1 without a Windows test). Tick *Notify when started with Windows*, sign out and in (or run the GUI with
  `--minimized`): a notification should appear and be gone after about 10 seconds, also from the notification
  list (not certain Windows removes it there). With the option off, or a start by hand, there should be none.

- **PDP RiffMaster guitar in PS5 mode on Windows.** Plug a headset in, check that `devices` tags the guitar's output and
  that `monitor` / `run` follow plug and unplug. Also a guitar being switched off and on while the program runs, and
  headphones without a microphone. (PS4 mode, two guitars at once, works.)
- **Both dongles at once.** Plug in the PlayStation Link adapter and the PULSE dongle, switch both headsets on in
  turn, and check that the newest one gets the output, that the other takes over when it goes away, and that the
  saved output comes back when both are off. Only unit tests cover this so far (`switcher.rs`, `engine.rs`).
- **How the PULSE output is recognised on Windows.** `devices` prints `(USB 054c:0d5e)` when the USB-id lookup
  works and `(no USB ids)` when only the name matched. Record which one it is on the machine that works.

## Known limits


- **PULSE start-up state is unknown.** The dongle never reports unprompted and its state cannot be read, so after
  the program starts it counts as "no headset" until the headset reports something (switch it off and on, or press
  a control). The only other signal found is whether the dongle's microphone stream carries data, which would mean
  opening the microphone; not tried, undecided whether it is acceptable.
- **PULSE links flap at a distance.** A lost link only counts as a disconnect after 2 s (`--pulse-grace-ms`); the
  value comes from a few captures, not a study.

## Features that are next

- **Microphone handling.** The default input is never touched. The PULSE report already carries mic mute (`b4`
  bit `0x02`), volume (`b7`) and Game/Chat balance (`b2`); none of it is used yet. Ideas: switch the default
  microphone together with the output; show mute state in the window.
- **Headset buttons.** Map volume, mute and Game/Chat to something useful (needs a decision on what).
- **More dongles** (PDP, DualSense over USB): follow `docs/RESEARCH-GUIDE.md`, then the steps under "Adding a
  dongle" in `AGENTS.md`.

## Research left open

- PULSE report bytes not explained: `b3` (`0x50` / `0x64`), the low bits of `b4` (`0x04`, `0x08`), and the vendor
  reports `0xE2` / `0xFF` that never appeared. See `docs/OBSERVATIONS-ps-pulse-dongle.md`.
- Only one PULSE headset was tried; other models may behave differently.
- `research/tools/hidfeat.py`, `headset_watch.py` and `peek.py` are hard-wired to the PlayStation Link adapter's USB
  ids; make them take the ids as arguments so they work for any dongle.
