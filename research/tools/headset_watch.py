#!/usr/bin/env python3
"""Poll the PlayStation Link adapter and report headset connect/disconnect.

Read-only (GET_FEATURE). Observed states of feature report 0x82 so far:
  82 01 30 ..  headset connected   (0xa0 holds its name, 0xb0 readable)
  82 01 20 ..  link just dropped   (name still cached)
  82 00 00 ..  headset gone        (0xa0 name empty, 0xb0 read stalls)
Based on one disconnect only -- treat the labels as provisional.

Usage:  sudo python3 headset_watch.py [interval_seconds=0.25]
"""
import fcntl, glob, os, sys, time


def find_hidraw():
    for node in glob.glob("/sys/class/hidraw/hidraw*"):
        if "HID_ID=0003:0000054C:00000ECC" in open(node + "/device/uevent").read():
            return "/dev/" + os.path.basename(node)
    sys.exit("adapter not found")


def get_feature(fd, rid):
    buf = bytearray(256)
    buf[0] = rid
    n = fcntl.ioctl(fd, (3 << 30) | (len(buf) << 16) | (ord("H") << 8) | 0x07, buf, True)
    return bytes(buf[:n if isinstance(n, int) and n > 0 else len(buf)])


def label(r82, name):
    if r82[1] == 0:
        return "GONE"
    return "CONNECTED" if r82[2] & 0x10 else "LINK-LOST"


def main():
    interval = float(sys.argv[1]) if len(sys.argv) > 1 else 0.25
    fd = os.open(find_hidraw(), os.O_RDWR)
    prev = None
    t0 = time.monotonic()
    print("watching (Ctrl-C to stop)", flush=True)
    try:
        while True:
            r82 = get_feature(fd, 0x82)
            name = get_feature(fd, 0xA0)[1:].split(b"\0")[0].decode(errors="replace")
            try:
                b0 = "ok"; get_feature(fd, 0xB0)
            except OSError:
                b0 = "stalls"
            cur = (label(r82, name), r82[1], r82[2], name, b0)
            if cur != prev:
                print(f"{time.monotonic() - t0:8.2f}s  {cur[0]:<9}  0x82[1:3]={r82[1]:02x} {r82[2]:02x}"
                      f"  name={name!r}  0xb0={b0}", flush=True)
                prev = cur
            time.sleep(interval)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
