# Signing and notarising of the macOS app and disk image, sourced by build-app.sh and build-dmg.sh.
#
# Set by the release workflow, or by hand for a local build:
#
#   MACOS_SIGN_IDENTITY    "Developer ID Application: <name> (<team id>)"; "-" forces ad hoc
#   MACOS_NOTARY_PROFILE   a profile made with `xcrun notarytool store-credentials ferrolink`
#   MACOS_NOTARY_KEYCHAIN  the keychain that holds the profile, when it is not the login keychain
#
# Without MACOS_SIGN_IDENTITY the one "Developer ID Application" certificate of the keychain is
# used, else the signature is ad hoc. Nothing is sent to Apple without MACOS_NOTARY_PROFILE.
#
# The certificate also decides whether "Always Allow" on a saved password survives the next build:
# macOS keeps that answer per Team ID, which an ad-hoc build does not have.

sign_identity="${MACOS_SIGN_IDENTITY:-}"
if [ -z "$sign_identity" ]; then
    found="$(security find-identity -v -p codesigning |
        sed -n 's/.*"\(Developer ID Application: .*\)"$/\1/p' | sort -u)"
    if [ -n "$found" ] && [ "$(printf '%s\n' "$found" | wc -l)" -eq 1 ]; then
        sign_identity="$found"
    else
        sign_identity="-"
        echo "signing ad hoc: macOS will ask for saved passwords again after each build"
    fi
fi

notarises() {
    [ "$sign_identity" != "-" ] && [ -n "${MACOS_NOTARY_PROFILE:-}" ]
}

# Signs an app bundle or a disk image.
sign() {
    local args=(--force --sign "$sign_identity")
    if [ "$sign_identity" != "-" ]; then
        # A trusted time stamp is a call to Apple, needed only for notarising.
        if notarises; then args+=(--timestamp); else args+=(--timestamp=none); fi
        # The hardened runtime, which Apple asks for.
        case "$1" in *.app) args+=(--options runtime) ;; esac
    fi
    codesign "${args[@]}" "$1"
    codesign --verify --strict "$1"
}

_notarytool() {
    local args=("$@" --keychain-profile "$MACOS_NOTARY_PROFILE")
    [ -z "${MACOS_NOTARY_KEYCHAIN:-}" ] || args+=(--keychain "$MACOS_NOTARY_KEYCHAIN")
    xcrun notarytool "${args[@]}"
}

# Sends a signed app or disk image to Apple and attaches the ticket. Does nothing without a profile.
notarise() {
    notarises || return 0
    local path="$1" tmp upload result status id
    tmp="$(mktemp -d)"
    upload="$path"
    case "$path" in
        *.app) # the service takes archives, not folders
            upload="$tmp/app.zip"
            ditto -c -k --keepParent "$path" "$upload"
            ;;
    esac
    result="$tmp/result.json"
    _notarytool submit "$upload" --wait --timeout 30m --output-format json >"$result" || true
    # The exit code alone does not tell: a refused submission can end with 0.
    status="$(plutil -extract status raw -o - "$result" 2>/dev/null || true)"
    if [ "$status" != "Accepted" ]; then
        echo "notarising $(basename "$path") failed:" >&2
        cat "$result" >&2
        id="$(plutil -extract id raw -o - "$result" 2>/dev/null || true)"
        [ -z "$id" ] || _notarytool log "$id" >&2 || true
        rm -rf "$tmp"
        return 1
    fi
    rm -rf "$tmp"
    xcrun stapler staple "$path"
}
