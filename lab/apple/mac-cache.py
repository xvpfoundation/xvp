"""Audit the Mac offline cache with independent public-client processes."""

import concurrent.futures
import fcntl
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

WIDTH = 6
COUNT = WIDTH * 4
CLIP = Path("testdata/Clip.mp4").read_bytes()
BARRIER = threading.Barrier(WIDTH, timeout=15)
STARTED = threading.Event()
RELEASE = threading.Event()
FIRST = set()
REQUESTS = []
LOCK = threading.Lock()


class Origin(BaseHTTPRequestHandler):
    def do_GET(self):
        if (self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}"
                or any(name in self.headers for name in ("Cookie", "Origin", "Authorization"))
                or self.path not in {f"/{n}" for n in range(-1, COUNT)}):
            return self.send_error(403)
        if self.path != "/-1":
            with LOCK:
                REQUESTS.append(self.path)
                wait = self.path not in FIRST
                FIRST.add(self.path)
            if wait:
                BARRIER.wait()
        self.send_response(200)
        self.send_header("Content-Type", "video/mp4")
        self.send_header("Content-Length", str(len(CLIP)))
        self.end_headers()
        if self.path == "/-1":
            self.wfile.write(CLIP[:65536])
            STARTED.set()
            RELEASE.wait(15)
        else:
            self.wfile.write(CLIP)


def check(program, tmp, server):
    name = "xvp-audit-" + str(uuid.uuid4())
    root = Path.home() / "Library/Caches/XVP/Offline/v1" / name
    root.mkdir(parents=True)
    env = dict(os.environ, TMPDIR=str(tmp))
    args = [program, root, str(server.server_port), str(len(CLIP)), str(COUNT)]

    def run(key):
        return subprocess.run([*args, str(key)], env=env, timeout=45).returncode

    try:
        # Interrupt only this child, midway through its own incomplete body.
        with subprocess.Popen([*args, "-1"], env=env) as child:
            try:
                if not STARTED.wait(15) or child.poll() is not None:
                    raise RuntimeError("Missed interruption window")
                child.kill()
                child.wait(timeout=5)
            finally:
                RELEASE.set()
                if child.poll() is None:
                    child.kill()
        if (root / "index.json").exists():
            raise RuntimeError("Partial download published")

        with concurrent.futures.ThreadPoolExecutor(WIDTH) as pool:
            codes = []
            for start in range(0, COUNT, WIDTH):
                codes.extend(pool.map(run, range(start, start + WIDTH)))
        print("XVP CACHE successful writers", codes.count(0), flush=True)
        directory = os.open(root, os.O_DIRECTORY | os.O_RDONLY)
        try:
            fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
            held = run("busy")
        finally:
            os.close(directory)
        # No server access is necessary to read and seek in the reopened library.
        server.shutdown()
        reopened = run("verify")
        print("XVP CACHE completed-body requests", len(REQUESTS))
        if any(codes) or held or reopened or len(FIRST) != COUNT or len(REQUESTS) != COUNT:
            raise RuntimeError("Cache consistency failed")
    finally:
        shutil.rmtree(root)


def main():
    lib = Path(sys.argv[1]) / ".build/debug"
    with tempfile.TemporaryDirectory(prefix="xvp-cache-") as work:
        tmp = Path(work)
        program = tmp / "client"
        subprocess.run([
            "xcrun", "swiftc", "-parse-as-library", "-swift-version", "6",
            "-target", platform.machine() + "-apple-macosx15.0", "-warnings-as-errors",
            "-I", lib, "-I", lib / "include", "-L", lib, "-lXVP",
            "-framework", "VideoToolbox", "-framework", "CoreText", "-lc++", "-liconv",
            "lab/apple/ios-client/CacheWriter.swift", "-o", program,
        ], check=True, timeout=60)
        with ThreadingHTTPServer(("127.0.0.1", 0), Origin) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                check(program, tmp, server)
            finally:
                server.shutdown()


if __name__ == "__main__":
    main()
