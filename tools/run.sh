#!/bin/sh
# Builds Oxel and signs it, so the Keychain recognises every build as the same app.
# Usage: tools/run.sh [cargo build options] -- [command to run in front, default: run the app]
# Prints the program's path with PRINT=1 instead of running it.
set -eu
cd "$(dirname "$0")/.."
cargo build -q -p oxel "$@"
profile=debug
for arg in "$@"; do [ "$arg" = --release ] && profile=release; done
bin="${CARGO_TARGET_DIR:-target}/$profile/oxel"
identity=$(security find-identity -v -p codesigning | awk '/Apple Development|Developer ID Application/ {print $2; exit}')
codesign --force --sign "${identity:--}" --identifier dev.oxel.Oxel "$bin" 2>/dev/null
if [ -n "${PRINT:-}" ]; then echo "$bin"; else exec "$bin"; fi
