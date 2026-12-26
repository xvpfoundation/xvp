"""Measure AVPlayer, XVP and libVLC from fresh arm64 processes on macOS.

    python3 bench/apple.py .cache/bench/clip.mp4 > .cache/bench/apple.csv
    python3 bench/apple.py .cache/bench/stream hls >> .cache/bench/apple.csv

The screen has to be on and unlocked. Otherwise the system shows one picture per second,
and the times say nothing.
"""

import os, sys
from pathlib import Path
from subprocess import PIPE, Popen, check_output, run

fixture = Path(sys.argv[1]).resolve(strict=True)
streams = sys.argv[2:] == ["hls"]
port = 8124
vlc = Path("/Applications/VLC.app/Contents/MacOS")
os.environ["VLC_PLUGIN_PATH"] = str(vlc / "plugins")
cache = Path(".cache/bench")

awake = """
import CoreGraphics
let session = CGSessionCopyCurrentDictionary() as? [String: Any]
let locked = session?["CGSSessionScreenIsLocked"] as? Bool ?? false
print(locked || CGDisplayIsAsleep(CGMainDisplayID()) != 0 ? "dark" : "awake")
"""
if check_output(["swift", "-"], input=awake, text=True).strip() != "awake":
    sys.exit("Unlock the screen first.")

build = [
    "swift",
    "build",
    "--package-path",
    "bench/apple",
    "--scratch-path",
    ".cache/apple",
    "-c",
    "release",
    "-Xswiftc",
    "-enable-testing",
]
run(build, check=True, stdout=sys.stderr)
products = Path(check_output(build + ["--show-bin-path"], text=True).strip())
run(
    [
        "clang",
        "-O2",
        "-I",
        vlc / "include",
        "-L",
        vlc / "lib",
        "-Wl,-rpath," + str(vlc / "lib"),
        "bench/apple/vlc.c",
        "-lvlc",
        "-o",
        cache / "vlc",
    ],
    check=True,
)


def stripped(binary):
    run(["strip", "-x", "-o", cache / binary, products / binary], check=True)
    return (cache / binary).stat().st_size


sizes = {
    "AVPlayer": 0,
    "XVP": stripped("WithXVP") - stripped("Stock"),
    "libVLC": sum(
        p.stat().st_size
        for folder in ("lib", "plugins")
        for p in (vlc / folder).glob("*.dylib")
        if not p.is_symlink()
    ),
}
players = [
    ("XVP", products / "WithXVP"),
    ("AVPlayer", products / "Stock"),
    ("libVLC", cache / "vlc"),
]
source, platform, link = str(fixture), "apple", None
if streams:
    # libVLC does not arrive at the second jump while it is paused in a stream.
    players.pop()
    source, platform = f"http://127.0.0.1:{port}/master.m3u8", "apple-hls"
    link = Popen(["node", "bench/link.mjs", fixture, str(port)], stdout=PIPE, text=True)
    link.stdout.readline()
try:
    for n in range(6):
        order = players[::-1] if n % 2 else players
        for i in range(len(order)):
            name, exe = order[(i + n // 2) % len(order)]
            values = check_output([exe, source], text=True, timeout=60).strip()
            assert len(values.split(",")) == 6, values
            print(platform, name, n + 1, values, sizes[name], sep=",", flush=True)
finally:
    if link:
        link.terminate()
