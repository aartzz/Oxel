#!/bin/zsh
# Screenshot documents natively and in Chromium: shots.sh name...   -> data/shots/{native,web}-name.png
cd ${0:a:h}; mkdir -p data/shots; profile=$(mktemp -d)
native() { printf 'wait 900\nscreenshot data/shots/native-%s.png\nquit\n' $1 | GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=860x1000 ./target/release/comment data/html/$1.html 2>&1 | grep -E '"ok":false|panick' }
# Headless Chromium writes the picture but does not exit, so stop our own copy once the file is there.
web() {
  local out=$PWD/data/shots/web-$1.png; rm -f $out
  /Applications/Chromium.app/Contents/MacOS/Chromium --headless=new --user-data-dir=$profile/$1 --no-first-run --force-device-scale-factor=2 --hide-scrollbars --allow-file-access-from-files --window-size=860,1000 --screenshot=$out "file://$PWD/data/ref/$1.html" >/dev/null 2>&1 &
  local pid=$!; for i in {1..60}; do [[ -s $out ]] && break; sleep 0.25; done; sleep 0.3; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
n=0; for f in $@; do native $f & web $f & ((++n % 6 == 0)) && wait; done; wait; rm -rf $profile
ls data/shots | wc -l
