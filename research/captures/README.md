# Captures

Feature reports read from the adapter with `../tools/hidfeat.py`, one file per state
(`connected_*` = a headset connected, `disconnected_*` = headset off).

Reports `0xb0`, `0xd0`, `0xf9` and `0xff` have been **zeroed** before publishing: they contain
values specific to the author's adapter (identifier-like strings and random-looking data). Their
length and report id are kept. Nothing in `docs/OBSERVATIONS.md` depends on those bytes.

`pulse_0d5e_*.log` are passive sniffs of the older PULSE dongle (`054c:0d5e`) made with
`../tools/button_map.py` and similar probes: timestamped `0xB0` input reports and key labels, no identifier-like bytes,
nothing redacted. See `docs/OBSERVATIONS-ps-pulse-dongle.md`.
