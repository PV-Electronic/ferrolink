#!/bin/sh
# Starts xrdp with Standard RDP Security in a local container.
#   XRDP_USER=... XRDP_PASSWORD=... xrdp/run.sh [crypt_level] [port]
# Stop with: podman stop s8-xrdp
set -eu
: "${XRDP_USER:?set XRDP_USER}"
: "${XRDP_PASSWORD:?set XRDP_PASSWORD}"
level=${1:-high}
port=${2:-13489}
here=$(cd "$(dirname "$0")" && pwd)
podman build -q -t ferrolink-s8-xrdp -f "$here/../../s1/xrdp/Containerfile" "$here/../../s1/xrdp" >/dev/null
podman run -d --rm --name s8-xrdp -e XRDP_USER -e XRDP_PASSWORD -p "127.0.0.1:$port:3389" \
  --entrypoint /bin/sh ferrolink-s8-xrdp -c "
    sed -i -e 's/^security_layer=.*/security_layer=rdp/' -e 's/^crypt_level=.*/crypt_level=$level/' \
      /etc/xrdp/xrdp.ini && exec /entrypoint.sh"
