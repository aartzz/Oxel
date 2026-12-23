#!/usr/bin/env python3
"""Measures launch time, memory and idle CPU of a release build. Read-only on GitHub.

Usage: tools/measure.py [--offline] [--json FILE]     OXEL_HOME picks the cache.
Close other busy programs first. --offline runs the app in a sandbox without any network.
"""
import argparse, json, os, re, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APP = os.path.join(ROOT, "target/release/oxel")


def launch(offline):
    env = dict(os.environ, OXEL_READ_ONLY="1", OXEL_TIMING="1")
    command = [APP]
    if offline:
        command = ["sandbox-exec", "-p", "(version 1)(allow default)(deny network*)", APP]
    app = subprocess.Popen(command, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    found = re.search(r"after (\d+) ms with (\d+)", app.stdout.readline())
    if not found:
        app.kill()
        sys.exit("The app didn't report its first frame.")
    return app, int(found[1]), int(found[2])


def cpu_seconds(pid):
    minutes, seconds = subprocess.check_output(["ps", "-o", "cputime=", "-p", str(pid)], text=True).strip().split(":")[-2:]
    return int(minutes) * 60 + float(seconds)


def footprint_mb(pid):
    text = subprocess.check_output(["footprint", "-p", str(pid)], text=True, stderr=subprocess.DEVNULL)
    number, unit = re.search(r"Footprint: ([\d.]+) (KB|MB|GB)", text).groups()
    return float(number) * {"KB": 1 / 1024, "MB": 1, "GB": 1024}[unit]


args = argparse.ArgumentParser(description=__doc__)
args.add_argument("--offline", action="store_true")
args.add_argument("--json")
args = args.parse_args()

times = []
for _ in range(7):
    app, ms, threads = launch(args.offline)
    times.append(ms)
    app.kill()
    app.wait()
    time.sleep(0.5)
app, _, _ = launch(args.offline)
time.sleep(12)  # first sync and avatars
start = cpu_seconds(app.pid)
time.sleep(20)
cpu = (cpu_seconds(app.pid) - start) / 20 * 100
memory = footprint_mb(app.pid)
app.kill()
result = {"threads": threads, "launch_ms": sorted(times), "launch_median_ms": sorted(times)[3], "idle_cpu_percent": round(cpu, 2), "memory_mb": round(memory, 1)}
print(json.dumps(result))
if args.json:
    with open(args.json, "w") as f:
        json.dump(result, f)
