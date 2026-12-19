# Captures

Feature reports read from the adapter with `../tools/hidfeat.py`, one file per state
(`connected_*` = a headset connected, `disconnected_*` = headset off).

Reports `0xb0`, `0xd0`, `0xf9` and `0xff` have been **zeroed** before publishing: they contain
values specific to the author's adapter (identifier-like strings and random-looking data). Their
length and report id are kept. Nothing in `docs/OBSERVATIONS.md` depends on those bytes.
