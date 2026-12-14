#!/bin/sh
# Creates the test user from XRDP_USER / XRDP_PASSWORD at start, so no credential is in the image.
set -eu
: "${XRDP_USER:?set XRDP_USER}"
: "${XRDP_PASSWORD:?set XRDP_PASSWORD}"

id "$XRDP_USER" >/dev/null 2>&1 || useradd -m -s /bin/bash "$XRDP_USER"
printf '%s:%s\n' "$XRDP_USER" "$XRDP_PASSWORD" | chpasswd
unset XRDP_PASSWORD

# Opt-in input log for automated tests; never enable it when typing real secrets.
rm -f /etc/xrdp/xev-enabled
if [ "${XRDP_XEV:-0}" = 1 ]; then touch /etc/xrdp/xev-enabled; fi

# A self-signed certificate per container, like a fresh Windows host.
rm -f /etc/xrdp/cert.pem /etc/xrdp/key.pem
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj /CN=xrdp-test \
  -keyout /etc/xrdp/key.pem -out /etc/xrdp/cert.pem >/dev/null 2>&1
chown xrdp:xrdp /etc/xrdp/cert.pem /etc/xrdp/key.pem

/usr/sbin/xrdp-sesman
exec /usr/sbin/xrdp --nodaemon
