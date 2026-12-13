#!/usr/bin/env python3
"""Regenerates THIRD_PARTY_LICENSES.md from the crates this program really uses.

Run from anywhere:  python3 scripts/generate_licenses.py
Needs cargo and a populated cargo registry (a normal `cargo build` is enough;
this script also downloads sources of other platforms' crates through `cargo tree`).
"""
import hashlib
import json
import re
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAM_LICENSES = Path(__file__).resolve().parent / "licenses"
OUTPUT = ROOT / "THIRD_PARTY_LICENSES.md"

# Every platform the program is meant to run on.
TARGETS = [
    "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin", "aarch64-apple-darwin",
]
EXTRA = Path(__file__).resolve().parent / "licenses" / "extra"
MIT_BODY = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|unlicen[cs]e|notice)([-_. ].*)?$", re.I)


def run(*args):
    return subprocess.run(args, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def normalize(text):
    return "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").split("\n")).strip()


def read(path):
    return normalize(Path(path).read_text(encoding="utf-8", errors="replace"))


def main():
    meta = json.loads(run("cargo", "metadata", "--format-version", "1"))
    packages = {(p["name"], p["version"]): p for p in meta["packages"]}

    used = set()
    for target in TARGETS:
        tree = run("cargo", "tree", "--target", target, "-e", "normal", "--prefix", "none", "-f", "{p}")
        for line in tree.splitlines():
            m = re.match(r"^(\S+) v(\S+)", line.strip())
            if m:
                used.add((m.group(1), m.group(2)))

    crates = []
    for key in sorted(used):
        package = packages.get(key)
        if package is None or package["source"] is None:  # skip this program itself
            continue
        crates.append(package)

    texts = defaultdict(lambda: {"text": "", "crates": set()})
    without_text = []
    for package in crates:
        folder = Path(package["manifest_path"]).parent
        files = [f for f in sorted(folder.iterdir()) if f.is_file() and LICENSE_FILE.match(f.name)]
        if package.get("license_file"):
            extra = folder / package["license_file"]
            if extra.is_file() and extra not in files:
                files.append(extra)
        # Files saved from the crate's own repository, for crates that ship none.
        if EXTRA.is_dir():
            files += sorted(EXTRA.glob(package["name"] + "__*"))
        if not files:
            without_text.append(package)
        for f in files:
            text = read(f)
            if not text:
                continue
            entry = texts[hashlib.sha256(text.encode()).hexdigest()]
            entry["text"] = text
            entry["crates"].add(package["name"])

    # Crates with no license file anywhere: attach them to the standard text of the license
    # they declare, with the copyright holder taken from their Cargo.toml.
    def find_text(test):
        return next((e for e in texts.values() if test(e["text"])), None)

    apache = find_text(lambda t: "Apache License" in t and "Version 2.0, January 2004" in t)
    mpl = find_text(lambda t: "Mozilla Public License Version 2.0" in t[:600])
    unresolved = []
    for package in without_text:
        ids = [i.strip("() ") for i in re.split(r"\s+(?:OR|AND)\s+|/", package.get("license") or "") if i.strip()]
        done = False
        for spdx in ids:
            if spdx == "Apache-2.0" and apache:
                apache["crates"].add(package["name"]); done = True
            elif spdx == "MPL-2.0" and mpl:
                mpl["crates"].add(package["name"]); done = True
            elif spdx == "MIT":
                holders = ", ".join(package.get("authors") or []) or f"the {package['name']} authors"
                text = f"MIT License\n\nCopyright (c) {holders}\n\n{MIT_BODY}"
                entry = texts[hashlib.sha256(text.encode()).hexdigest()]
                entry["text"] = text
                entry["crates"].add(package["name"]); done = True
        if not done:
            unresolved.append(package)
    without_text = unresolved

    # C code that is compiled into the program, with its own license files.
    def package_dir(name):
        return next(Path(p["manifest_path"]).parent for p in crates if p["name"] == name)

    bundled = [
        ("Opus audio codec (libopus)", "BSD-3-Clause", "https://opus-codec.org/",
         "Compiled into the program on Windows and macOS, and on Linux when the system has no libopus.",
         read(package_dir("libopus_sys") / "opus" / "COPYING")),
        ("XZ Utils (liblzma)", "0BSD / public domain", "https://tukaani.org/xz/",
         "Compiled into the Linux program to unpack the ffmpeg download.",
         read(package_dir("liblzma-sys") / "xz" / "COPYING")),
    ]

    out = []
    w = out.append
    w("# Third-Party Licenses\n")
    w("Mercan Music Bot is built on the work of many other people. This file credits them and")
    w("reproduces the license terms that require it. The same text is built into the program:")
    w("run `mercan-music-bot --licenses`.\n")
    w("It covers three groups:\n")
    w("1. [Programs the bot downloads on first run](#1-programs-downloaded-on-first-run)")
    w("2. [C libraries compiled into the program](#2-c-libraries-compiled-into-the-program)")
    w(f"3. [Rust libraries compiled into the program](#3-rust-libraries-compiled-into-the-program) ({len(crates)} crates)\n")
    w("The bot's own source code is licensed under the GNU GPL v3 (see `LICENSE`). The software listed here is separate and keeps its own licenses.\n")

    w("## 1. Programs downloaded on first run\n")
    w("These are **not** part of this package. The bot downloads them straight from the projects'")
    w("own release pages into the `tools` folder, only after asking, and runs them as separate programs.\n")
    w("| Program | Used for | License | Source |")
    w("|---|---|---|---|")
    w("| yt-dlp | Finds songs and audio addresses | Unlicense. The official standalone executables also contain GPLv3+ code, so as a whole they are GPLv3+. | https://github.com/yt-dlp/yt-dlp |")
    w("| FFmpeg | Converts audio | LGPL-2.1-or-later (Windows and Linux builds by BtbN, built without GPL parts) | https://ffmpeg.org, builds: https://github.com/BtbN/FFmpeg-Builds |")
    w("| FFmpeg (macOS only) | Converts audio | GPL (the macOS builds include GPL components) | https://github.com/eugeneware/ffmpeg-static, builds originate from https://evermeet.cx/ffmpeg/ and https://www.osxexperts.net/ |")
    w("| Deno | Runs the JavaScript that YouTube needs | MIT | https://github.com/denoland/deno |\n")
    w("The yt-dlp executables bundle further third-party software (including Python); the complete")
    w("list with license texts is in the `THIRD_PARTY_LICENSES.txt` that comes with each yt-dlp")
    w("release: https://github.com/yt-dlp/yt-dlp/releases. FFmpeg's source code is available from")
    w("https://ffmpeg.org/download.html#get-sources and, for the exact builds, from the BtbN")
    w("repository above. Full texts of the main licenses:\n")
    for title, file in [("yt-dlp (Unlicense)", "yt-dlp-Unlicense.txt"),
                        ("Deno (MIT)", "deno-MIT.txt"),
                        ("FFmpeg (GNU LGPL 2.1)", "ffmpeg-LGPL-2.1.txt")]:
        w(f"<details><summary>{title}</summary>\n\n```text\n{read(PROGRAM_LICENSES / file)}\n```\n\n</details>\n")
    w("The GPL v3 text is at https://www.gnu.org/licenses/gpl-3.0.txt.\n")

    w("## 2. C libraries compiled into the program\n")
    for name, spdx, url, where, text in bundled:
        w(f"### {name}\n")
        w(f"License: {spdx}. Source: {url}. {where}\n")
        w(f"```text\n{text}\n```\n")

    w("## 3. Rust libraries compiled into the program\n")
    w("Notes: `symphonia` is licensed under MPL-2.0 (file-level copyleft). It is used unmodified;")
    w("its source is available at https://github.com/pdeljanov/Symphonia. Some libraries offer a")
    w("choice of licenses (for example `MIT OR Apache-2.0`); either may be used.\n")
    w("| Crate | Version | License | Source |")
    w("|---|---|---|---|")
    for p in crates:
        repo = p.get("repository") or p.get("homepage") or f"https://crates.io/crates/{p['name']}"
        license = (p.get("license") or "see source").replace("|", "/")
        w(f"| {p['name']} | {p['version']} | {license} | {repo} |")
    w("")
    if without_text:
        w("No license text could be found for the following crates. Their license is the one named")
        w("in the table above; see the linked source repository:\n")
        for p in without_text:
            w(f"- {p['name']} {p['version']} ({p.get('license') or 'see source'})")
        w("")

    w("### License texts\n")
    w("Each distinct license text appears once, followed by the crates it belongs to.\n")
    ordered = sorted(texts.values(), key=lambda e: (-len(e["crates"]), e["text"]))
    for entry in ordered:
        w("---\n")
        w("Used by: " + ", ".join(sorted(entry["crates"])) + "\n")
        w(f"```text\n{entry['text']}\n```\n")

    OUTPUT.write_text("\n".join(out), encoding="utf-8")
    print(f"{OUTPUT.name}: {len(crates)} crates, {len(texts)} distinct license texts, "
          f"{len(without_text)} without a license file, {OUTPUT.stat().st_size // 1024} KB")
    for p in without_text:
        print("  no license file:", p["name"], p["version"], p.get("license"), p.get("repository"))


main()
