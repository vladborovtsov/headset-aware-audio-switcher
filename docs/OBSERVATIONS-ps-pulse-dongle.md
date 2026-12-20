# PULSE wireless headset dongle (`054c:0d5e`) — observations

Reverse-engineering notes for the older Sony **PlayStation wireless headset dongle** (USB `054c:0d5e`,
"Sony Interactive Entertainment Wireless Headset"), the generation before the PlayStation Link adapter
described in [OBSERVATIONS.md](OBSERVATIONS.md). Gathered on 2026-12-20 from a Linux host (kernel 6.12) with
the dongle plugged in and one PULSE wireless headset (exact model not recorded; it has Game and Chat
buttons, volume +/-, a mic switch, a monitor (sidetone) switch and a power switch).

Everything here was observed on **one dongle and one headset**, read-only, following
[RESEARCH-GUIDE.md](RESEARCH-GUIDE.md). Nothing was captured on Windows and nothing was taken from Sony
documentation. The meanings below are inferred from before/after comparisons: observations, not a spec.

**Status: supported by the program since the detector in `src/pulse.rs` was added; verified on Linux hardware
only, not on Windows.** See "Detection rule".

## The dongle on USB

| Item | Value |
|---|---|
| IDs | `054c:0d5e`, "Sony Interactive Entertainment Wireless Headset" |
| Speed | Full Speed (12 Mbps) |
| Configurations | 1 |
| Interfaces | 4: audio control, audio capture, audio playback, HID |
| Playback stream | interface 2, endpoint `0x02` OUT, S16_LE, mono (alt 1) and stereo (alt 2), 8–48 kHz |
| Capture stream | interface 1, endpoint `0x81` IN, S16_LE, mono, 8–48 kHz |
| HID | interface 3, endpoint `0x83` IN, interrupt, 32 bytes, interval 1 |
| Linux drivers | `snd-usb-audio`, `usbhid` (creates `hidraw` and three input nodes) |

Unlike the PlayStation Link adapter this dongle exposes ALSA mixer controls (PCM playback volume and
switch, mic capture volume and switch). They did not change with the headset's state in these tests.

HID report descriptor (decoded by hand):

- Consumer Control, report ID 1: volume up/down, previous / play-pause / next. **No such report appeared
  during any button press**, so the headset's buttons do not use it.
- Vendor `0xFF00`: input `0xFF` (4 bytes), feature `0xFF` (62 bytes), input `0xE2` (62 bytes). Never seen on the wire.
- Vendor `0xFF03`: feature `0xA0` (34 bytes) and `0xA1` (22 bytes).
- Vendor `0xFF01`: **input `0xB0` (7 bytes)**, output `0xB1` (1 byte). Output reports were never sent.

## What does NOT signal a headset

- **USB or ALSA hot-plug events.** `udevadm monitor` showed nothing on connect or disconnect; the dongle stays enumerated.
- **Feature reports `0xA0`, `0xA1`, `0xFF`.** Read with `GET_FEATURE`, with the headset off and on: no difference
  (`0xA0`/`0xFF` returned `ff 01 00…`, `0xA1` zeros; the very first `0xA0` read returned stale-looking text).
- **A direct "current state" read.** `GET_REPORT(Input, 0xB0)` is refused (the dongle stalls, `EPIPE`) three times out of three.
- **The audio stream.** Playing a tone into the dongle works whether or not the headset is linked; the PCM
  stream stays in `RUNNING` and never stalls.
- **A heartbeat.** With the headset on, close to the dongle and nothing happening, the dongle sent **no report for
  five minutes** (`research/captures/pulse_0d5e_close_range_quiet.log`, 65.7 s to 365.7 s).

## What DOES signal a headset: input report `0xB0`

The dongle pushes an 8-byte report (ID byte plus 7 data bytes) on the interrupt-IN endpoint **when something
changes**, and otherwise stays silent. Read it with a plain `read()` on the `hidraw` node. It is an event
stream, not something to poll.

```text
b0 | b1 | b2 | b3 | b4 | b5 | b6 | b7
```

