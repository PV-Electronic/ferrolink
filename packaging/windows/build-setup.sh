#!/usr/bin/env bash
# Cross-builds ferrolink.exe and the Windows setup on macOS or Linux.
# Needs cargo-xwin, makensis and the x86_64-pc-windows-msvc target.
#
# Usage: packaging/windows/build-setup.sh <version> <output-dir>
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "usage: $0 <version> <output-dir>" >&2
    exit 2
fi

version="$1"
repo_root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$2"
out_dir="$(cd "$2" && pwd)"
target=x86_64-pc-windows-msvc

cd "$repo_root"
# A static C runtime: no Visual C++ redistributable on the target machine.
RUSTFLAGS="-C target-feature=+crt-static" \
    cargo xwin build --locked --release -p ferrolink --target "$target"
# Without a locale makensis on macOS crashes (std::bad_alloc).
LC_ALL="${LC_ALL:-en_US.UTF-8}" makensis -V2 "-DVERSION=$version" "-DVERSION_NUMBER=${version%%-*}" \
    "-DEXE=$repo_root/target/$target/release/ferrolink.exe" \
    "-DOUTFILE=$out_dir/FerroLink-$version-setup-x64.exe" \
    packaging/windows/ferrolink.nsi
