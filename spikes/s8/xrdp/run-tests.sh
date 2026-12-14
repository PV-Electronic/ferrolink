#!/bin/sh
# Runs crates/ferrolink-transport/tests/rdpsec_xrdp.rs against xrdp (security_layer=rdp) for
# crypt_level none, low, medium and high. Needs podman (or set PODMAN=docker). Starts and stops
# only the container `s8-xrdp`; credentials are random and live only in this process.
#   spikes/s8/xrdp/run-tests.sh [level...]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
: "${PODMAN:=podman}"
port=13489
levels=${*:-"none low medium high"}
XRDP_USER=rdptest
XRDP_PASSWORD="t$(openssl rand -hex 8)"
export XRDP_USER XRDP_PASSWORD
trap '$PODMAN stop s8-xrdp >/dev/null 2>&1 || true' EXIT
for level in $levels; do
  $PODMAN stop s8-xrdp >/dev/null 2>&1 || true
  sh "$here/run.sh" "$level" "$port" >/dev/null
  sleep 6
  case $level in none) bits=0 ;; low) bits=${LOW_BITS:-40} ;; medium) bits=40 ;; *) bits=128 ;; esac
  echo "== crypt_level=$level (expect $bits bit)"
  FERROLINK_XRDP_HOST=127.0.0.1 FERROLINK_XRDP_PORT=$port \
  FERROLINK_XRDP_USER=$XRDP_USER FERROLINK_XRDP_PASSWORD=$XRDP_PASSWORD \
  FERROLINK_XRDP_EXPECT_BITS=$bits \
    cargo test --manifest-path "$root/Cargo.toml" -p ferrolink-transport --test rdpsec_xrdp \
      -- --ignored --nocapture --test-threads=1
done
