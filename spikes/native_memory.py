import os, re, glob, subprocess, time
src = open("memory.py").read(); exec(src[:src.index("def native")])
docs = sorted(glob.glob("data/html/*.html"))
runs = {"all laid out, with images": {"EAGER": "1"}, "all laid out, no images": {"EAGER": "1", "NOIMG": "1"}, "only visible, with images": {}, "only visible, no images": {"NOIMG": "1"}}
ps = {n: subprocess.Popen(["./target/release/comment", *docs], env={**os.environ, **e}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for n, e in runs.items()}
time.sleep(8)
for n, p in ps.items(): print(f"{n:30} {footprint(p.pid):6.0f} MB"); p.terminate()
