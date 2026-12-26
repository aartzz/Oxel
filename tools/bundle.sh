#!/usr/bin/env sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN="$TARGET_DIR/release/oxel"

if [ ! -f "$BIN" ]; then
  echo "error: release binary not found at $BIN" >&2
  echo "hint: run 'cargo build --release -p oxel' first" >&2
  exit 1
fi

# Read workspace version from [workspace.package] in Cargo.toml.
VERSION="$(awk '
  /^\[workspace\.package\]/ { in_section = 1; next }
  /^\[/ { in_section = 0 }
  in_section && /^version[[:space:]]*=/ {
    sub(/^[^"]*"/, "")
    sub(/".*$/, "")
    print
    exit
  }
' "$ROOT/Cargo.toml")"

if [ -z "$VERSION" ]; then
  echo "error: could not determine version from $ROOT/Cargo.toml" >&2
  exit 1
fi

DIST="$ROOT/dist"
# Keep local packaging checks separate from a copy of Oxel in use.
if [ -n "${OXEL_DIST:-}" ]; then
  DIST=$(mktemp -d "$OXEL_DIST/oxel.XXXXXXXX")
fi
APP="$DIST/Oxel.app"
DMG="$DIST/Oxel-$VERSION.dmg"
STAGING="$DIST/.dmg-staging"

cleanup() {
  rm -rf "$STAGING"
}
trap cleanup EXIT INT TERM

mkdir -p "$DIST"
rm -rf "$APP" "$DMG" "$STAGING"

# Assemble the .app bundle.
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

sed "s/__VERSION__/$VERSION/g" "$ROOT/assets/Info.plist" > "$APP/Contents/Info.plist"

if [ -f "$ROOT/assets/Oxel.icns" ]; then
  cp "$ROOT/assets/Oxel.icns" "$APP/Contents/Resources/Oxel.icns"
fi

if [ -f "$ROOT/LICENSE" ]; then
  cp "$ROOT/LICENSE" "$APP/Contents/Resources/LICENSE"
fi

cp "$BIN" "$APP/Contents/MacOS/oxel"
chmod +x "$APP/Contents/MacOS/oxel"

# Strip local symbols in the bundled copy before signing.
strip -x "$APP/Contents/MacOS/oxel"

# Sign with $OXEL_SIGN_IDENTITY or ad hoc (-) when unset.
IDENTITY="${OXEL_SIGN_IDENTITY:--}"
case "$IDENTITY" in
  "Developer ID Application"*)
    codesign --force --options runtime --timestamp \
      --entitlements "$ROOT/assets/entitlements.plist" \
      --identifier dev.oxel.Oxel \
      --sign "$IDENTITY" "$APP"
    ;;
  *)
    codesign --force --options runtime \
      --entitlements "$ROOT/assets/entitlements.plist" \
      --identifier dev.oxel.Oxel \
      --sign "$IDENTITY" "$APP"
    ;;
esac

codesign --verify --strict "$APP"

# Build the DMG from a staging directory inside dist/.
mkdir -p "$STAGING"
cp -R "$APP" "$STAGING/Oxel.app"
ln -s /Applications "$STAGING/Applications"

hdiutil create -volname "Oxel" -srcfolder "$STAGING" -ov -format UDZO "$DMG" >/dev/null

# Sign the DMG when using a real signing identity.
if [ "$IDENTITY" != "-" ]; then
  case "$IDENTITY" in
    "Developer ID Application"*)
      codesign --force --timestamp --sign "$IDENTITY" "$DMG"
      ;;
    *)
      codesign --force --sign "$IDENTITY" "$DMG"
      ;;
  esac
fi

# Optionally notarize and staple the DMG.
if [ -n "${NOTARY_PROFILE:-}" ]; then
  # In CI the profile is in a keychain of its own.
  xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" \
    ${NOTARY_KEYCHAIN:+--keychain "$NOTARY_KEYCHAIN"} --wait
  xcrun stapler staple "$DMG"
fi

printf '%s\n%s\n' "$APP" "$DMG"
