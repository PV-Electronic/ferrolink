#!/usr/bin/env python3
"""Build number: the third part of the version (0.5.<build>).

    python3 scripts/bump-build.py            add 1 (the pre-commit hook does this on every commit)
    python3 scripts/bump-build.py --set N    set the build number
    python3 scripts/bump-build.py --show     print the current version

The number lives in the file BUILD. The script writes MAJOR.MINOR.<build> into the workspace
Cargo.toml, into the FerroLink entries of Cargo.lock and into packaging/macos/Info.plist.
MAJOR.MINOR is whatever Cargo.toml has now; change it by hand for a new minor version.
Turn the hook on once per clone: git config core.hooksPath .githooks
"""
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent.parent
build_file = root / "BUILD"
cargo = root / "Cargo.toml"
lock = root / "Cargo.lock"
plist = root / "packaging" / "macos" / "Info.plist"


def main(argv):
    toml = cargo.read_text(encoding="utf-8")
    m = re.search(r'(?m)^version = "(\d+)\.(\d+)\.(\d+)"', toml)
    if not m:
        sys.exit("version line not found in Cargo.toml")
    major, minor = m.group(1), m.group(2)
    build = int(build_file.read_text().strip() or 0) if build_file.exists() else 0
    if "--show" in argv:
        print(f"{major}.{minor}.{build}")
        return
    build = int(argv[argv.index("--set") + 1]) if "--set" in argv else build + 1
    version = f"{major}.{minor}.{build}"
    build_file.write_text(f"{build}\n")
    cargo.write_text(re.sub(r'(?m)^version = "[^"]*"', f'version = "{version}"', toml, count=1), encoding="utf-8")
    s = lock.read_text(encoding="utf-8")
    # Workspace crates only: they have no `source` line after the version.
    s = re.sub(r'(name = "ferrolink[^"]*"\nversion = )"[^"]*"(?=\n(?!source))', rf'\1"{version}"', s)
    lock.write_text(s, encoding="utf-8")
    p = plist.read_text(encoding="utf-8")
    p = re.sub(r"(<key>CFBundle(?:ShortVersionString|Version)</key>\s*<string>)[^<]*", rf"\g<1>{version}", p)
    plist.write_text(p, encoding="utf-8")
    print(version)


main(sys.argv[1:])
