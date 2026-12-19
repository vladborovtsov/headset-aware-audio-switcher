# PlayStation Link adapter — observations

Reverse-engineering notes for the Sony **PlayStation Link Adapter** (USB `054c:0ecc`),
gathered on 2026-12-19 from a Linux host with the adapter plugged in and two headsets:
**PULSE Explore** (true-wireless earbuds, each ear can connect on its own) and
**PULSE Elite** (over-ear, single link).

Everything here was observed on **one adapter, firmware `bcdDevice 1.43`**. Nothing was
captured on Windows, and nothing was decoded from Sony documentation — the meanings below
are inferred from before/after comparisons. Treat them as observations, not a spec.

## Why this exists

The adapter enumerates as a USB audio device the moment it is plugged in, whether or not a
headset is paired to it, so Windows makes it the default output straight away. The goal of
`headset-aware-audio-switcher` is to make it the default output only while a headset is actually connected.
That needs a way to tell "adapter present" from "headset present" — this document is how we
found one.

## The adapter on USB

| Item | Value |
|---|---|
| IDs | `054c:0ecc`, manufacturer "Sony Interactive Entertainment" |
| Speed / power | Full Speed (12 Mbps), bus powered, 100 mA |
| Configurations | 2 (the kernel uses configuration 1) |
| Interfaces | 4: three audio (control + two streaming), one HID |
| Playback stream | interface 2, endpoint `0x0c` OUT, S16_LE, **stereo**, 8–48 kHz |
| Capture stream | interface 1, endpoint `0x8c` IN, S16_LE, **mono**, 8–48 kHz |
| HID | interface 3, endpoints `0x01` OUT / `0x81` IN, interrupt, 64 bytes, interval 6 |
| Linux drivers | `snd-usb-audio` (audio), `hid-generic` (HID, no input node, `hidraw` only) |

The audio side exposes **no mixer controls at all** (`/proc/asound/card2/usbmixer` is empty),
so there is no jack-detect, mute or volume entry to watch. It does not change when a headset
connects.

## What does NOT signal a headset

- **HID interrupt-IN reports.** Sniffed `/dev/hidraw0` for 90 s idle, during headset
  connect/disconnect, and while playing audio through the adapter: zero reports.
- **USB or ALSA hot-plug events.** `udevadm monitor` showed nothing when a headset connected
  or disconnected; the adapter stays enumerated throughout.
- **Audio endpoint changes.** Playback and capture endpoints look identical with and without
  a headset.

So there is no push notification. The adapter has to be **polled**.

## What DOES signal a headset: feature reports

The HID descriptor (827 bytes) is entirely vendor-defined: usage pages `0xFF00`, `0xFF01`,
`0xFF03`, no standard usages. It declares input/output/feature reports `0xF0`–`0xF3` and a
large block of feature reports `0x80`–`0xFF` (the usual Sony "feature report" style).

`GET_FEATURE` (read only) works on 59 report IDs. Reads never wrote anything to the adapter.

| Report | Size | Notes |
|---|---|---|
| `0x80` | 36 | contains the string `en-US` |
| `0x81` | 34 | zeros |
| **`0x82`** | 34 | **headset state — the useful one** |
| `0x84` | 2 | `84 00` |
| `0xA0`–`0xAF` | 63 | **`0xA0` holds the connected headset's name**, rest zeros |
| `0xB0` | 64 | readable only while a headset is known; stalls otherwise |
| `0xC0`–`0xCF` | 63 | `0xC0` repeats the name |
| `0xD0`–`0xD7` | 22 | `0xD0` has a few non-zero bytes; cleared when the headset is gone |
| `0xD8`–`0xDF` | 64 | `0xD8` contains `Standard`; cleared when the headset is gone |
| `0xF0`, `0xF1`, `0xF5`, `0xFA` | 14 / 256 / 4 / 4 | mostly zeros |
| **`0xF9`, `0xFF`** | 64 | **change on every read** (nonce / random string) — ignore |

Raw captures are in [`../research/captures/`](../research/captures/). Reports `0xb0`, `0xd0`,
`0xf9` and `0xff` are zeroed there because they hold values specific to one adapter.

### Report `0x82` — the state machine

Report layout is `[report id, b1, b2, 0x0f, 0, …]`. Only `b1` and `b2` changed.

| State | `b1` `b2` | Name in `0xA0` | `0xB0` |
|---|---|---|---|
| Nothing connected | `00 00` | empty | read fails |
| Headset connected | `01 10` or `01 30` (see below) | model name | readable |
| Headset just dropped | `01 20` | still the name | readable |
| A few seconds later | `00 00` | empty | read fails |

### Timing

Connect (4 runs, both headsets): the name in `0xA0` appears first, then `0x82` becomes
`01 10`/`01 30` **270 ms, 270 ms, 540 ms and 5.8 s later** (poll interval 250 ms). So the name
appearing is *not* the same as connected — only the `0x82` flags are used. Disconnect:
`0x82` changes to `01 20` straight away, and everything clears to `00 00` later. The clear
delay was not measured precisely: it was under ~20 s in the runs where it was captured, and
`01 20` was still present 2 s after power-off in the Elite run.

