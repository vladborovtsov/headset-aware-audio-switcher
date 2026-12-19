#!/usr/bin/env python3
"""Play a short sine beep straight through ALSA's PCM character device.

No alsa-lib / aplay needed: talks to /dev/snd/pcmC<card>D<dev>p via ioctl + write().
Usage: python3 beep.py [card=2] [freq=880] [seconds=0.4] [beeps=1]
"""
import fcntl, math, os, struct, sys, time

card = int(sys.argv[1]) if len(sys.argv) > 1 else 2
freq = float(sys.argv[2]) if len(sys.argv) > 2 else 880.0
dur = float(sys.argv[3]) if len(sys.argv) > 3 else 0.4
beeps = int(sys.argv[4]) if len(sys.argv) > 4 else 1
RATE, CH, AMP = 48000, 2, 0.15  # S16_LE stereo, gentle volume


def _IOC(d, t, nr, size): return (d << 30) | (size << 16) | (ord(t) << 8) | nr
HW_PARAMS_SIZE = 608
IOCTL_HW_PARAMS = _IOC(3, 'A', 0x11, HW_PARAMS_SIZE)  # _IOWR
IOCTL_PREPARE = _IOC(0, 'A', 0x40, 0)
IOCTL_DRAIN = _IOC(0, 'A', 0x44, 0)

# struct snd_pcm_hw_params offsets
OFF_MASKS, OFF_INTERVALS, OFF_RMASK = 4, 260, 512
P_ACCESS, P_FORMAT, P_SUBFORMAT = 0, 1, 2
P_CHANNELS, P_RATE = 10, 11
ACCESS_RW_INTERLEAVED, FORMAT_S16_LE = 3, 2


def hw_params():
    b = bytearray(HW_PARAMS_SIZE)
    for i in range(3 * 8):                      # all mask bits allowed
        struct.pack_into("<I", b, OFF_MASKS + 4 * i, 0xFFFFFFFF)
    for i in range(12):                         # all intervals "any"
        struct.pack_into("<III", b, OFF_INTERVALS + 12 * i, 0, 0xFFFFFFFF, 0)
    struct.pack_into("<I", b, OFF_RMASK, 0xFFFFFFFF)

    def set_mask(idx, bit):
        base = OFF_MASKS + 32 * idx
        b[base:base + 32] = bytes(32)
        struct.pack_into("<I", b, base, 1 << bit)

    def set_interval(idx, val):                 # exact integer value
        struct.pack_into("<III", b, OFF_INTERVALS + 12 * (idx - 8), val, val, 4)

    set_mask(P_ACCESS, ACCESS_RW_INTERLEAVED)
    set_mask(P_FORMAT, FORMAT_S16_LE)
    set_mask(P_SUBFORMAT, 0)
    set_interval(P_CHANNELS, CH)
    set_interval(P_RATE, RATE)
    return b


chan = sys.argv[5] if len(sys.argv) > 5 else "lr"   # "l", "r" or "lr"


def tone(seconds):
    n = int(RATE * seconds)
    fade = int(0.01 * RATE)
    out = bytearray()
    for i in range(n):
        env = min(1.0, i / fade, (n - 1 - i) / fade)
        s = int(32767 * AMP * env * math.sin(2 * math.pi * freq * i / RATE))
        out += struct.pack("<hh", s if "l" in chan else 0, s if "r" in chan else 0)
    return bytes(out)


dev = f"/dev/snd/pcmC{card}D0p"
fd = os.open(dev, os.O_WRONLY)
fcntl.ioctl(fd, IOCTL_HW_PARAMS, hw_params(), True)
fcntl.ioctl(fd, IOCTL_PREPARE)
print(f"playing {beeps}x {freq:.0f} Hz / {dur}s on {dev}", flush=True)
silence = bytes(int(RATE * 0.15) * CH * 2)
os.write(fd, silence)                           # let the stream settle before the beep
for n in range(beeps):
    os.write(fd, tone(dur))
    if n < beeps - 1:
        os.write(fd, bytes(int(RATE * 0.25) * CH * 2))
fcntl.ioctl(fd, IOCTL_DRAIN)
os.close(fd)
print("done")
