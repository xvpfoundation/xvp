"""Audit a local npm pack against its build tree. Never extract or execute the package."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import tarfile
import tomllib

WEB = Path("packages/xvp-web")
MODULES = {f"{name}.{kind}" for name in ("reader", "ffmpeg", "extra", "av2")
           for kind in ("mjs", "wasm")}
# Rust modules, by the crate that each one comes from.
ENGINES = {"xvp_bg.wasm": "xvp-web", "files_bg.wasm": "xvp-web-files", "decoders_bg.wasm": "xvp-web-decoders", "downloads_bg.wasm": "xvp-web-downloads"}
# Each has a hash in its name.
WORKERS = {"codec-worker", "download-worker", "picture-worker", "sound-worker", "timer-worker"}
MATERIALS = {"ffmpeg-9.0.3.tar.xz", "dav1d-1.5.4.tar.xz", "libgme-0.6.6.tar.gz", "codec2-1.2.0.tar.gz",
             "dav1d.txt", "extra.txt", "av2.txt", "license.txt", "source.tar.gz"}
SOURCES = {"codecs/" + name for name in (
    "README.md", "av2.c", "avm.sh", "bundle.py", "configure.sh", "dovi.c", "ivf.c", "libraries.sh",
    "link.sh", "midi.c", "single-thread.sh", "wasm.ini", "worker.c"
)} | {"LICENSE", "script/build-codecs.sh"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def members(data, prefix, limit):
    files = {}
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for entry in archive:
            name = entry.name.removeprefix(prefix)
            require(entry.name.startswith(prefix) and entry.isfile(), f"Unexpected entry {entry.name}")
            require(name not in files and len(files) < 64, f"Duplicate or excess member {name}")
            require(0 < entry.size <= limit, f"Invalid member size for {name}")
            limit -= entry.size
            files[name] = archive.extractfile(entry).read()
    return files


def match(files, expected):
    require(set(files) == expected, f"Review changed inventory {set(files) ^ expected}")


def outside(package, target):
    """What a crate of the workspace needs from elsewhere, for each its own entry of the locked graph."""
    graph = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
        "--filter-platform", target,
    ]))
    nodes = {p["id"]: p for p in graph["packages"]}
    edges = {p["id"]: p["dependencies"] for p in graph["resolve"]["nodes"]}
    queue = [i for i in graph["workspace_members"] if nodes[i]["name"] == package]
    require(len(queue) == 1, "Missing workspace root")
    seen = set()
    while queue:
        key = queue.pop()
        if key not in seen:
            seen.add(key)
            queue.extend(edges[key])
    return {key: nodes[key] for key in sorted(seen.difference(graph["workspace_members"]))}


def rust(notices, package="xvp-web", target="wasm32-unknown-unknown"):
    locked = tomllib.loads(Path("Cargo.lock").read_text())["package"]
    checksums = {(p["name"], p["version"], p["source"]): p["checksum"]
                 for p in locked if "checksum" in p}
    report, texts = [], []
    for key, p in outside(package, target).items():
        checksum = checksums[p["name"], p["version"], p["source"]]
        base = Path(p["manifest_path"]).parent
        licenses = sorted(f for f in base.iterdir() if f.name.startswith(("LICENSE", "NOTICE")))
        require(licenses, f"No notices for {key}")
        texts.append(f'{p["name"]} {p["version"]} ({p["license"] or "see license file"})'.encode())
        texts.extend(f.read_bytes() for f in licenses)
        report.append(dict(name=p["name"], version=p["version"], license=p["license"],
                           source=p["source"], lockedSha256=checksum))
    require(report and b"\n\n".join(texts) == notices, "Rust notices differ from locked graph")
    return report


def check(data, rebuild=None):
    files = members(data, "package/", 48 << 20)
    workers = [m for s in files if (m := re.fullmatch(r"assets/([a-z-]+-worker)-[\w-]{8}\.js", s))]
    require(sorted(m[1] for m in workers) == sorted(WORKERS), "Expected one of each worker")
    match(files, {"LICENSE", "index.js", "index.d.ts", "player.js", "player.d.ts", "react.d.ts", "errors.d.ts",
                  "words.d.ts", "README.md", "package.json",
                  "codec-notice.html", "RUST-NOTICES.txt", "codecs/xvp-ui.css", "codecs/xvp.svg"}
          | {f"docs/{n}.md" for n in ("controls", "files", "frameworks", "hosting", "network", "picture", "sound",
                                      "streams", "xvp-player")}
          | {m[0] for m in workers} | {"assets/" + n for n in MODULES | set(ENGINES)}
          | {"codecs/" + n for n in MATERIALS})
    for name, payload in files.items():
        local = Path("dist-web") / name
        require(not local.is_symlink() and local.read_bytes() == payload, f"Staging mismatch {name}")
    require(files["LICENSE"] == Path("LICENSE").read_bytes(), "XVP license mismatch")
    manifest = json.loads(files["package.json"])
    require(manifest == json.loads((WEB / "package.json").read_bytes()), "Manifest mismatch")
    require(manifest["name"] == "xvp-web" and manifest["type"] == "module", "Wrong SDK")
    require("private" not in manifest, "npm refuses a private package")
    require(not any(k in manifest for k in (
        "scripts", "dependencies", "bundledDependencies", "optionalDependencies", "peerDependencies"
    )), "Review new package installation behavior")
    for name in ENGINES:
        require(files["assets/" + name] == (WEB / "generated" / name).read_bytes(), f"{name} differs from build")
    # There is one file of notices, made for the engine.
    engine, *others = (set(outside(crate, "wasm32-unknown-unknown")) for crate in ENGINES.values())
    require(all(other <= engine for other in others), "A module needs a crate without notices")
    sources = members(files["codecs/source.tar.gz"], "", 2 << 20)
    match(sources, SOURCES)
    for name in SOURCES:
        require(sources[name] == Path(name).read_bytes(), f"Source mismatch {name}")
    recipe = sources["script/build-codecs.sh"].decode()
    for name, field in [("ffmpeg-9.0.3", "digest"), ("dav1d-1.5.4", "dav_digest")]:
        checksum = digest(files[f"codecs/{name}.tar.xz"])
        require(f"{field}={checksum}" in recipe.splitlines(), f"Wrong upstream archive {name}")
    for name in ("libgme-0.6.6", "codec2-1.2.0"):
        checksum = digest(files[f"codecs/{name}.tar.gz"])
        require(f"{name} {checksum} https://" in recipe, f"Wrong upstream archive {name}")
    roots = [Path(".")] if rebuild is None else [Path("."), rebuild]
    for root in roots:
        for name in MATERIALS | MODULES:
            path = root / WEB / "public/codecs" / name
            section = "assets/" if name in MODULES else "codecs/"
            require(path.read_bytes() == files[section + name], f"Codec mismatch {path}")
    if rebuild is not None:
        configs = sorted(rebuild.glob(".tools/ffbuild-*/config.h"))
        require(len(configs) == 4, "Use a fresh rebuild with four codec configurations")
        for path in configs:
            lines = path.read_text().splitlines()
            for flag in ("GPL", "NONFREE", "VERSION3", "NETWORK"):
                values = [s for s in lines if s.startswith(f"#define CONFIG_{flag} ")]
                require(values == [f"#define CONFIG_{flag} 0"], f"Review {flag} in {path}")
    return dict(name=manifest["name"], version=manifest["version"], archiveSha256=digest(data),
                rust=rust(files["RUST-NOTICES.txt"]), comparedRebuild=rebuild is not None,
                files={k: digest(v) for k, v in files.items()},
                inputs={k: digest(Path(k).read_bytes()) for k in ("Cargo.lock", "package-lock.json")})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--rebuild", type=Path)
    args = parser.parse_args()
    print(json.dumps(check(args.archive.read_bytes(), args.rebuild), indent=2, sort_keys=True))
