#!/usr/bin/env python3
"""Guided, passive capture for a HID device that streams input reports (a gamepad-style dongle).
Read-only: the hidraw node is opened O_RDONLY and nothing is ever written to the device.
It survives the device disappearing and coming back (a dongle that enumerates only while its
peripheral is on): it looks the node up again by USB id and logs GONE / BACK.
For every step you do the action and press SPACE (s = skip, q = quit). While a step runs, any byte
that changes (apart from bytes that were noisy during the first, idle step) is logged with its time;
at the end a summary lists per step the report rate and the values seen at each byte offset.
Usage: sudo python3 stream_map.py <vid:pid hex, e.g. 0e6f:024a> logfile [rawfile]
"""
import glob, os, select, sys, termios, time, tty
from collections import OrderedDict, defaultdict

vidpid, logpath = sys.argv[1].lower(), sys.argv[2]
rawpath = sys.argv[3] if len(sys.argv) > 3 else None
VID, PID = (int(x, 16) for x in vidpid.split(":"))
if not sys.stdin.isatty():
    sys.exit("needs an interactive terminal")

STEPS = [
    ("idle-on", "Guitar is ON and linked. Do NOTHING and keep it still for 10 seconds, then SPACE."),
    ("headset-plug", "If the guitar has a headphone jack: plug a wired headset into it, wait 3 s, then SPACE. (s = skip)"),
    ("headset-unplug", "Unplug the headset from the jack, wait 3 s, then SPACE. (s = skip)"),
    ("headset-plug-2", "Plug the headset in again, wait 3 s, then SPACE. (s = skip)"),
    ("headset-unplug-2", "Unplug it again, wait 3 s, then SPACE. (s = skip)"),
    ("strum", "Strum down 3 times, then up 3 times, one second apart, then SPACE."),
    ("buttons", "Press each fret / face button once, the PS button once, and move the whammy bar, then SPACE."),
    ("guitar-off", "Switch the guitar OFF. Wait 10 s (the dongle may disappear from USB), then SPACE."),
    ("guitar-on", "Switch the guitar ON. Wait until it is linked again (up to ~15 s), then SPACE."),
    ("idle-on-2", "Do NOTHING for 10 seconds, then SPACE."),
    ("guitar-off-2", "Switch the guitar OFF again. Wait 10 s, then SPACE (last step)."),
]

t0 = time.monotonic()
logf = open(logpath, "w")
rawf = open(rawpath, "w") if rawpath else None
def emit(s):
    line = f"{time.monotonic()-t0:8.3f}s {s}"
    print(line + "\r", flush=True); logf.write(line + "\n"); logf.flush()

def find_node():
    want = f"HID_ID=0003:{VID:08X}:{PID:08X}"
    for p in glob.glob("/sys/class/hidraw/hidraw*"):
        try:
            if any(l.strip().upper() == want for l in open(p + "/device/uevent")):
                return "/dev/" + os.path.basename(p)
        except OSError:
            pass
    return None

def open_dev():
    n = find_node()
    if not n: return None
    try: return os.open(n, os.O_RDONLY | os.O_NONBLOCK)
    except OSError: return None

fd = open_dev()
emit("device " + ("open" if fd is not None else "NOT PRESENT"))
old = termios.tcgetattr(sys.stdin); tty.setcbreak(sys.stdin.fileno())
noisy = set()
prev = None
stats = OrderedDict()   # step -> dict(n, first, last, values{off:set})
def new_stats(): return {"n": 0, "t0": time.monotonic(), "t1": None, "vals": defaultdict(set), "gone": 0, "back": 0}
last_probe = 0.0
try:
    for k, (sid, text) in enumerate(STEPS, 1):
        st = stats[sid] = new_stats()
        emit(f"=== STEP {k}/{len(STEPS)} [{sid}]: {text}")
        while True:
            if fd is None and time.monotonic() - last_probe > 0.25:
                last_probe = time.monotonic()
                fd = open_dev()
                if fd is not None:
                    st["back"] += 1; prev = None; emit(f"[{sid}] DEVICE BACK")
            rl = [sys.stdin] + ([fd] if fd is not None else [])
            r, _, _ = select.select(rl, [], [], 0.1)
            if fd is not None and fd in r:
                try:
                    b = os.read(fd, 256)
                except BlockingIOError:
                    b = b""
                except OSError as e:
                    os.close(fd); fd = None; st["gone"] += 1; emit(f"[{sid}] DEVICE GONE ({e.strerror})"); b = b""
                if b:
                    now = time.monotonic()
                    st["n"] += 1; st["t1"] = now
                    for i, v in enumerate(b):
                        if len(st["vals"][i]) < 9: st["vals"][i].add(v)
                    if rawf: rawf.write(f"{now-t0:.4f} {b.hex()}\n")
                    if prev is not None and len(prev) == len(b):
                        ch = [i for i in range(len(b)) if b[i] != prev[i]]
                        if sid == "idle-on": noisy.update(ch)
                        else:
                            ch = [i for i in ch if i not in noisy]
                            if ch: emit(f"[{sid}] id={b[0]:02x} " + " ".join(f"b{i}:{prev[i]:02x}>{b[i]:02x}" for i in ch))
                    prev = b
            if sys.stdin in r:
                c = sys.stdin.read(1)
                if c == " ": emit(f"--- step [{sid}] done"); break
                if c == "s": emit(f"--- step [{sid}] skipped"); break
                if c == "q": raise KeyboardInterrupt
except KeyboardInterrupt:
    emit("quit requested")
finally:
    termios.tcsetattr(sys.stdin, termios.TCSADRAIN, old)
    emit(f"noisy offsets during idle (ignored in live lines): {sorted(noisy)}")
    emit("=== SUMMARY: per step: reports, rate, gone/back, offsets whose value set differs from idle-on ===")
    base = stats.get("idle-on")
    for sid, st in stats.items():
        dur = (st["t1"] - st["t0"]) if st["t1"] else 0
        rate = st["n"] / dur if dur > 0 else 0
        diffs = []
        if base and sid != "idle-on":
            for i, vs in sorted(st["vals"].items()):
                if i in noisy: continue
                bv = base["vals"].get(i, set())
                if vs != bv: diffs.append(f"b{i}:{{{','.join(f'{v:02x}' for v in sorted(vs))}}}")
        emit(f"[{sid}] reports={st['n']} rate={rate:.0f}/s gone={st['gone']} back={st['back']} " + " ".join(diffs))
    emit("done")
