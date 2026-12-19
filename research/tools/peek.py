#!/usr/bin/env python3
"""One-shot read of the adapter's headset state (run with sudo)."""
import os, headset_watch as h
fd = os.open(h.find_hidraw(), os.O_RDWR)
r82 = h.get_feature(fd, 0x82)
name = h.get_feature(fd, 0xA0)[1:].split(b"\0")[0].decode(errors="replace")
try: h.get_feature(fd, 0xB0); b0 = "ok"
except OSError: b0 = "stalls"
print(f"{h.label(r82, name):<9} 0x82[1:3]={r82[1]:02x} {r82[2]:02x} name={name!r} 0xb0={b0}")
