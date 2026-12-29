#!/usr/bin/env bash
# Exports only the "Developer ID Application" certificate and its private key from the login
# keychain into a password-protected .p12, for the MACOS_CERTIFICATE_P12 secret.
#
# Usage: packaging/macos/export-certificate.sh [output.p12]   (default ~/Desktop/certificate-ferrolink.p12)
#
# `security export` can only export all identities at once, so they are exported to a private
# temporary folder, the wanted one is picked out and everything else is removed again.
# macOS asks to allow the export of each private key. Delete the .p12 after uploading it.
set -euo pipefail
umask 077

out="${1:-$HOME/Desktop/certificate-ferrolink.p12}"
openssl=/usr/bin/openssl # the system's: its .p12 files can be imported by `security`

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

read -rsp "New password for the .p12 (you set it as MACOS_CERTIFICATE_PASSWORD): " P12_PASSWORD
echo
read -rsp "Repeat: " repeated
echo
if [ -z "$P12_PASSWORD" ] || [ "$P12_PASSWORD" != "$repeated" ]; then
    echo "the passwords are empty or differ" >&2
    exit 1
fi
export P12_PASSWORD

# A throwaway password for the intermediate file, so the real one is never a command argument.
ALL_PASSWORD="$("$openssl" rand -hex 24)"
export ALL_PASSWORD
security export -k "$HOME/Library/Keychains/login.keychain-db" -t identities -f pkcs12 \
    -P "$ALL_PASSWORD" -o "$tmp/all.p12"
"$openssl" pkcs12 -in "$tmp/all.p12" -passin env:ALL_PASSWORD -nodes -out "$tmp/all.pem" 2>/dev/null

# One file per certificate and per key.
awk -v dir="$tmp" '
    /-----BEGIN .*CERTIFICATE-----/ { file = dir "/cert" ++c ".pem" }
    /-----BEGIN .*PRIVATE KEY-----/ { file = dir "/key" ++k ".pem" }
    file { print > file }
    /-----END / { file = "" }
' "$tmp/all.pem"

cert=""
for f in "$tmp"/cert*.pem; do
    if "$openssl" x509 -in "$f" -noout -subject | grep -q "Developer ID Application"; then
        cert="$f"
    fi
done
[ -n "$cert" ] || { echo "no Developer ID Application certificate in the login keychain" >&2; exit 1; }

wanted="$("$openssl" x509 -in "$cert" -noout -pubkey)"
key=""
for f in "$tmp"/key*.pem; do
    if [ "$("$openssl" pkey -in "$f" -pubout 2>/dev/null)" = "$wanted" ]; then
        key="$f"
    fi
done
[ -n "$key" ] || { echo "the private key of the certificate was not exported" >&2; exit 1; }

"$openssl" pkcs12 -export -inkey "$key" -in "$cert" -name "Developer ID Application" \
    -passout env:P12_PASSWORD -out "$out"
echo "wrote $out"
"$openssl" x509 -in "$cert" -noout -subject -enddate
