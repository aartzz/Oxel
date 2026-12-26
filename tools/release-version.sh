#!/bin/sh
# Read the workspace package version without resolving or downloading dependencies.
set -eu
cd "$(dirname "$0")/.."
version=$(awk -F '"' '
  /^\[workspace\.package\]/ { package = 1; next }
  /^\[/ { package = 0 }
  package && /^version[[:space:]]*=/ { print $2; exit }
' Cargo.toml)
if ! printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9]+([.-][A-Za-z0-9]+)*)?$'; then
  echo "Expected a three-part workspace version with an optional prerelease suffix" >&2
  exit 1
fi
case "${1:-}" in
  "") printf '%s\n' "$version" ;;
  --deb) printf '%s\n' "$version" | sed 's/-/~/' ;;
  *) echo "Usage: sh tools/release-version.sh [--deb]" >&2; exit 1 ;;
esac
