#!/usr/bin/env bash
# Builds an unsigned FerroLink.app from a compiled `ferrolink` binary and zips it.
#
# Usage: packaging/macos/build-app.sh <ferrolink-binary> <version> <target-triple> <output-dir>
#
# The bundle is signed with a Developer ID certificate if the keychain has one, otherwise ad hoc
# (see below). Without notarisation Gatekeeper still blocks the first start of a downloaded copy;
# notarisation is task V-040.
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

# Signing decides whether "Always Allow" on a saved password survives the next build. macOS keeps
# that answer per Team ID, which only an Apple-issued certificate has; an ad-hoc or self-signed
# build is remembered by its code hash, so every new build asks again.
# CODESIGN_IDENTITY wins ("-" forces ad hoc). Otherwise a "Developer ID Application" certificate
# in the keychain is used if there is exactly one kind of it, else the signature is ad hoc.
identity="${CODESIGN_IDENTITY:-}"
timestamp=()
if [ -z "$identity" ]; then
    found="$(security find-identity -v -p codesigning |
        sed -n 's/.*"\(Developer ID Application: .*\)"$/\1/p' | sort -u)"
    if [ -n "$found" ] && [ "$(printf '%s\n' "$found" | wc -l)" -eq 1 ]; then
        identity="$found"
        # A local build needs no trusted time stamp, which would mean a call to Apple.
        timestamp=(--timestamp=none)
        echo "signing with the Developer ID certificate from the keychain"
    else
        identity="-"
        echo "signing ad hoc: macOS will ask for saved passwords again after each build"
    fi
fi
codesign --force --sign "$identity" ${timestamp[@]+"${timestamp[@]}"} "$app"
codesign --verify --verbose=2 "$app"

mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"
zip_path="$out_dir/$name.zip"
rm -f "$zip_path"
(cd "$stage" && zip -r -X -q "$zip_path" "$name")
echo "wrote $zip_path"
