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

# Places the icons over a picture, which only the Finder can do. It opens a window for that, so only CI does it by
# itself. `OXEL_DMG_LOOK=1` does it here, too. A window that can't be arranged costs only its look.
arrange() {
  volume=$(hdiutil attach "$1" -readwrite -noverify -noautoopen | awk -F'\t' '/\/Volumes\//{print $NF}')
  [ -n "$volume" ] || return 1
  done=0
  osascript - "$(basename "$volume")" <<'LOOK' || done=1
on run {volume}
  with timeout of 60 seconds
    tell application "Finder" to tell disk volume
      open
      set w to container window
      set current view of w to icon view
      set toolbar visible of w to false
      set statusbar visible of w to false
      set bounds of w to {200, 200, 800, 628}
      set o to icon view options of w
      set arrangement of o to not arranged
      set icon size of o to 112
      set background picture of o to file ".look:dmg.tiff"
      set position of item "Oxel.app" to {160, 190}
      set position of item "Applications" to {440, 190}
      update without registering applications
      delay 2
      close
    end tell
  end timeout
end run
LOOK
  sync
  hdiutil detach "$volume" >/dev/null || { sleep 5; hdiutil detach -force "$volume" >/dev/null; }
  return $done
}

if [ -n "${CI:-}${OXEL_DMG_LOOK:-}" ]; then
  mkdir "$STAGING/.look"
  cp "$ROOT/assets/dmg.tiff" "$STAGING/.look/dmg.tiff"
  DRAFT="$DIST/.draft.dmg"
  rm -f "$DRAFT"
  hdiutil create -volname "Oxel" -srcfolder "$STAGING" -ov -format UDRW -fs HFS+ "$DRAFT" >/dev/null
  arrange "$DRAFT" || echo "warning: the DMG's window has no picture, because the Finder didn't answer" >&2
  hdiutil convert "$DRAFT" -ov -format UDZO -o "$DMG" >/dev/null
  rm -f "$DRAFT"
else
  hdiutil create -volname "Oxel" -srcfolder "$STAGING" -ov -format UDZO "$DMG" >/dev/null
fi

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
