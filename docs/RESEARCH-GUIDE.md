# Researching a new dongle by hand

How to find out whether (and how) a USB headset dongle or controller reveals "a headset is connected
now", on Linux, before writing any detector code. This is the method that worked for the PlayStation
Link adapter; the findings for that device are in [`OBSERVATIONS.md`](OBSERVATIONS.md). The
procedure was reconstructed from that work, so treat it as a starting point and improve it.

The goal is always the same: a **cheap, read-only signal** that flips when a headset connects or
disconnects, observable without touching the audio path.

## Ground rules

- **Read only.** Use `GET_FEATURE`, passive `read()` on `hidraw`, `lsusb`, `/sys`, `/proc`, `udevadm`.
  Do **not** send `SET_FEATURE`, output reports or vendor commands to a device you do not understand:
  a wrong write can change its settings or firmware state. If a write ever becomes necessary, say so
  explicitly and test on a device you can afford to lose.
- **Observe, do not decompile.** Findings come from watching the device through its standard USB/HID
  interface. Do not use vendor software, firmware images or documentation, and do not copy them.
- **Write down every state change you make** (timestamp + what you did) while capturing, so
  captures can be matched to actions later.
- **Redact before committing** (see [Privacy of captures](#privacy-of-captures)).
- Run with `sudo` only where the device nodes need it (`/dev/hidrawN`). Nothing here needs root otherwise.

## What you need

- A Linux machine with the dongle plugged in; `python3`; `lsusb` (usbutils); `udevadm`.
- The headset(s), with the ability to turn them on and off on request, and to connect one side/part
  of a multi-part headset if it has one.
- The tools in [`../research/tools/`](../research/tools/). They are **hard-wired to the PlayStation Link
  adapter** (`HID_ID=0003:0000054C:00000ECC` in `hidfeat.py`, `headset_watch.py`, `hidsniff.py`; the
  string is in `find_hidraw()`). For another device change that constant in the three files (or pass
  the `hidraw` node explicitly where the script accepts one). `peek.py` reuses `headset_watch.py`.

## Procedure

### 1. Identify the device

```bash
lsusb                              # find the VID:PID
sudo lsusb -v -d VVVV:PPPP         # interfaces, endpoints, speed, power
cat /proc/asound/cards             # does it appear as a sound card?
grep -l "VVVV" /sys/class/hidraw/hidraw*/device/uevent   # which hidrawN, if any
```

Record: IDs, number of interfaces, which are audio / HID / vendor-specific, endpoint addresses and
types, which kernel drivers bind them. Note whether it enumerates **with no headset connected**: the
whole point of this project is dongles that do.

### 2. Look for the easy signals first

Do these with the headset **off, then on, then off**, and note whether anything changes:

```bash
udevadm monitor --udev --property           # hot-plug / change events
ls /proc/asound/cardN/ ; cat /proc/asound/cardN/usbmixer   # mixer controls (jack, mute, volume)
amixer -c N contents                        # same, via ALSA
ls /dev/input ; cat /proc/bus/input/devices # input devices (buttons, jack switches)
```

If the device exposes a jack/switch/input node, use that and stop here. For the PlayStation Link
adapter none of them changed, which is why it needed polling.

### 3. Read the HID report descriptor

```bash
sudo cat /sys/class/hidraw/hidrawN/device/report_descriptor | xxd
```

Note usage pages (a vendor page like `0xFF00` means no standard meaning), and which input / output /
feature report IDs are declared. Feature reports are what can be polled without the device sending
anything.

### 4. Sniff interrupt-IN reports passively

```bash
sudo python3 research/tools/hidsniff.py /dev/hidrawN
```

Leave it running through: idle for ~90 s, headset on, headset off, audio playing through the dongle.
If reports appear when the headset changes, you are done with discovery: that is a push signal. If it
stays silent (as the PlayStation Link adapter did), continue.

### 5. Dump all readable feature reports, per state

```bash
sudo python3 research/tools/hidfeat.py disconnected_a     # writes hidfeat_disconnected_a.json in the current directory
# turn the headset on, wait until it is really connected (you hear it / its LED), then:
sudo python3 research/tools/hidfeat.py connected_a
python3 research/tools/hidfeat.py diff disconnected_a connected_a
```

Rules for useful captures:

- One file per **state**, labelled by state, and **at least two captures per state** (`_a`, `_b`),
  taken at different times. A byte that differs between `connected_a` and `connected_b` is noise,
  not signal.
- **Ignore reports that change on every read** (nonces, counters, random strings). For the
  PlayStation Link adapter that was `0xF9` and `0xFF`.
- Some reports stall (`EPIPE`/`EIO`) in some states. That is data too: "readable only while a
  headset is known" is itself a signal.
- Look at printable strings: a **headset name** in a report is usually the clearest indicator.

### 6. Narrow it down and poll live

Pick the few reports that differ between states and watch them in real time:

```bash
sudo python3 research/tools/headset_watch.py 0.25     # poll every 250 ms, print changes with timestamps
sudo python3 research/tools/peek.py                   # one-shot read
```

Adjust the script's report IDs and labels to your findings. Then do the full state matrix
(below) while this runs and keep the output.

### 7. Run the state matrix

Do each transition several times, in different orders, and record the timestamp and what you did:

| Situation | Why |
|---|---|
| no headset → connected → no headset | the basic signal, and the delay in each direction |
| the same, 3+ times, different pauses | separates a real signal from timing luck |
| each distinct headset model you own | firmware/headset differences (one model's value was not another's) |
| multi-part headsets: part A alone, part B alone, both | tests whether the signal counts parts or only "any" |
| removing one part from a connected pair | does the value stay (sticky) or update |
| headset powered off vs out of range vs unplugged dongle | what "disconnected" looks like in each case |
| dongle unplugged and replugged with the headset already on | start-up case; the program must decide correctly with no edge to see |

Measure **delays**: a name or flag can change well before or after the other (0.27–5.8 s was seen
between the name appearing and the flags flipping). The delay decides the debounce and tells you
which field is the authoritative one.

### 8. Check audio paths if channels are in doubt

```bash
python3 research/tools/beep.py <card> 880 0.4 1 [l|r|lr]   # plays through ALSA's PCM device, no extra software
```

Useful to confirm which headset parts are really connected (it caught a headset that had only one
side connected, which looked like a detection failure but was not). `beep.py` takes an optional
fifth argument to play on one side only (`l`, `r` or `lr`; the default is both).

### 9. Decide the rule and test it against counter-examples

Write the rule as a one-line boolean over the report bytes, for example
`connected = report 0x82 readable && b1 == 0x01 && (b2 & 0x10) != 0`. Then try to **break it**:
does it say "connected" in any of the situations above where no headset is usable, or "not
connected" when one is? Do not claim a meaning for a bit that you only saw in one context. (A claim
that a bit counted earbuds was wrong: another headset showed the same value.) Mark unexplained bits
as unexplained.

## Traps seen on the first device

- **Meaning guessed from one context.** `0x20`/`0x30` looked like "two ears" until a one-piece
  headset showed `0x30` too. Re-test any hypothesis on every headset you have.
- **Cached state.** The name can stay for seconds after the link drops, with the flags already
  cleared (and the reverse on connect). Use the flag that matches the behaviour you care about, and
  debounce.
- **`0xB0` stalling** when no headset is known: do not treat a read error as "the program is broken";
  here it was information. But do treat an unreadable *adapter* as a separate state (not plugged in)
  from "no headset".
- **Headset seating problems look like detection problems** (one ear not connecting). Check with
  audio, and reset the headset, before blaming the device.
- **Default-device behaviour is Windows' job, not the dongle's**: it enumerates as an audio device
  whether or not a headset is paired. Detection must come from HID, not from the audio endpoint.
- **A poll of the wrong thing can wake or disturb the device.** Stay with `GET_FEATURE` of IDs the
  descriptor declares; do not probe undeclared IDs in a loop.

## Privacy of captures

Feature reports can contain **serial-number-like strings and random-looking per-unit data**. Before
anything goes into the repository:

1. Keep the raw files in `research/captures.private/` (git-ignored).
2. Copy them to `research/captures/` with every report you do not need **zeroed but with its
   length and ID kept** (the PlayStation Link captures zero `0xb0`, `0xd0`, `0xf9`, `0xff`).
3. State in `research/captures/README.md` which reports were zeroed and why. Nothing in the findings
   may depend on the zeroed bytes.
4. Keep names of your own machines, accounts and folders out of logs and notes.

## From findings to code

Today the detector is specific to the PlayStation Link adapter: [`src/headset.rs`](../src/headset.rs)
(`decode`, `read_state`) behind the `FeatureSource` trait, opened by [`src/hid_win.rs`](../src/hid_win.rs)
(Windows) and [`src/hid_linux.rs`](../src/hid_linux.rs). The poller ([`src/poller.rs`](../src/poller.rs))
and policy ([`src/switcher.rs`](../src/switcher.rs)) are device-independent. Which output is "the
adapter" is matched by device **name** (`--adapter-name`).

A second device family means a small detector for it (what to read, how to decide "connected", its
VID:PID), selected alongside the existing one. That abstraction is planned, not built; design it when
the first real second device exists, using these findings. In the meantime:

1. Add `docs/OBSERVATIONS-<device>.md` from the template below, with the evidence.
2. Put the connected rule in a pure function with tests built from the captured bytes (as
   `headset.rs` does), so it can be tested without the hardware.
3. Test on Windows too: HID access can differ (some interfaces are not openable, the report ID is
   handled differently, handles must be re-opened after errors). The first Windows run of the
   existing detector needed several buffer sizes and re-enumeration to be reliable.
4. Update the README (supported devices) and `AGENTS.md` if a rule changes.

## Template: `docs/OBSERVATIONS-<device>.md`

```markdown
# <Device> — observations

## Why this exists / hardware tested
Device, USB IDs, headset models, firmware if known, OS and kernel.

## The device on USB
Table: speed, interfaces, endpoints, drivers (output of step 1).

## What does NOT signal a headset
Each easy signal tried (step 2, 4) and what it showed.

## What DOES signal a headset
Report IDs, sizes, byte meanings that are established, and the evidence
(captures in research/captures/, which states were compared).

## Timing
Delay on connect and on disconnect, measured how many times.

## Caveats and open questions
Unexplained bits, sticky values, untested headsets/firmware.

## Detection rule
The one-line boolean, poll interval, debounce.

## Method and tools
Which scripts, what had to change for this device.
```
