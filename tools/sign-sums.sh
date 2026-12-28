#!/bin/sh
# Signs a release's SHA256SUMS for updates inside the app, as FILE.sig. The names in it hold the version, so an old
# release can't pass for a new one. Usage: OXEL_UPDATE_KEY="$(cat update-key.pem)" tools/sign-sums.sh FILE
set -eu
root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
[ -n "${OXEL_UPDATE_KEY:-}" ] || { echo "OXEL_UPDATE_KEY is missing: see tools/make-signing-keys.sh" >&2; exit 1; }
openssl=openssl
for each in /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do [ ! -x "$each" ] || openssl=$each; done
place=$(mktemp -d)
trap 'rm -rf "$place"' EXIT
(umask 077; printf '%s\n' "$OXEL_UPDATE_KEY" > "$place/key")
"$openssl" pkey -in "$place/key" -pubout -outform DER > "$place/public"
if [ "$(tail -c 32 "$place/public" | od -An -v -tx1 | tr -d ' \n')" != "$(cat "$root/assets/update-key.pub")" ]; then
  echo "This key isn't the one that Oxel knows from assets/update-key.pub." >&2
  exit 1
fi
"$openssl" pkeyutl -sign -rawin -inkey "$place/key" -in "$1" -out "$1.sig"
"$openssl" pkeyutl -verify -rawin -pubin -keyform DER -inkey "$place/public" -in "$1" -sigfile "$1.sig"
