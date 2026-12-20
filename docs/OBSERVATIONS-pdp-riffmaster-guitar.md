# PDP RiffMaster guitar dongles (`0e6f:024a` PS4, `0e6f:0249` PS5) — observations

Reverse-engineering notes for the USB dongles of the **PDP RiffMaster Guitar for PS4** and **for PS5** (wireless
guitar controllers with a headphone jack), gathered on 2026-12-20 from a Linux host (kernel 6.12) with one of each
and two wired headsets. Everything here was observed on **one PS4 dongle (`bcdDevice 1.01`) and one PS5 dongle
(`bcdDevice 1.02`)**, read-only,
following [RESEARCH-GUIDE.md](RESEARCH-GUIDE.md). Nothing was captured on Windows and nothing was taken from
vendor documentation; the meanings are inferred from before/after comparisons.

**Status: both supported by the program (`src/pdp.rs`); verified on Linux hardware only, not on Windows.** They
are separate dongle kinds, so both guitars can be on at once.

The text below describes the PS4 model, which was captured first; the PS5 model is in its own section at the
end.

## The "headset" here is whatever is plugged into the guitar's jack

Unlike the Sony dongles there is no wireless headset behind this dongle. The guitar has a 3.5 mm headphone
jack, and the dongle exposes it as a USB headset (audio playback and capture). So "headset connected" means
"a headset is plugged into the guitar". The guitar being switched on or off is a separate, second signal: the
dongle **only exists on USB while the guitar is on**.

## The dongle on USB

| Item | Value |
|---|---|
| IDs | `0e6f:024a`, "PDP RiffMaster Guitar for PS4", manufacturer "Performance Designed Products" |
| Presence | **power-gated**: not on USB with the guitar off; enumerates a few seconds after the guitar is switched on |
| USB version | bcdUSB 2.00, bus powered, 500 mA requested |
| Interfaces | 4: audio control, audio capture, audio playback, HID |
| Playback stream | interface 1, endpoint `0x03` OUT, S16_LE, **stereo**, 48 kHz |
| Capture stream | interface 2, endpoint `0x83` IN, S16_LE, mono, 16 and 48 kHz |
| HID | interface 3, endpoints `0x81` IN / `0x02` OUT, interrupt, 64 bytes, interval 5 |
| Audio terminals | both of type "Headset" (`0x0402`); mixer controls PCM Playback Volume/Switch, Headset Capture Volume/Switch |
| Linux drivers | `snd-usb-audio`, `usbhid` (gamepad) |

The USB serial number string is unique to the unit; it is not recorded here.

HID report descriptor (decoded by hand), a PlayStation-4-gamepad-style layout:

- Gamepad collection (usage page `0x01`, usage `0x05`): **input report `0x01`, 64 bytes**: 4 axes, hat, 14
  buttons, a 6-bit counter field, 2 more axes and a 54-byte vendor block. Output report `0x05` (31 bytes) and
  feature report `0x03` (47 bytes).
- Vendor collections: feature reports `0xE0`, `0xF0`–`0xF3`.

**Output and feature reports were never sent or read**; they probably control rumble/LEDs and pairing or
authentication, which a passive probe has no business touching.

## What signals a headset: input report `0x01`, byte 30

The guitar streams report `0x01` continuously, about **34 reports per second even when nothing is touched**
(measured 33–43/s over several steps). Byte 30 (report id counted as byte 0) is the status:

| Byte 30 | Meaning | Evidence |
|---|---|---|
| `0x00` | nothing plugged into the jack | idle, and after each unplug |
| `0x60` | something is plugged into the jack (a headset with a microphone, and also headphones without one) | capture: two plug and two unplug rounds, each exactly one change; live run of `monitor`: a headset with and one without a microphone both gave `0x60` |

Both a headset with a microphone and one without gave `0x60` (the live `monitor` run is in
`research/captures/pdp_riffmaster_monitor.log`), so the two bits do not tell headphones from a microphone; any value
other than `0x00` was never seen. The program counts any of the bits `0x60` as "plugged in".

Other bytes seen changing while the guitar was used (not needed for detection; meanings are guesses from what
was pressed): byte 5 (`0x0f` released, `0x04` and `0x00` for the two strum directions, higher bits for the fret
buttons), bytes 6 and 7 (more buttons), 46 and 47 (more buttons), 44 (a smooth `0x00`–`0xff` ramp while the
whammy bar was moved) and 1–2 (a smooth ramp too). Byte 45 was the only one noisy while idle.

## Guitar on and off

- **Off:** about 10 s after the guitar is switched off the dongle disappears from USB (`DEVICE GONE`, read error
  `Input/output error`), twice out of twice. Just before, byte 7 bit `0x01` goes high (apparently the PS button used to
  switch it off).
