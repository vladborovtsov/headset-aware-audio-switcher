#!/usr/bin/env python3
"""Regenerate THIRD-PARTY-LICENSES.md for the Windows build.

Lists every crate that goes into (or builds) the Windows executable, with its license and the
license texts shipped by the crate itself. Run from the repository root after changing
dependencies:

    python3 scripts/gen-third-party.py

Needs `cargo` and the crates already downloaded (run a build first).
"""
import json
import pathlib
import subprocess
import sys

TARGET = "x86_64-pc-windows-msvc"
OUT = pathlib.Path("THIRD-PARTY-LICENSES.md")
LICENSE_PREFIXES = ("license", "licence", "copying", "unlicense", "notice")

meta = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET]
    )
)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
root = meta["resolve"]["root"]

# Everything reachable through normal or build dependencies (dev-dependencies never ship).
seen, stack = set(), [root]
while stack:
    pid = stack.pop()
    if pid in seen:
        continue
    seen.add(pid)
    for dep in nodes[pid]["deps"]:
        if any(k["kind"] in (None, "build") for k in dep["dep_kinds"]):
            stack.append(dep["pkg"])
seen.discard(root)

crates = sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"]))


# Some crates do not ship their license files inside the published package (the egui family keeps
# them at the repository root). Their upstream texts are saved in scripts/license-texts/.
EXTRA_DIR = pathlib.Path(__file__).parent / "license-texts"
EXTRA = {
    **{n: ["egui-LICENSE-MIT.txt", "egui-LICENSE-APACHE.txt"]
       for n in ("eframe", "egui", "egui-winit", "egui_glow", "emath", "epaint", "ecolor", "epaint_default_fonts")},
    "accesskit": ["accesskit-LICENSE-MIT.txt"],
    "profiling": ["profiling-LICENSE-MIT.txt"],
    "gl_generator": ["gl-rs-LICENSE.txt"],
    "khronos_api": ["gl-rs-LICENSE.txt"],
}


def read(f):
    return f.read_text(encoding="utf-8", errors="replace").strip()


def license_files(pkg):
    folder = pathlib.Path(pkg["manifest_path"]).parent
    found = []
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.lower().startswith(LICENSE_PREFIXES) and read(f):
            found.append(read(f))
    if pkg["name"] == "epaint_default_fonts":
        # The bundled fonts carry their own licenses (OFL, Ubuntu Font License, Hack, ...).
        for f in sorted((folder / "fonts").glob("*.txt")):
            if read(f):
                found.append(read(f))
    if not found:
        found = [read(EXTRA_DIR / n) for n in EXTRA.get(pkg["name"], [])]
    elif pkg["name"] == "epaint_default_fonts":
        found += [read(EXTRA_DIR / n) for n in EXTRA["epaint_default_fonts"]]
    return found


texts = {}  # text -> list of "name version"
missing = []
for pkg in crates:
    files = license_files(pkg)
    if not files:
        missing.append(f"{pkg['name']} {pkg['version']}")
    for text in files:
        texts.setdefault(text, []).append(f"{pkg['name']} {pkg['version']}")

lines = [
    "# Third-party licenses",
    "",
    "`headset-aware-audio-switcher` is released under the MIT license (see `LICENSE`). The Windows build also",
    "contains the following open-source crates, each under the license shown. The full license",
    "texts, as shipped by each crate, follow the table.",
    "",
    "| Crate | Version | License | Source |",
    "|---|---|---|---|",
]
for pkg in crates:
    lic = (pkg.get("license") or "see crate").replace("|", "/")
    repo = pkg.get("repository") or pkg.get("homepage") or ""
    lines.append(f"| {pkg['name']} | {pkg['version']} | {lic} | {repo} |")
lines += [
    "",
    "The Rust standard library, statically linked into the executable, is dual-licensed MIT OR",
    "Apache-2.0 (https://github.com/rust-lang/rust/blob/master/COPYRIGHT).",
    "Builds made with the `x86_64-pc-windows-gnu` target additionally link the mingw-w64 runtime and",
    "libgcc, which are distributed under permissive licenses (libgcc under the GCC Runtime Library",
    "Exception); the official release builds use the MSVC toolchain instead.",
    "",
    "---",
    "",
]
for n, (text, users) in enumerate(texts.items(), 1):
    lines += [f"## License text {n}", "", "Used by: " + ", ".join(users), "", "```text", text, "```", ""]

OUT.write_text("\n".join(lines), encoding="utf-8")
print(f"{OUT}: {len(crates)} crates, {len(texts)} distinct license texts")
if missing:
    print("WARNING: no license file found in: " + ", ".join(missing), file=sys.stderr)