Polling every 250 ms catches every transition seen.

### Pulse Elite

Same pattern as a single Explore ear, only the name differs:

```
 25.69 s  00 00  name = "PULSE Elite"     (name appears)
 25.96 s  01 10  name = "PULSE Elite"     (connected)
100.56 s  01 20  name = "PULSE Elite"     (turned off)
 <few s>  00 00  name = ""                (cleared)
```

A later run with the Rust tool (`headset-aware-audio-switcher monitor`) differed in two ways:

```
 98.6 s   00 00  name = "PULSE Elite"     (name appears)
104.4 s   01 30  name = "PULSE Elite"     (connected — 0x30 this time, 5.8 s after the name)
110.7 s   01 20  name = "PULSE Elite"     (turned off)
```

The Elite is a single-link headset, yet it read `0x30` here and `0x10` earlier, so the
`0x30` value does **not** reliably mean "two ears".

### Pulse Explore (earbuds)

| Test (each started from "both in case" = `00 00`) | `0x82` `b1 b2` |
|---|---|
| Left ear alone | `01 10` |
| Right ear alone (confirmed by ear: only a right-channel beep was audible) | `01 10` |
| Both ears, after resetting through the case | `01 30` |
| Left removed again, right still playing | `01 30` for 12+ s |

So `b2` is **not** a left/right pair: either ear alone reads `0x10`. Both ears read `0x30`,
which first looked like an ear count — but the single-link Elite also read `0x30` in a later
run, so that interpretation does not hold. Only bit `0x10` is used.

Audio playback does not change `0x82`: beeps played through the adapter left `01 10`
unchanged.

## Caveats and open questions

- **Bit `0x20` is unexplained.** It showed up alone (`01 20`) in the "just dropped" phase,
  and together with `0x10` (`01 30`) with both Explore ears and in one Elite run, but the
  Elite also connected as plain `01 10`. Ear or link counting from it is not possible.
- **One ear leaving a pair does not clear `0x20`.** After dropping the left ear from a
  connected pair the adapter kept reporting `01 30` for the whole 12 s observed. Either the
  update is slow or the bit is sticky until the link resets. Not measured further. This does
  not affect "is any headset connected".
- **Contents of `0xB0`, `0xD0`, `0xF1` etc. are not decoded.** `0xB0` has bytes that differ
  between connected and just-dropped (offsets 39 and 56), possibly signal quality or a
  counter. Not needed for detection.
- **Single unit, single firmware.** Other firmware revisions may differ.
- **Left/right audio channel dropout was a headset seating issue**, not the adapter: the
  right ear initially did not connect until both ears were reset through the case.

## Detection rule used by the daemon

```text
connected  =  report 0x82 readable  &&  b1 == 0x01  &&  (b2 & 0x10) != 0
```

- Poll `0x82` (and `0xA0` for the name) every 250 ms.
- Require two identical consecutive samples (~0.5 s) before acting.
- A read error (adapter unplugged, device not found) counts as "not connected".

## Method and tools

Scripts used for the research are kept in [`../research/tools/`](../research/tools/)
(Python 3, no dependencies, Linux, need `sudo` for `/dev/hidrawN`):

| Script | Purpose |
|---|---|
| `hidsniff.py` | passive read of `hidraw` interrupt-IN reports (always silent here) |
| `hidfeat.py` | dump all readable feature reports to JSON; `diff` two dumps |
| `headset_watch.py` | poll `0x82`/`0xA0`/`0xB0` and print state changes with timestamps |
| `peek.py` | one-shot state read |
| `beep.py` | play a test tone straight through the ALSA PCM device (no alsa-lib), per channel |

Other things tried: `lsusb -v`, `/proc/asound/card2/*`, `udevadm monitor`. `usbmon`, raw USB
(`libusb`) and `dmesg` were not available without root and were not needed.

## Windows notes

- The HID interface has **several top-level collections** (vendor usage pages `0xFF03`,
  `0xFF00`, `0xFF01`). Windows exposes each as a separate HID device path. The feature
  reports `0x80`–`0xFF` above are expected to live in the `0xFF01` / usage `0x20` collection;
  the daemon tries every `054c:0ecc` HID path and uses the first one that answers `0x82`.
- `HidD_GetFeature` on Windows requires the buffer to be exactly the collection's feature
  report length; on Linux the kernel returned the per-report size. The daemon tries buffer
  sizes 64, 65, 36 and 256 until one works.
- The Windows default-output switch uses the undocumented `IPolicyConfig` COM interface
  (same one SoundSwitch/NirCmd use). It has been stable since Windows 7 but is not an
  official API.

### Result of the first Windows run

Run with the first Windows build (then named `psaudio-switch.exe`; hidapi native backend) on the author's Windows PC with a
PULSE Elite: the adapter's `0x82`/`0xA0` reports were readable, `01 10` appeared on connect
(1 s after the name) and `01 20` on power-off, matching the Linux captures, and the default
output moved to the adapter on connect and was restored afterwards. The multi-collection
concern above did not prevent reading. Which HID path and buffer length it used was not logged.
