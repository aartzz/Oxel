#!/bin/sh
# Reject a tag that would ship a different version or empty release notes.
set -eu
cd "$(dirname "$0")/.."
version=$(sh tools/release-version.sh)
if [ -z "$version" ] || [ "${1:-}" != "v$version" ]; then
  echo "Expected the workspace tag v$version" >&2
  exit 1
fi
awk -v wanted="## $version" '
  /^## / {active = ($0 == wanted); if (active) sections++; next}
  active {print; if (NF) found=1}
  END {if (!found || sections != 1) exit 1}
' CHANGELOG.md
