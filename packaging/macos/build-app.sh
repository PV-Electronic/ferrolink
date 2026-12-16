#!/usr/bin/env bash
# Builds an unsigned FerroLink.app from a compiled `ferrolink` binary and zips it.
#
# Usage: packaging/macos/build-app.sh <ferrolink-binary> <version> <target-triple> <output-dir>
#
# The bundle is signed ad hoc (`codesign -s -`), which is not a developer signature: Gatekeeper
# still blocks the first start. Developer ID signing and notarisation are task V-040.
# The zip holds one folder, FerroLink-<version>-<target>/, with FerroLink.app, LICENSE and
# THIRD-PARTY-NOTICES.md and THIRD-PARTY-LICENSES.txt beside it.
set -euo pipefail

if [ "$#" -ne 4 ]; then
    echo "usage: $0 <ferrolink-binary> <version> <target-triple> <output-dir>" >&2
    exit 2
fi

binary="$1"
version="$2"
target="$3"
out_dir="$4"

repo_root="$(cd "$(dirname "$0")/../.." && pwd)"
plist_template="$repo_root/packaging/macos/Info.plist"
licenses="$repo_root/packaging/licenses/THIRD-PARTY-LICENSES.txt"

for required in "$binary" "$plist_template" "$repo_root/packaging/macos/FerroLink.icns" "$repo_root/LICENSE" "$repo_root/THIRD-PARTY-NOTICES.md" "$licenses"; do
    if [ ! -f "$required" ]; then
        echo "missing file: $required" >&2
        exit 1
    fi
done

name="FerroLink-${version}-${target}"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

app="$stage/$name/FerroLink.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$repo_root/packaging/macos/FerroLink.icns" "$app/Contents/Resources/"
cp "$binary" "$app/Contents/MacOS/ferrolink"
chmod 755 "$app/Contents/MacOS/ferrolink"

# The version in the shipped Info.plist is 0.1.0; replace it with the release version.
cp "$plist_template" "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

cp "$repo_root/LICENSE" "$repo_root/THIRD-PARTY-NOTICES.md" "$licenses" "$stage/$name/"

# Ad-hoc signature unless CODESIGN_IDENTITY names a certificate in the keychain. An ad-hoc
# signature changes with every build, so macOS asks again for access to saved passwords; a
# fixed identity keeps the answer "Always Allow" across builds.
codesign --force --sign "${CODESIGN_IDENTITY:--}" "$app"
codesign --verify --verbose=2 "$app"

mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"
zip_path="$out_dir/$name.zip"
rm -f "$zip_path"
(cd "$stage" && zip -r -X -q "$zip_path" "$name")
echo "wrote $zip_path"
