#!/usr/bin/env python3
"""Generate packaging/licenses/THIRD-PARTY-LICENSES.txt (full third-party licence texts).

Usage (from anywhere, needs cargo and the dependency sources in the cargo registry):
    python3 scripts/gen-third-party-licenses.py          # write the file
    python3 scripts/gen-third-party-licenses.py --check  # exit 1 if the file is out of date

It reads `cargo metadata --locked`, keeps the crates that are normal (non-dev, non-build)
dependencies of the `ferrolink` binary on any platform, and copies each crate's licence
files from its source directory. Identical texts are printed once with the list of crates.
Python standard library only. Re-run when Cargo.lock changes.
"""
import hashlib
import json
import os
import re
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
OUT = os.path.join(ROOT, "packaging", "licenses", "THIRD-PARTY-LICENSES.txt")
BIN = "ferrolink"
LICENSE_RE = re.compile(r"^(LICEN[CS]E|COPYING|UNLICENSE|NOTICE)([-_.].*)?$", re.I)
# Extra licence files shipped inside a crate (embedded fonts etc.): crate -> relative paths.
EXTRA = {
    "epaint_default_fonts": [
        "fonts/OFL.txt",
        "fonts/UFL.txt",
        "fonts/Hack-Regular.txt",
        "fonts/egui-icons.txt",
        "fonts/emoji-icon-font-mit-license.txt",
    ],
}
# Licences that must appear with full text when present in the tree (deny.toml allow list
# plus the approved exceptions). Checked by SPDX id against the crate licence fields.
ALLOWED = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Unicode-3.0",
           "Zlib", "MPL-2.0", "BSL-1.0", "OFL-1.1", "Ubuntu-font-1.0"]
# Distinctive phrase that proves the full text of each licence is in the output.
MARKERS = {
    "MIT": "Permission is hereby granted, free of charge",
    "Apache-2.0": "Apache License",
    "BSD-2-Clause": "Redistributions of source code must retain",
    "BSD-3-Clause": "Neither the name of",
    "ISC": "Permission to use, copy, modify, and/or distribute this software",
    "Unicode-3.0": "UNICODE LICENSE V3",
    "Zlib": "This software is provided 'as-is'",
    "MPL-2.0": "Mozilla Public License",
    "BSL-1.0": "Boost Software License",
    "OFL-1.1": "SIL OPEN FONT LICENSE",
    "Ubuntu-font-1.0": "UBUNTU FONT LICENCE",
}


def read(path):
    with open(path, "rb") as f:
        return f.read().decode("utf-8", "replace").replace("\r\n", "\n").strip() + "\n"


def shipped_packages(meta):
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = next(i for i, p in pkgs.items() if p["name"] == BIN and p["source"] is None)
    seen, stack = set(), [start]
    while stack:
        cur = stack.pop()
        if cur in seen:
            continue
        seen.add(cur)
        for dep in nodes[cur]["deps"]:
            # kind None is a normal dependency; "dev" and "build" are not shipped.
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    return [pkgs[i] for i in sorted(seen, key=lambda i: (pkgs[i]["name"], pkgs[i]["version"]))]


def main():
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=ROOT))
    packages = [p for p in shipped_packages(meta) if p["source"] is not None]
    texts = {}      # digest -> [text, [labels]]
    repo_text = {}  # repository url -> licence texts of crates from it
    spdx_text = {}  # spdx id -> text, used as fallback for crates without a licence file
    missing = []
    found_spdx = set()
    per_pkg = []
    for p in packages:
        d = os.path.dirname(p["manifest_path"])
        names = {n for n in os.listdir(d) if os.path.isfile(os.path.join(d, n)) and LICENSE_RE.match(n)}
        if p.get("license_file"):
            names.add(p["license_file"])
        rels = sorted(names) + EXTRA.get(p["name"], [])
        label = f'{p["name"]} {p["version"]}'
        lic = p.get("license") or ""
        per_pkg.append((p, rels, lic))
        for rel in rels:
            path = os.path.join(d, rel)
            if not os.path.isfile(path):
                sys.exit(f"missing licence file {path}")
            t = read(path)
            h = hashlib.sha256(t.encode()).hexdigest()
            texts.setdefault(h, [t, []])[1].append(label)
            if p.get("repository") and p["name"] not in EXTRA:
                lst = repo_text.setdefault(p["repository"].rstrip("/"), [])
                if t not in lst:
                    lst.append(t)
            ids = re.findall(r"[A-Za-z0-9.\-]+", lic)
            if len(ids) == 1:
                spdx_text.setdefault(ids[0], t)
        if not rels:
            missing.append((p, lic))
    # Crates with no licence file in the published source: use the licence files of another
    # crate from the same repository (same authors), else the text of another crate that
    # declares the same SPDX id. The label says so.
    fallback_note = []
    for p, lic in missing:
        label = f'{p["name"]} {p["version"]}'
        repo = (p.get("repository") or "").rstrip("/")
        cands = list(repo_text.get(repo, [])) if repo else []
        how = "licence file of the same repository"
        if not cands:
            how = "standard text"
            for i in re.findall(r"[A-Za-z0-9.\-]+", lic):
                if i not in ("OR", "AND", "WITH") and i in spdx_text:
                    cands.append(spdx_text[i])
        if not cands:
            sys.exit(f"no licence file and no fallback text for {label} ({lic})")
        for t in cands:
            h = hashlib.sha256(t.encode()).hexdigest()
            texts.setdefault(h, [t, []])[1].append(f"{label} ({how}; the crate has no licence file)")
        fallback_note.append(label)

    out = ["THIRD-PARTY LICENCES FOR FERROLINK",
           "",
           "FerroLink is licensed under the MIT licence (see the file LICENSE).",
           "This file contains the full text of the licence of every third-party crate that is",
           "linked into the ferrolink binary, and of the licences of the fonts that the egui",
           "crate epaint_default_fonts embeds (OFL-1.1, Ubuntu-font-1.0 and others).",
           "Generated by scripts/gen-third-party-licenses.py from Cargo.lock. Do not edit by hand.",
           "",
           f"Crates: {len(packages)}. Distinct licence texts: {len(texts)}.",
           "",
           "Licence of each crate:"]
    for p, rels, lic in per_pkg:
        out.append(f'  {p["name"]} {p["version"]}: {lic or "see licence file"}')
    out.append("")
    ordered = sorted(texts.values(), key=lambda v: (v[1][0].lower()))
    for n, (t, labels) in enumerate(ordered, 1):
        out += ["=" * 78, f"Licence text {n} of {len(ordered)}", "Applies to:"]
        out += [f"  {x}" for x in sorted(labels)]
        out += ["-" * 78, t.rstrip("\n"), ""]
    body = "\n".join(out) + "\n"

    # Every allowed licence that occurs in the tree must have its full text in the output.
    present = set()
    for _, _, lic in per_pkg:
        present.update(re.findall(r"[A-Za-z0-9.\-]+", lic))
    problems = [s for s in ALLOWED if s in present and MARKERS[s].lower() not in body.lower()]
    if problems:
        sys.exit("licence text missing for: " + ", ".join(problems))

    if "--check" in sys.argv:
        cur = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
        if cur != body:
            sys.exit("packaging/licenses/THIRD-PARTY-LICENSES.txt is out of date; re-run the script")
        print("up to date")
        return
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(body)
    print(f"wrote {OUT}: {len(packages)} crates, {len(texts)} licence texts, {len(body)} bytes")
    for s in ALLOWED:
        print(f"  {s}: {'present' if s in present else 'not in tree'}")
    for x in fallback_note:
        print("  no licence file in the crate, substitute text used for", x)


main()
