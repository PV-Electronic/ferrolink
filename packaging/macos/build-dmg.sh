#!/usr/bin/env bash
# Builds the macOS disk image: FerroLink.app, a link to Applications, the licence files and a
# background that shows what to do.
#
# Usage: packaging/macos/build-dmg.sh <ferrolink-binary> <version> <target-triple> <output-dir>
#
# The window layout is the committed packaging/macos/dmg/DS_Store, so a build needs no Finder
# (CI). After changing the layout or the background, run with LAYOUT=1 on a desktop Mac: Finder
# then arranges the window (macOS may ask to allow this) and the DS_Store is written back.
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
assets="$repo_root/packaging/macos/dmg"
volume="FerroLink"
name="FerroLink-${version}-${target}"

work="$(mktemp -d)"
device=""
cleanup() {
    [ -z "$device" ] || hdiutil detach "$device" -quiet -force || true
    rm -rf "$work"
}
trap cleanup EXIT

# The app bundle, built and signed exactly as for the zip.
"$repo_root/packaging/macos/build-app.sh" "$binary" "$version" "$target" "$work/app"
unzip -q "$work/app/$name.zip" -d "$work/unzipped"

root="$work/root"
mkdir -p "$root/.background" "$root/Licenses"
cp -R "$work/unzipped/$name/FerroLink.app" "$root/"
cp "$work/unzipped/$name/LICENSE" "$work/unzipped/$name/"THIRD-PARTY-* "$root/Licenses/"
ln -s /Applications "$root/Applications"
cp "$assets/background.tiff" "$root/.background/"
cp "$repo_root/packaging/macos/FerroLink.icns" "$root/.VolumeIcon.icns"
if [ -z "${LAYOUT:-}" ] && [ -f "$assets/DS_Store" ]; then
    cp "$assets/DS_Store" "$root/.DS_Store"
fi

hdiutil create -quiet -volname "$volume" -srcfolder "$root" -fs HFS+ -format UDRW \
    -size 200m "$work/rw.dmg"
attached="$(hdiutil attach "$work/rw.dmg" -readwrite -noverify -noautoopen)"
device="$(printf '%s\n' "$attached" | awk '/^\/dev\// { print $1; exit }')"
mount="$(printf '%s\n' "$attached" | sed -n 's|.*\(/Volumes/.*\)$|\1|p')"
# The custom volume icon flag; SetFile comes with the Xcode command line tools.
if command -v SetFile >/dev/null; then
    SetFile -a C "$mount"
fi

if [ -n "${LAYOUT:-}" ]; then
    if [ "$mount" != "/Volumes/$volume" ]; then
        echo "eject the other '$volume' volume first: the layout stores the volume name" >&2
        exit 1
    fi
    osascript <<APPLESCRIPT
tell application "Finder"
    tell disk "$volume"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set bounds of container window to {200, 120, 860, 568}
        set options to icon view options of container window
        set arrangement of options to not arranged
        set icon size of options to 112
        set text size of options to 13
        set background picture of options to file ".background:background.tiff"
        set position of item "FerroLink.app" of container window to {170, 190}
        set position of item "Applications" of container window to {490, 190}
        set position of item "Licenses" of container window to {330, 330}
        update without registering applications
        delay 2
        close
    end tell
end tell
APPLESCRIPT
    sync
    sleep 2
    cp "$mount/.DS_Store" "$assets/DS_Store"
fi

rm -rf "$mount/.fseventsd"
sync
hdiutil detach "$device" -quiet
device=""

mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"
rm -f "$out_dir/$name.dmg"
hdiutil convert -quiet "$work/rw.dmg" -format UDZO -imagekey zlib-level=9 -o "$out_dir/$name.dmg"
# shellcheck source=packaging/macos/sign.sh
. "$repo_root/packaging/macos/sign.sh"
sign "$out_dir/$name.dmg"
notarise "$out_dir/$name.dmg"
echo "wrote $out_dir/$name.dmg"
