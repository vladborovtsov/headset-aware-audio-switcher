#!/usr/bin/env python3
"""Read (GET_FEATURE only, never SET) the feature reports of the PlayStation Link
adapter via /dev/hidrawN and save them as JSON {report_id: hex}.

Usage:  sudo python3 hidfeat.py <label> [/dev/hidrawN]    -> hidfeat_<label>.json
        python3 hidfeat.py diff <labelA> <labelB>        -> show differing bytes
"""
import fcntl, glob, json, os, struct, sys


def find_hidraw():
    for node in glob.glob("/sys/class/hidraw/hidraw*"):
        if "HID_ID=0003:0000054C:00000ECC" in open(node + "/device/uevent").read():
            return "/dev/" + os.path.basename(node)
    sys.exit("adapter not found")


def hidiocgfeature(n):                      # _IOC(READ|WRITE, 'H', 0x07, n)
    return (3 << 30) | (n << 16) | (ord("H") << 8) | 0x07


def capture(label, path):
    fd = os.open(path, os.O_RDWR)
    out = {}
    for rid in range(0x80, 0x100):
        buf = bytearray(256)
        buf[0] = rid
        try:
            n = fcntl.ioctl(fd, hidiocgfeature(len(buf)), buf, True)
        except OSError:
            continue
        n = n if isinstance(n, int) and n > 0 else len(buf)
        out[f"{rid:02x}"] = bytes(buf[:n]).hex()
    os.close(fd)
    fn = f"hidfeat_{label}.json"
    json.dump(out, open(fn, "w"), indent=1)
    print(f"{path}: {len(out)} feature reports readable -> {fn}")
    for k, v in out.items():
        print(f"  0x{k} len={len(v)//2:3d}  {v[:64]}{'...' if len(v) > 64 else ''}")


def diff(a, b):
    A, B = (json.load(open(f"hidfeat_{x}.json")) for x in (a, b))
    same = True
    for rid in sorted(set(A) | set(B)):
        x, y = bytes.fromhex(A.get(rid, "")), bytes.fromhex(B.get(rid, ""))
        if x != y:
            same = False
            idx = [i for i in range(max(len(x), len(y)))
                   if (x[i:i+1] != y[i:i+1])]
            print(f"0x{rid}: len {len(x)} vs {len(y)}; differing byte offsets {idx}")
            for i in idx[:16]:
                print(f"    [{i}] {x[i:i+1].hex() or '--'} -> {y[i:i+1].hex() or '--'}")
    print("identical" if same else "")


if __name__ == "__main__":
    if sys.argv[1] == "diff":
        diff(sys.argv[2], sys.argv[3])
    else:
        capture(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else find_hidraw())
