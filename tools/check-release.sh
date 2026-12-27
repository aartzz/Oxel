#!/bin/sh
# Exercise the release gates using fixtures, without creating a tag.
set -eu
cd "$(dirname "$0")/.."
# Also check the actual release candidate, before the tag is created.
sh tools/release-notes.sh "v$(sh tools/release-version.sh)" >/dev/null
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/tools"
cp tools/release-version.sh tools/release-notes.sh "$tmp/tools/"
cd "$tmp"
printf '%s\n' '[workspace.package]' 'version = "0.1.0-rc1"' '[workspace.dependencies]' > Cargo.toml
printf '%s\n' '## 0.1.0-rc1' 'Preview' '## 0.0.1' 'Earlier' > CHANGELOG.md
test "$(sh tools/release-version.sh --deb)" = '0.1.0~rc1'
test "$(sh tools/release-notes.sh v0.1.0-rc1)" = Preview
if sh tools/release-notes.sh v0.1.0 2>/dev/null; then exit 1; fi
printf '%s\n' '## 0.1.0-rc1' '' '## 0.0.1' 'Earlier' > CHANGELOG.md
if sh tools/release-notes.sh v0.1.0-rc1 >/dev/null; then exit 1; fi
printf '%s\n' '[workspace.package]' 'version = "0.1.0"' > Cargo.toml
test "$(sh tools/release-version.sh --deb)" = '0.1.0'
printf '%s\n' '## 0.1.0' 'First' '## 0.1.0' 'Duplicate' > CHANGELOG.md
if sh tools/release-notes.sh v0.1.0 >/dev/null; then exit 1; fi
printf '%s\n' '[package]' 'version = "1.0.0"' > Cargo.toml
if sh tools/release-version.sh 2>/dev/null; then exit 1; fi
printf '%s\n' '[workspace.package]' 'version = "0.2.0-beta.2"' > Cargo.toml
test "$(sh tools/release-version.sh --deb)" = '0.2.0~beta.2'
