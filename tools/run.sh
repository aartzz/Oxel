#!/bin/sh
# Builds Oxel and signs it, so the Keychain recognises every build as the same app.
# Usage: tools/run.sh [cargo build options] -- [command to run in front, default: run the app]
# Prints the program's path with PRINT=1 instead of running it.
set -eu
cd "$(dirname "$0")/.."
# Shows its progress: a release build takes about a minute.
cargo build ${PRINT:+-q} -p oxel "$@"
profile=debug
for arg in "$@"; do [ "$arg" = --release ] && profile=release; done
built="${CARGO_TARGET_DIR:-target}/$profile"
# A small app around it, or the Dock shows a blank icon.
app="$built/Oxel.app"
bin="$app/Contents/MacOS/oxel"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
sed "s/__VERSION__/0.0.0/g" assets/Info.plist > "$app/Contents/Info.plist"
cp assets/Oxel.icns "$app/Contents/Resources/Oxel.icns"
rm -f "$bin"
cp -c "$built/oxel" "$bin" 2>/dev/null || cp "$built/oxel" "$bin"
identity=$(security find-identity -v -p codesigning | awk '/Apple Development|Developer ID Application/ {print $2; exit}')
codesign --force --sign "${identity:--}" --identifier dev.oxel.Oxel "$app" 2>/dev/null
if [ -n "${PRINT:-}" ]; then echo "$bin"; else exec "$bin"; fi