| Byte | Meaning | Evidence |
|---|---|---|
| `b5` | **which event produced this report** | `0x59`/`0x5a`/`0x5b` link events (below); `0x11` volume +, `0x12` volume −, `0x13` Game button, `0x14` Chat button, `0x15` mic switch |
| `b4` | flags | bit `0x02` set (`ef`) = **mic muted**, clear (`ed`) = mic on; bits `0x04` and `0x08` clear in some link events (`e9`, `e1`, `e5`), not decoded |
| `b2` | Game/Chat balance, `0x00`–`0x64` | Chat button lowers it by `0x0a` per press (`64`→`5a`→`50`→`46`→`3c`); the Game button raises it (at the maximum it still sends a report) |
| `b7` | headset volume, `0x00`–`0x3c` in steps of `0x0a` | volume + went `0a`→`14`→`1e`→`28`→`32`; volume − went back down |
| `b1` | coarse volume band 0–3 | follows `b7`: `0a`,`14` → 1; `1e`,`28` → 2; `32`,`3c` → 3; `00` → 0 |
| `b3`, `b6` | constant within a session | `b6` is always `0x11`; `b3` was `0x64` or `0x50`, meaning unknown |

Link events (`b5`):

- **Switch-on** sends two reports 0.2 s apart: `… ed 59 …` then `… ed 5a …`.
- **Switch-off** sends two reports 0.2 s apart: `… e9 59 …` then `… e1 5b …`.
- **A dropped link** (out of range, or a glitch) sends `… e5 5b …`; the reconnect then sends the `ed 59` / `ed 5a` pair again.
- So `0x5a` means "linked", `0x5b` means "link lost", and `0x59` is a step in between.
- The first pair after switch-on also carries the headset's **current** volume (`b7`), balance (`b2`) and mic state (`b4`).
- The monitor (sidetone) switch sends **nothing**; it is handled inside the headset.

The full guided capture is `research/captures/pulse_0d5e_buttons.log` (made with `research/tools/button_map.py`).

## Timing

Reports arrive within about a second of the action. Switch-on and switch-off each produced their pair
every time in the close-range runs (5 switch-ons, 4 switch-offs, all with the expected pair, `b5` last `0x5a` after on and `0x5b` after off).

## Caveats and open questions

- **The state at start-up is unknown.** The dongle never reports unprompted, and the current state cannot be read.
  A program started while the headset is already on learns nothing until the next event (any button, mute, volume,
  or link change counts). This is the main limit of the support: until the first event the program treats the dongle as "no headset".
- **Weak links flap.** At a distance the link flaps (`5b` then `59`/`5a` every few seconds,
  `pulse_0d5e_out_of_range.log`). Short drops of about half a second produced reports; slight glitches produced none.
  A debounce is needed, and a flapping headset will look like "disconnected" part of the time.
- Two early switch-offs showed no pair. Both had a `5b` just before, so the link had already dropped; they match the rule.
- The rule did not match one switch-on in a first marked capture made at a distance (`b5 = 5b` just after
  switching on). I think the link was flapping, but did not confirm it.
- `b3` (`0x64` vs `0x50`), the low bits of `b4`, and the `0xE2`/`0xFF` vendor reports are unexplained.
- Only one headset was tried; a different PULSE model may differ. Windows was not tested: HID input-report reads
  there use a different API, and the program's existing HID code only reads feature reports.
- Microphone stream activity was **not** examined (it would mean opening the mic); it might give a start-up check.

## Detection rule

Implemented in [`src/pulse.rs`](../src/pulse.rs):

```text
event b5 == 0x5a            -> connected
event b5 == 0x5b            -> disconnected, but only if no 0x5a follows within 2 s (grace)
event b5 in 0x11..=0x15     -> connected (a button report only comes from a linked headset)
before any event            -> unknown, counted as "no headset" (the switcher does not switch)
```

The 2 s grace exists because a weak link flaps (`0x5b` then `0x59`/`0x5a` a few seconds later) and switching
the output twice for a flicker is worse than waiting; `--pulse-grace-ms` changes it. Several dongles at once
are handled by the switcher (newest connected headset wins), not here.

## Method and tools

- Passive reads of `/dev/hidraw*` as root, no writes. `GET_FEATURE` only for the declared feature IDs.
- `research/tools/hidsniff.py <hidraw>` for unmarked sniffing; `research/tools/button_map.py <hidraw> <log>` runs
  the guided capture (one instruction per control, SPACE ends a step, reports are filed under the step, so
  your reaction time does not matter). `research/tools/beep.py` plays a tone through the dongle's playback device.
- Marker-key captures made it clear that pressing a key *after* the action lags by 1–6 s; guided steps fixed that.
- The other tools (`hidfeat.py`, `headset_watch.py`, `peek.py`) are hard-wired to the PlayStation Link adapter's IDs.
- Captures: `research/captures/pulse_0d5e_*.log` hold only report bytes and key labels. The `0xB0` reports are
  state values with no serial-like bytes, so nothing is redacted.
