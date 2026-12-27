"""Boot a packaged Oxel twice against an isolated, read-only demo inbox."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from queue import Empty, Queue
from threading import Thread
from contextlib import contextmanager

ROOT = Path(__file__).resolve().parents[1]
DEMO = ROOT / "target/release" / ("demo.exe" if os.name == "nt" else "demo")


@contextmanager
def running(args, **options):
    with subprocess.Popen(args, **options) as child:
        try:
            yield child
        finally:
            if child.poll() is None:
                child.kill()
            child.wait(timeout=10)


def check(program, home, arch=None):
    command = ["/usr/bin/arch", f"-{arch}", program] if arch else [program]
    marker = home / "inbox.ready"
    env = dict(os.environ, OXEL_HOME=str(home), OXEL_GITHUB="http://127.0.0.1:4810",
               OXEL_FAKE_TOKENS="1:demo-1", OXEL_READ_ONLY="1", OXEL_TIMING="smoke")
    for launch in ("first launch", "restart"):
        marker.unlink(missing_ok=True)
        with running(command, env=env) as app:
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline:
                if app.poll() is not None:
                    raise RuntimeError(f"{launch}: Oxel exited with {app.returncode}")
                if marker.exists():
                    print(f"{program} ({launch}): rendered demo inbox")
                    break
                time.sleep(0.2)
            else:
                raise TimeoutError(f"{launch}: no inbox frame in 60 seconds")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("program", type=Path)
    if sys.platform == "darwin":
        parser.add_argument("--arch", choices=["arm64", "x86_64"])
    args = parser.parse_args()
    program = args.program.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="oxel-smoke-") as home:
        with running([DEMO, "4810"], stdout=subprocess.PIPE, text=True) as demo:
            ready = Queue()
            Thread(target=lambda: ready.put(demo.stdout.readline()), daemon=True).start()
            try:
                line = ready.get(timeout=30)
            except Empty as error:
                raise TimeoutError("Timed out starting the demo server") from error
            if line.strip() != "demo on http://127.0.0.1:4810":
                raise RuntimeError("Demo server did not start")
            check(program, Path(home), getattr(args, "arch", None))
