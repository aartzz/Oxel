#!/bin/sh
# Check the packages that CI built for the three systems and write one SHA256SUMS for the release.
# Usage: tools/release-packages.sh FOLDER, with the content of CI's three artifacts in it.
set -eu
cd "$1"
for kind in '*.dmg' '*.exe' '*.deb' '*.AppImage'; do
  # shellcheck disable=SC2086
  set -- $kind
  if [ $# != 1 ] || [ ! -f "$1" ]; then
    echo "Expected one $kind, found: $*" >&2
    exit 1
  fi
done
# PowerShell ends its lines with a carriage return.
cat SHA256SUMS linux.sha256 windows.sha256 | tr -d '\r' > all.sha256
sha256sum --check all.sha256
[ "$(wc -l < all.sha256)" -eq 4 ] || { echo "Expected a checksum for each of the four packages" >&2; exit 1; }
rm all.sha256 linux.sha256 windows.sha256
# GitHub turns the ~ of a Debian version into a dot, and then the name in SHA256SUMS would be wrong.
for deb in *~*.deb; do
  [ ! -f "$deb" ] || mv "$deb" "$(printf %s "$deb" | tr '~' '-')"
done
sha256sum -- *.dmg *.exe *.deb *.AppImage > SHA256SUMS
cat SHA256SUMS
