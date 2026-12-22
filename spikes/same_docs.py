"""Q4, same content: every document in one Chromium page, scrolled to the end like the native window."""
import pathlib, re, shutil, subprocess, tempfile, time
src = open("memory.py").read(); exec(src[:src.index("def native")])
ref = sorted((root / "data/ref").glob("*.html")); first = ref[0].read_text()
head = first[:first.index("<div class=box>")]
page = root / "data/all.html"
page.write_text(head + "".join(f.read_text()[len(head):] for f in ref) + "<script>onload=()=>{let t=()=>{scrollBy(0,100);if(scrollY+innerHeight<document.body.scrollHeight-2)requestAnimationFrame(t);else document.title='done'};t()}</script>")
profile = tempfile.mkdtemp()
b = subprocess.Popen(["/Applications/Chromium.app/Contents/MacOS/Chromium", "--headless=new", f"--user-data-dir={profile}", "--no-first-run", "--remote-debugging-port=0", "--window-size=860,1000", "--allow-file-access-from-files", f"file://{page}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
def tree():
    ps = [tuple(map(int, l.split())) for l in subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines()]
    pids = {b.pid}
    for _ in range(4): pids |= {p for p, pp in ps if pp in pids}
    return pids
import json, urllib.request
try:
    f = pathlib.Path(profile, "DevToolsActivePort"); end = time.time() + 45; title = ""
    while not f.exists(): time.sleep(.2)
    port = f.read_text().split()[0]
    while title != "done" and time.time() < end:
        time.sleep(.5); title = next((t["title"] for t in json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list")) if t["type"] == "page"), "")
    time.sleep(2); m = sorted(map(footprint, tree()), reverse=True)
    print(f"Chromium, same 109 documents, scrolled to the end: {sum(m):.0f} MB in {len(m)} processes (largest {m[0]:.0f}), finished: {title == 'done'}")
finally:
    b.terminate(); b.wait(); shutil.rmtree(profile, ignore_errors=True)
