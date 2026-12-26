#!/bin/sh
# Run on x86_64 Linux after cargo build --release -p oxel.
set -eu
cd "$(dirname "$0")/.."
deb_version=$(sh tools/release-version.sh --deb)
test "$(dpkg --print-architecture)" = amd64
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
install -Dm755 target/release/oxel "$stage/usr/bin/oxel"
strip --strip-unneeded "$stage/usr/bin/oxel"
install -Dm644 LICENSE "$stage/usr/share/doc/oxel/copyright"
mkdir -p "$stage/DEBIAN" "$stage/usr/share/applications" "$stage/usr/share/icons/hicolor/256x256/apps" dist
convert assets/icon.webp -resize 256x256 "$stage/usr/share/icons/hicolor/256x256/apps/oxel.png"
cat > "$stage/usr/share/applications/oxel.desktop" <<'DESKTOP'
[Desktop Entry]
Name=Oxel
Comment=GitHub and Git desktop client
Type=Application
Exec=oxel
Icon=oxel
Categories=Development;RevisionControl;
Terminal=false
DESKTOP
desktop-file-validate "$stage/usr/share/applications/oxel.desktop"
# Resolve linked library versions from the builder. Git and the Vulkan loader
# are runtime requirements that may not appear in the ELF dependency list.
mkdir "$stage/debian"
touch "$stage/debian/control"
deps=$(cd "$stage" && dpkg-shlibdeps -O usr/bin/oxel | sed -n 's/^shlibs:Depends=//p')
test -n "$deps"
rm -r "$stage/debian"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: oxel
Version: $deb_version
Architecture: amd64
Maintainer: Oxel contributors <froziiik@users.noreply.github.com>
Homepage: https://github.com/froziiik/Oxel
Depends: git, libvulkan1, $deps
Description: GitHub and Git desktop client
CONTROL
out="dist/oxel_${deb_version}_amd64.deb"
dpkg-deb --root-owner-group --build "$stage" "$out"
test "$(dpkg-deb --field "$out" Version)" = "$deb_version"
