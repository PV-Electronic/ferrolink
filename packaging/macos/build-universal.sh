#!/usr/bin/env bash
# Builds the universal macOS release files: the zipped FerroLink.app and the disk image, each
# holding one binary for both Apple silicon and Intel.
#
# Usage: packaging/macos/build-universal.sh <version> <output-dir>
#
# Needs the Rust targets aarch64-apple-darwin and x86_64-apple-darwin (rustup target add ...) and
# the Xcode command line tools. Used by the release workflow and by hand on a Mac.
# Output: FerroLink-<version>-macos-universal.zip and .dmg, each with a .sha256 file.
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "usage: $0 <version> <output-dir>" >&2
    exit 2
fi

version="$1"
repo_root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$2"
out_dir="$(cd "$2" && pwd)"
target=macos-universal

cd "$repo_root"
for arch in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --locked --release -p ferrolink --target "$arch"
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
lipo -create -output "$work/ferrolink" \
    "target/aarch64-apple-darwin/release/ferrolink" "target/x86_64-apple-darwin/release/ferrolink"
lipo -info "$work/ferrolink"

packaging/macos/build-app.sh "$work/ferrolink" "$version" "$target" "$out_dir"
packaging/macos/build-dmg.sh "$work/ferrolink" "$version" "$target" "$out_dir"

(cd "$out_dir" && for f in "FerroLink-$version-$target.zip" "FerroLink-$version-$target.dmg"; do
    shasum -a 256 "$f" > "$f.sha256"
done)
ls -l "$out_dir"
