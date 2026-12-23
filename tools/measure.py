#!/usr/bin/env python3
"""Measures launch time, memory and idle CPU of a release build. Read-only on GitHub.

Usage: tools/measure.py [--offline] [--json FILE]     OXEL_HOME picks the cache.
       tools/measure.py --demo [--check]              Ten tabs on testkit's demo GitHub.
Close other busy programs first. --offline runs the app in a sandbox without any network.
--demo needs `cargo build --release -p oxel -p testkit`. --check fails above the limits below.
"""
import argparse, json, os, re, select, signal, sqlite3, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APP = os.path.join(ROOT, "target/release/oxel")
DEMO = os.path.join(ROOT, "target/release/demo")
PORT = 4790

# The targets are 500 ms, 50 ms, 250 MB and 0.5%. The times leave room for CI's slow, shared Macs,
# and the demo asks for news every second instead of every minute.
LIMITS = {"launch_median_ms": 2000, "tab_median_ms": 200, "memory_mb": 250, "idle_cpu_percent": 5}

REPO = "acme/rocket"
TABS = [
    {"Pull": {"repo": REPO, "number": 42}},
    {"Pulls": "is:open is:pr author:@me"},
    {"Issues": "is:open is:issue"},
    {"Repo": REPO},
    {"Code": {"repo": REPO, "rev": "", "path": "src/engine.rs"}},
    {"Commits": {"repo": REPO, "rev": "", "path": ""}},
    {"Branches": REPO},
    {"Releases": REPO},
    {"Actions": {"repo": REPO, "workflow": "", "query": ""}},
    {"Blame": {"repo": REPO, "rev": "main", "path": "src/engine.rs"}},
]


def line(app, wait=30):
    """The next line the app prints, or a clear failure instead of hanging."""
    ready, _, _ = select.select([app.stdout], [], [], wait)
    text = app.stdout.readline() if ready else ""
    if not text:
        app.kill()
        sys.exit(f"The app printed nothing for {wait} seconds.")
    return text


def launch(offline=False, **extra):
    env = {**os.environ, "OXEL_READ_ONLY": "1", "OXEL_TIMING": "1", **extra}
    command = [APP]
    if offline:
        command = ["sandbox-exec", "-p", "(version 1)(allow default)(deny network*)", APP]
    # Unbuffered, so `select` in `line` sees everything there is.
    app = subprocess.Popen(command, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0)
    app.stdout = os.fdopen(os.dup(app.stdout.fileno()), "r", buffering=1)
    found = re.search(r"after (\d+) ms with (\d+)", line(app))
    if not found:
        app.kill()
        sys.exit("The app didn't report its first frame.")
    return app, int(found[1]), int(found[2])


def stop(app):
    app.kill()
    app.wait()
    time.sleep(0.5)


def cpu_seconds(pid):
    minutes, seconds = subprocess.check_output(["ps", "-o", "cputime=", "-p", str(pid)], text=True).strip().split(":")[-2:]
    return int(minutes) * 60 + float(seconds)


def footprint_mb(pid):
    text = subprocess.check_output(["footprint", "-p", str(pid)], text=True, stderr=subprocess.DEVNULL)
    number, unit = re.search(r"Footprint: ([\d.]+) (KB|MB|GB)", text).groups()
    return float(number) * {"KB": 1 / 1024, "MB": 1, "GB": 1024}[unit]


def idle_cpu(app, seconds):
    start = cpu_seconds(app.pid)
    time.sleep(seconds)
    return round((cpu_seconds(app.pid) - start) / seconds * 100, 2)


def settle(app, limit=60):
    """Waits for the first sync, avatars and preloaded pages: until 5 quiet seconds in a row.
    Something that never stops still shows in the measurement after it."""
    time.sleep(5)
    quiet, end = 0, time.time() + limit
    while quiet < 5 and time.time() < end:
        quiet = quiet + 1 if idle_cpu(app, 1) < 2 else 0


def median(numbers):
    return sorted(numbers)[len(numbers) // 2]


def real(offline):
    times = []
    for _ in range(7):
        app, ms, threads = launch(offline)
        times.append(ms)
        stop(app)
    app, _, _ = launch(offline)
    settle(app)
    cpu, memory = idle_cpu(app, 20), footprint_mb(app.pid)
    stop(app)
    return {"threads": threads, "launch_ms": sorted(times), "launch_median_ms": median(times), "idle_cpu_percent": cpu, "memory_mb": round(memory, 1)}


def demo():
    with tempfile.TemporaryDirectory(prefix="oxel-measure-") as home:
        env = {"OXEL_HOME": home, "OXEL_GITHUB": f"http://127.0.0.1:{PORT}", "OXEL_FAKE_TOKENS": "1:demo-1"}
        server = subprocess.Popen([DEMO, str(PORT)], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        try:
            server.stdout.readline()
            app, _, _ = launch(**env)
            time.sleep(4)  # the first sync
            stop(app)

            def tour():
                saved = json.dumps({"places": [{"account": 1, "route": route} for route in TABS], "active": 0})
                with sqlite3.connect(os.path.join(home, "oxel.db")) as db:
                    db.execute("INSERT OR REPLACE INTO setting (key, value) VALUES ('tabs', ?)", (saved,))
                db.close()
                app, _, threads = launch(**env, OXEL_TIMING="tabs")
                times = []
                while found := re.search(r"tab \d+ after (\d+) ms", line(app)):
                    times.append(int(found[1]))
                if len(times) != len(TABS):
                    app.kill()
                    sys.exit(f"Only {len(times)} of {len(TABS)} tabs opened.")
                return app, times, threads

            app, _, _ = tour()  # fills the cache
            stop(app)
            launches = []
            for _ in range(5):
                app, ms, _ = launch(**env)
                launches.append(ms)
                stop(app)
            app, times, threads = tour()
            cpu, memory = idle_cpu(app, 10), footprint_mb(app.pid)
            stop(app)
        finally:
            server.send_signal(signal.SIGTERM)
            server.wait()
    return {"threads": threads, "launch_ms": sorted(launches), "launch_median_ms": median(launches), "tab_ms": times, "tab_median_ms": median(times), "idle_cpu_percent": cpu, "memory_mb": round(memory, 1)}


args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
args.add_argument("--offline", action="store_true")
args.add_argument("--demo", action="store_true")
args.add_argument("--check", action="store_true")
args.add_argument("--json")
args = args.parse_args()

result = demo() if args.demo else real(args.offline)
print(json.dumps(result))
if args.json:
    with open(args.json, "w") as f:
        json.dump(result, f)
if args.check:
    over = [f"{name} is {result[name]}, the limit is {limit}" for name, limit in LIMITS.items() if result.get(name, 0) > limit]
    if over:
        sys.exit("Too slow or too big: " + "; ".join(over))