- **On:** the dongle was back within about 10 s of the "switch on" step starting (the exact time was not marked).
  That step averaged 11 reports/s only because the device was missing for part of it; afterwards the stream was
  the usual ~34/s.
- So **presence on USB is also a signal**: it appears and disappears with the guitar. The program gets this
  for free: a dongle that cannot be opened is `unreadable`, which counts as "no headset".

## Timing

A headset plug or unplug showed up in the very next reports (well under 100 ms). The program accepts a change
only after 4 identical reports in a row (about 120 ms) to ride out contact bounce.

## Caveats and open questions

- Only one guitar/dongle was tried, with two headsets (with and without a microphone). Other plug types (a
  microphone-only plug) and other PDP controllers (other product ids) were not tried.
- Bytes 30 values other than `0x00`/`0x60`, the vendor block (bytes 10–63, mostly constant), and what the
  rest of the feature/vendor reports hold are unexplored on purpose.
- Windows: with two guitars in PS4 mode the program followed each headset, matched each guitar to its own audio
  output through the device tree and let the last connected headset win. The PS5 mode, switching a guitar off and
  on while the program runs, and headphones without a microphone were not tried there.
- If a game or another program reads the same collection at the same time, both see the reports; nothing in
  this project sends anything to the device.

## Detection rule

Implemented in [`src/pdp.rs`](../src/pdp.rs):

```text
dongle not on USB           -> no headset (the guitar is off)
report 0x01, byte 30 & 0x60 -> headset plugged in (both models); 4 identical reports in a row to accept a change
```

## The PS5 model (`0e6f:0249`)

Captured the same way (`research/captures/pdp_riffmaster_ps5_guitar.log`, one plug/unplug round pair, strum,
buttons, guitar off and on twice). It is the same design with a different report layout:

- **USB:** `bcdDevice 1.02`, the same four interfaces and endpoints, the same headset-type audio terminals
  (playback stereo 48 kHz, capture mono 16/48 kHz), power-gated the same way (gone about 10 s after switching
  the guitar off: twice out of twice; back within a few seconds of switching it on).
- **HID:** input report `0x01`, 64 bytes, but with 6 axes and 14 more bits in the first bytes (the PS4 model has 4
  and 2 axes), output report `0x02` (47 bytes) and the same feature reports `0xE0`, `0xF0`–`0xF3`. Not touched.
- **Headset flag: byte 30 again**, with a different idle value: **`0x08` with nothing plugged in, `0x68` with a
  headset** (two plug and two unplug rounds, one change each). The bits that change are the same `0x60` as on the
  PS4 model, so the same rule works; the `0x08` bit is constant in this capture and means nothing here.
- **Stream:** about 33–42 reports/s idle. Bytes 12, 13 and 56–63 were noisy while idle; byte 30 was not.
- Not verified: that headphones without a microphone read `0x68` on this model too (they did on the PS4 one),
  and what the other bytes mean.

## Two guitars of the same model

Both guitars can be switched between PS4 and PS5 mode, and in PS4 mode both present `0e6f:024a` (checked with one of
each, then with both in PS4 mode; `bcdDevice` 1.01 and 1.02, so the firmware differs, and the USB serial strings
differ). They enumerate as two USB devices on different hub ports with two hidraw nodes and two sound cards.
Nothing in the HID reports identifies the unit; only the USB device (port, serial) does.

The program therefore listens to **every** unit of a model on its own (`input::run_units`) and reports one merged
state per model (for display) and one "connected" flag per unit (for the switching): a headset on any unit counts
for the model, and each unit's own output is used for its own headset. The unit is the USB device (on Linux its
place in sysfs, e.g. `1-3.2`; on Windows the composite device instance id, which the HID path and the audio output
both lead to through their parent device, `usb_win.rs`). Verified live with both guitars in PS4 mode
(`research/captures/pdp_riffmaster_two_same_model_monitor.log`): each plug and unplug on either guitar showed up as
`headsets on N of 2 units`, and the model stayed connected until the last headset was unplugged. 

## Method and tools

- Passive reads of `/dev/hidraw*` as root, `O_RDONLY`; `lsusb -v` and `/proc/asound` for the rest.
- `research/tools/stream_map.py <vid:pid> <log> [raw]` runs a guided capture: one instruction per action, SPACE
  ends a step, byte changes are logged live (bytes that vary while idle are ignored) and summarised per step; it
  survives the dongle vanishing and coming back. The raw reports go to the git-ignored
  `research/captures.private/` since the vendor block might hold unit-specific bytes.
- Capture: `research/captures/pdp_riffmaster_guitar.log` (byte changes only, no identifying values).
