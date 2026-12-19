#!/usr/bin/env python3
"""Passive sniffer for the PlayStation Link adapter's HID interface (054c:0ecc).

Reads interrupt-IN reports from /dev/hidrawN and prints a timestamped hex dump,
marking which bytes changed since the previous report with the same report ID.
Read-only: it never writes to the device.

Usage:  sudo python3 hidsniff.py [/dev/hidrawN]
"""
import glob, os, select, sys, time


def find_hidraw():
    for sys_node in glob.glob("/sys/class/hidraw/hidraw*"):
        uevent = open(os.path.join(sys_node, "device/uevent")).read()
        if "HID_ID=0003:0000054C:00000ECC" in uevent:
            return "/dev/" + os.path.basename(sys_node)
    sys.exit("PlayStation Link adapter not found")


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else find_hidraw()
    fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
    print(f"listening on {path} (Ctrl-C to stop)", flush=True)
    last = {}
    t0 = time.monotonic()
    try:
        while True:
            select.select([fd], [], [])
            try:
                data = os.read(fd, 4096)
            except BlockingIOError:
                continue
            except OSError as e:  # device unplugged
                print(f"read error: {e}")
                break
            if not data:
                continue
            rid = data[0]
            prev = last.get(rid)
            last[rid] = data
            cells = []
            for i, b in enumerate(data):
                changed = prev is not None and i < len(prev) and prev[i] != b
                cells.append(f"[{b:02x}]" if changed else f" {b:02x} ")
            print(f"{time.monotonic() - t0:9.3f}s id=0x{rid:02x} len={len(data):3d} "
                  + "".join(cells), flush=True)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
