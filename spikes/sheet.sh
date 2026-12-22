#!/bin/zsh
# Side-by-side sheet, native on the left and Chromium on the right: sheet.sh out.png width name...
cd ${0:a:h}; out=$PWD/$1; w=$2; shift 2; profile=$(mktemp -d); page=$PWD/data/sheet-$$.html; rm -f $out
{ echo "<style>body{margin:0;background:#777;display:flex;flex-wrap:wrap;gap:8px}div{display:flex;gap:2px;align-items:flex-start}img{width:${w}px;height:360px;object-fit:cover;object-position:top;display:block}</style>"; for n in $@; do echo "<div><img src=shots/native-$n.png><img src=shots/web-$n.png></div>"; done } > $page
rows=$(( ($# + (1720 / (2*w)) - 1) / (1720 / (2*w)) )); h=$(( rows * 368 ))
/Applications/Chromium.app/Contents/MacOS/Chromium --headless=new --user-data-dir=$profile --no-first-run --hide-scrollbars --allow-file-access-from-files --window-size=1730,$h --screenshot=$out "file://$page" >/dev/null 2>&1 &
pid=$!; for i in {1..60}; do [[ -s $out ]] && break; sleep 0.25; done; sleep 0.3; kill $pid 2>/dev/null; wait $pid 2>/dev/null; rm -rf $profile $page
