#!/usr/bin/env python3
"""Guided, passive button mapping for a HID headset dongle. Opens the hidraw node read-only and
never writes to the device. For every step it shows an instruction; you do the action, then press
SPACE. Every report that arrives between the instruction and SPACE belongs to that step, so your
reaction time does not matter. Keys: SPACE = step done, s = skip step, q = quit.
Usage: sudo python3 button_map.py /dev/hidrawN logfile
Written for the PULSE wireless headset dongle (054c:0d5e); edit STEPS for other headsets.
"""
import os, select, sys, termios, time, tty
from collections import OrderedDict

hidpath, logpath = sys.argv[1], sys.argv[2]
if not sys.stdin.isatty():
    sys.exit("needs an interactive terminal (ssh -t ... or a normal ssh session)")

STEPS = [
    ("idle-off",   "Headset is OFF. Do NOTHING for 10 seconds, then press SPACE."),
    ("power-on",   "Switch the headset ON. Wait until it is connected (you hear the connect sound), then SPACE."),
    ("idle-on",    "Do NOTHING for 15 seconds, then SPACE."),
    ("game-btn",   "Press the GAME button 4 times, a second apart. Then SPACE."),
    ("chat-btn",   "Press the CHAT button 4 times, a second apart. Then SPACE."),
    ("vol-up",     "Press VOLUME + 4 times, one click at a time, a second apart. Then SPACE."),
    ("vol-down",   "Press VOLUME - 4 times, one click at a time, a second apart. Then SPACE."),
    ("mic-mute",   "Switch the MIC to muted (off) ONCE, wait 3 s. Then SPACE."),
    ("mic-unmute", "Switch the MIC back on ONCE, wait 3 s. Then SPACE."),
    ("mic-mute-2", "Switch the MIC off again, wait 3 s. Then SPACE."),
    ("mic-unmute-2","Switch the MIC on again, wait 3 s. Then SPACE."),
    ("monitor-on", "Switch MONITOR (mic sidetone) ON ONCE, wait 3 s. Then SPACE."),
    ("monitor-off","Switch MONITOR OFF ONCE, wait 3 s. Then SPACE."),
    ("monitor-on-2","Switch MONITOR ON again, wait 3 s. Then SPACE."),
    ("monitor-off-2","Switch MONITOR OFF again, wait 3 s. Then SPACE."),
    ("power-off",  "Switch the headset OFF. Wait 10 s. Then SPACE."),
    ("power-on-2", "Switch the headset ON again, wait until connected, then SPACE."),
    ("power-off-2","Switch the headset OFF again. Wait 10 s. Then SPACE (this is the last step)."),
]

t0 = time.monotonic()
logf = open(logpath, "w")
def emit(s):
    line = f"{time.monotonic()-t0:8.3f}s {s}"
    print(line + "\r", flush=True); logf.write(line + "\n"); logf.flush()

hid = os.open(hidpath, os.O_RDONLY | os.O_NONBLOCK)      # read-only: nothing can be sent to the device
old = termios.tcgetattr(sys.stdin); tty.setcbreak(sys.stdin.fileno())
seen = OrderedDict()          # step -> OrderedDict(report hex -> count)
last = {}                     # report id -> previous bytes
cur = None

def diff(prev, b):
    if prev is None or len(prev) != len(b): return ""
    ch = [f"b{i}:{prev[i]:02x}>{b[i]:02x}" for i in range(len(b)) if prev[i] != b[i]]
    return "  changed " + " ".join(ch) if ch else "  (same)"

try:
    for n, (sid, text) in enumerate(STEPS, 1):
        cur = sid; seen[sid] = OrderedDict()
        emit(f"=== STEP {n}/{len(STEPS)} [{sid}]: {text}")
        while True:
            r, _, _ = select.select([hid, sys.stdin], [], [], 0.25)
            if hid in r:
                try: b = os.read(hid, 256)
                except BlockingIOError: b = b""
                if b:
                    h = b.hex(" ")
                    seen[sid][h] = seen[sid].get(h, 0) + 1
                    emit(f"[{sid}] REPORT {h}{diff(last.get(b[0]), b)}")
                    last[b[0]] = b
            if sys.stdin in r:
                k = sys.stdin.read(1)
                if k == " ": emit(f"--- step [{sid}] done"); break
                if k == "s": emit(f"--- step [{sid}] skipped"); break
                if k == "q": raise KeyboardInterrupt
except KeyboardInterrupt:
    emit("quit requested")
finally:
    termios.tcsetattr(sys.stdin, termios.TCSADRAIN, old)
    emit("=== SUMMARY (distinct reports per step) ===")
    for sid, d in seen.items():
        emit(f"[{sid}] " + ("no reports" if not d else "; ".join(f"{h} x{c}" for h, c in d.items())))
    emit("done")
