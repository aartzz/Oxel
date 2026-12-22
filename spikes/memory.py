"""Q4: memory of the native prototypes against Chromium showing real github.com pages."""
import ctypes, glob, json, pathlib, re, shutil, subprocess, tempfile, time, urllib.request
root = pathlib.Path(__file__).parent; lib = ctypes.CDLL("/usr/lib/libproc.dylib")
def footprint(pid):
    buf = (ctypes.c_uint64 * 64)()
    return buf[2 + 7] / 1048576 if lib.proc_pid_rusage(pid, 4, ctypes.byref(buf)) == 0 else 0  # 16-byte uuid, then ri_phys_footprint
def cpu(pid):
    buf = (ctypes.c_uint64 * 64)(); lib.proc_pid_rusage(pid, 4, ctypes.byref(buf)); return (buf[2] + buf[3]) * 125 / 3 / 1e9
def native(name, *cmd):
    p = subprocess.Popen(cmd, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(5)
    c = cpu(p.pid); time.sleep(4); c = (cpu(p.pid) - c) / 4 * 100
    print(f"{name:58} {footprint(p.pid):6.0f} MB   idle CPU {c:.1f}%"); p.terminate(); p.wait()
docs = sorted(glob.glob(str(root / "data/html/*.html")))
native("native: 109 comments and READMEs in one window", "./target/release/comment", *docs)
native("native: 50,000-line diff", "./target/release/diff", "data/big.diff", "50000")

URLS = ["rust-lang/rust/pull/142771", "rust-lang/rust/pull/145108", "astral-sh/ruff/pull/21385", "astral-sh/ruff/pull/21385/files", "cli/cli/issues/13118",
        "mermaid-js/mermaid/issues/8160", "microsoft/vscode/issues/339363", "tauri-apps/tauri/issues/14186", "facebook/react", "zed-industries/zed"]
profile = tempfile.mkdtemp()
b = subprocess.Popen(["/Applications/Chromium.app/Contents/MacOS/Chromium", "--headless=new", f"--user-data-dir={profile}", "--no-first-run", "--remote-debugging-port=0", "--window-size=1280,860", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
def tree():
    ps = [tuple(map(int, l.split())) for l in subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines()]
    pids = {b.pid}
    for _ in range(4): pids |= {p for p, pp in ps if pp in pids}
    return pids
total = lambda: sum(map(footprint, tree()))
try:
    f = pathlib.Path(profile, "DevToolsActivePort")
    while not f.exists(): time.sleep(.2)
    port = f.read_text().split()[0]; time.sleep(3)
    print(f"{'Chromium: one blank tab':58} {total():6.0f} MB")
    for i, u in enumerate(URLS, 1):
        urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port}/json/new?https://github.com/{u}", method="PUT")).read()
        if i in (1, 10): time.sleep(8); print(f"{f'Chromium: {i} github.com tab' + 's' * (i > 1):58} {total():6.0f} MB")
        else: time.sleep(1)
    titles = [t["title"] for t in json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list")) if t["type"] == "page"]
    print("tabs loaded:", len(titles), "|", "; ".join(t[:38] for t in titles))
    c = {p: cpu(p) for p in tree()}; time.sleep(4); print(f"Chromium idle CPU {sum(cpu(p) - c[p] for p in c if p in tree()) / 4 * 100:.1f}%")
finally:
    b.terminate(); b.wait(); shutil.rmtree(profile, ignore_errors=True)
