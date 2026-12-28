#!/bin/sh
# Runs tools/bundle.sh with the certificate from a .p12 file, in a keychain of its own that is gone afterwards.
# Usage: CERTIFICATE_PASSWORD=… tools/bundle-signed.sh FILE.p12
# NOTARY_KEY_FILE, NOTARY_KEY_ID and NOTARY_ISSUER notarize it too, which needs Apple's certificate.
set -eu
root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
place=$(mktemp -d)
chain="$place/oxel.keychain-db"
lock=$(uuidgen)
trap 'security delete-keychain "$chain" 2>/dev/null; rm -rf "$place"' EXIT
security create-keychain -p "$lock" "$chain"
security set-keychain-settings -lut 7200 "$chain"
security unlock-keychain -p "$lock" "$chain"
security import "$1" -k "$chain" -P "$CERTIFICATE_PASSWORD" -T /usr/bin/codesign > /dev/null
security set-key-partition-list -S apple-tool:,apple: -s -k "$lock" "$chain" > /dev/null
# codesign in macOS 15 only finds a certificate in the list of keychains. Newer ones don't need that, so your own list stays.
[ -z "${CI:-}" ] || security list-keychains -d user -s "$chain" login.keychain-db
# Without -v: macOS doesn't trust a certificate of our own, but signs with it.
found=$(security find-identity -p codesigning "$chain" | grep -m 1 '^ *1) ') || { echo "No certificate for signing in $1" >&2; exit 1; }
case "$found" in
  *'"Developer ID Application'*)
    [ -n "${CI:-}" ] || { echo "Apple's certificate needs the list of keychains, which only CI may change." >&2; exit 1; }
    OXEL_SIGN_IDENTITY=$(printf %s "$found" | sed 's/^[^"]*"\(.*\)".*/\1/')
    ;;
  *) OXEL_SIGN_IDENTITY=$(printf %s "$found" | awk '{print $2}') ;;
esac
export OXEL_SIGN_IDENTITY OXEL_SIGN_KEYCHAIN="$chain"
if [ -n "${NOTARY_KEY_FILE:-}" ]; then
  xcrun notarytool store-credentials oxel --keychain "$chain" --key "$NOTARY_KEY_FILE" \
    --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
  export NOTARY_PROFILE=oxel NOTARY_KEYCHAIN="$chain"
fi
"$root/tools/bundle.sh"
