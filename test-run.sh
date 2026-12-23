#!/usr/bin/env bash
# Starts the newest test build of this project and follows its log (tail -f).
# The build is not installed: it is unpacked from target/installers into target/test-run.
# It uses its own settings folder, so your real connections are not touched.
#
# Usage: ./test-run.sh [--logs-only]
#   TEST_CONFIG=<folder>   settings folder, default $HOME/FerroLink-Test
# Stop with Ctrl+C: this ends the log view, the app keeps running.
set -euo pipefail

root="$(cd "$(dirname "$0")" && pwd)"
config="${TEST_CONFIG:-$HOME/FerroLink-Test}"
logs="$config/logs"
run="$root/target/test-run"

# The newest folder under target/installers holding a macOS zip or a Linux archive.
case "$(uname -s)" in
    Darwin) pattern='*/macos-universal/*-macos-universal.zip' ;;
    *)      pattern='*/linux-*/*.tar.*' ;;
esac
newest=""
for file in "$root"/target/installers/$pattern; do
    [ -f "$file" ] || continue
    if [ -z "$newest" ] || [ "$file" -nt "$newest" ]; then newest="$file"; fi
done
if [ -z "$newest" ]; then
    echo "no test build found under $root/target/installers" >&2
    exit 1
fi

mkdir -p "$logs"
if [ "${1:-}" != "--logs-only" ]; then
    echo "test build: ${newest#"$root/"}"
    rm -rf "$root/target/test-run"
    mkdir -p "$run"
    case "$newest" in
        *.zip) unzip -q "$newest" -d "$run" ;;
        *)     tar -xf "$newest" -C "$run" ;;
    esac
    if [ "$(uname -s)" = "Darwin" ]; then
        app="$(find "$run" -maxdepth 2 -name '*.app' | head -n 1)"
        open -n "$app" --args --config "$config" --debug
    else
        binary="$(find "$run" -type f -name ferrolink | head -n 1)"
        "$binary" --config "$config" --debug >/dev/null 2>&1 &
    fi
fi

echo "settings: $config"
echo "logs:     $logs (Ctrl+C ends this view)"

# Every process writes its own file (launcher and each session), so new files are added
# to the view as they appear.
tails=()
cleanup() { [ "${#tails[@]}" -eq 0 ] || kill "${tails[@]}" 2>/dev/null || true; }
trap cleanup EXIT INT TERM
shown=$'\n'
first=1
while true; do
    for log in "$logs"/*.log; do
        [ -f "$log" ] || continue
        case "$shown" in *$'\n'"$log"$'\n'*) continue ;; esac
        shown+="$log"$'\n'
        # Files from earlier runs are followed from their end only.
        if [ "$first" -eq 1 ]; then start=0; else start=+1; fi
        tail -n "$start" -f "$log" &
        tails+=("$!")
    done
    first=0
    sleep 1
done
