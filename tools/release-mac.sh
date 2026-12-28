#!/bin/sh
# Does on this Mac what CI's Mac job does for a release: tests, speed, a universal DMG, and a start of both architectures.
# It takes only what is committed, from a folder of its own, so other work can go on in this one.
#
# Usage: tools/release-mac.sh            Checks and builds. Nothing leaves this Mac.
#        tools/release-mac.sh --draft    Then also pushes the tag and makes a draft of the release. Publishing it is up to you.
#
# It is a script and not a runner of GitHub's, because in a public repository a pull request could run anything on it.
set -eu
draft=
case "${1:-}" in
  "") ;;
  --draft) draft=1 ;;
  *) echo "Usage: tools/release-mac.sh [--draft]" >&2; exit 1 ;;
esac
[ "$(uname)" = Darwin ] || { echo "This one is for the Mac." >&2; exit 1; }
root="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)"
cd "$root"
commit=$(git rev-parse HEAD)
tag="v$(git show HEAD:Cargo.toml | awk -F '"' '/^\[workspace\.package\]/ {on=1} on && /^version/ {print $2; exit}')"

if [ -n "$draft" ]; then
  git fetch --quiet origin main
  git merge-base --is-ancestor "$commit" origin/main || { echo "Push $commit to main first." >&2; exit 1; }
  there=$(git ls-remote origin "refs/tags/$tag" | cut -f1)
  if [ -n "$there" ] && [ "$there" != "$commit" ]; then echo "$tag is on GitHub already, at $there." >&2; exit 1; fi
  if gh release view "$tag" >/dev/null 2>&1; then echo "There is a release $tag already." >&2; exit 1; fi
fi

# A path without the user's name, since some of it ends up in the program.
work=$(mktemp -d /private/tmp/oxel-release.XXXXXX)
src="$work/src"
mounted=
cleanup() {
  [ -z "$mounted" ] || hdiutil detach "$work/mount" >/dev/null 2>&1 || true
  git -C "$root" worktree remove --force "$src" 2>/dev/null || true
  rmdir "$work/mount" "$work" 2>/dev/null || true
}
trap cleanup EXIT
trap 'exit 1' INT TERM
git worktree add --quiet --detach "$src" "$commit"
out="$root/dist/release/$tag"
mkdir -p "$out" "$root/dist/release/target"
careful="$src/tools/careful.sh"
step() { printf '\n== %s (%s)\n' "$1" "$(date +%H:%M)"; }
cd "$src"
echo "Oxel $tag from $commit"

step "Version, notes, licenses, format"
sh tools/check-release.sh
sh tools/release-notes.sh "$tag" > "$out/notes.md"
python3 -I tools/libraries.py --check
cargo fmt --all --check

step "Clippy and tests"
CARGO_TARGET_DIR="$root/target" "$careful" cargo clippy --locked --workspace --all-targets -- -D warnings
CARGO_TARGET_DIR="$root/target" "$careful" cargo test --locked --workspace

step "Release builds"
# Without these, the program names folders of this Mac in its panics.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
export RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$src=/oxel --remap-path-prefix=$HOME=/home"
export CFLAGS="-ffile-prefix-map=$HOME=/home" CXXFLAGS="-ffile-prefix-map=$HOME=/home"
ln -s "$root/dist/release/target" target
"$careful" cargo build --release --locked -p oxel -p testkit
rustup target list --installed | grep -qx x86_64-apple-darwin || rustup target add x86_64-apple-darwin
"$careful" cargo build --release --locked -p oxel --target x86_64-apple-darwin

step "Speed"
python3 tools/measure.py --demo --check
python3 tools/measure.py --large --check
python3 tools/measure.py --rounds 100 --check

step "Universal DMG"
mkdir -p target/universal/release
lipo -create target/release/oxel target/x86_64-apple-darwin/release/oxel -output target/universal/release/oxel
# Signed like CI's, with the folder that tools/make-signing-keys.sh made.
if [ -n "${OXEL_SIGNING_KEYS:-}" ]; then
  CERTIFICATE_PASSWORD="$(cat "$OXEL_SIGNING_KEYS/certificate-password.txt")" \
    CARGO_TARGET_DIR="$src/target/universal" tools/bundle-signed.sh "$OXEL_SIGNING_KEYS/certificate.p12"
elif [ -n "$draft" ]; then
  echo "A release needs OXEL_SIGNING_KEYS=FOLDER, with the certificate." >&2
  exit 1
else
  CARGO_TARGET_DIR="$src/target/universal" tools/bundle.sh
fi
dmg="Oxel-${tag#v}.dmg"
cp "dist/$dmg" "$out/$dmg"

step "Checking the DMG"
hdiutil verify -quiet "$out/$dmg"
mkdir "$work/mount"
hdiutil attach -quiet -readonly -nobrowse -mountpoint "$work/mount" "$out/$dmg"
mounted=1
program="$work/mount/Oxel.app/Contents/MacOS/oxel"
lipo "$program" -verify_arch arm64
lipo "$program" -verify_arch x86_64
codesign --verify --strict --deep --all-architectures "$work/mount/Oxel.app"
if strings - "$program" | grep -F "$HOME" | head -5 | grep .; then
  echo "The program names folders of this Mac." >&2
  exit 1
fi
python3 tools/smoke-package.py "$program"
if /usr/bin/arch -x86_64 /usr/bin/true 2>/dev/null; then
  python3 tools/smoke-package.py --arch x86_64 "$program"
else
  echo "warning: without Rosetta the Intel half wasn't started" >&2
fi
(cd "$out" && shasum -a 256 "$dmg" > SHA256SUMS && cat SHA256SUMS)

if [ -n "$draft" ]; then
  step "Draft"
  git -C "$root" rev-parse -q --verify "refs/tags/$tag" >/dev/null || git -C "$root" tag "$tag" "$commit"
  [ "$(git -C "$root" rev-parse "$tag^{commit}")" = "$commit" ] || { echo "$tag is another commit here." >&2; exit 1; }
  set -- --draft --verify-tag --title "Oxel $tag" --notes-file "$out/notes.md"
  case "$tag" in *-*) set -- "$@" --prerelease ;; esac
  # The draft may come before CI's own: that one then puts its packages for all three systems into it.
  git -C "$root" push origin "refs/tags/$tag"
  gh release create "$tag" "$@" "$out/$dmg" "$out/SHA256SUMS"
fi
step "Done: $out"
