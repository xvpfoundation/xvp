"""Audit the locally built Apple SDK against the matching checkout and locked graph."""
import argparse
import io
import json
from pathlib import Path
import plistlib
import re
import runpy
import stat
import subprocess
import tarfile
import tempfile
import zipfile

shared = runpy.run_path(str(Path(__file__).with_name("check-web-package.py")))
digest, require, match = (shared[n] for n in ("digest", "require", "match"))
TARGETS = ("aarch64-apple-ios", "aarch64-apple-ios-sim", "aarch64-apple-darwin",
           "aarch64-apple-tvos", "aarch64-apple-tvos-sim")
# XCFramework identifier, platform, variant, architectures and Mach-O build platform.
SLICES = [
    ("ios-arm64", "ios", None, ["arm64"], "2"),
    ("ios-arm64-simulator", "ios", "simulator", ["arm64"], "7"),
    ("macos-arm64", "macos", None, ["arm64"], "1"),
    ("tvos-arm64", "tvos", None, ["arm64"], "3"),
    ("tvos-arm64-simulator", "tvos", "simulator", ["arm64"], "8"),
]
SWIFT = "packages/xvp-apple/"
BRIDGE = "XVPBridge.xcframework/"
ENGINE = "XVPBridge.xcframework.zip"
ARCHIVES = ("XVP-Apple-sources.zip", "XVP-Apple.zip", ENGINE)
VENDORS = {
    "ffmpeg-9.0.3": ("COPYING.LGPLv2.1", "LICENSE.md"),
    "dav1d-1.5.4": ("COPYING",),
    "freetype-2.15.0": ("docs/FTL.TXT", "LICENSE.TXT", "src/bdf/README",
                         "src/pcf/README", "src/gzip/README.freetype", "src/gzip/zlib.h"),
    "fribidi-1.0.18": ("COPYING",),
    "harfbuzz-15.2.0": ("COPYING", "src/ms-use/COPYING"),
    "libass-0.17.5": ("COPYING",),
}
SYMBOLS = ("avcodec_version", "ass_library_init", "dav1d_open", "FT_Init_FreeType",
           "hb_shape", "fribidi_log2vis")


def members(path):
    files = {}
    limit = 384 << 20
    with zipfile.ZipFile(path) as archive:
        for entry in archive.infolist():
            name = entry.filename
            require(not any(p in ("", ".", "..") for p in name.removesuffix("/").split("/"))
                    and "\\" not in name, f"Unexpected path {name}")
            if entry.is_dir():
                require(stat.S_ISDIR(entry.external_attr >> 16), f"Invalid directory {name}")
                continue
            require(stat.S_ISREG(entry.external_attr >> 16), f"Unexpected member {name}")
            require(name not in files and len(files) < 5000, f"Duplicate or excess member {name}")
            limit -= entry.file_size
            require(limit >= 0, "Excessive unpacked size")
            files[name] = archive.read(entry)
    return files


def verify_sources(files):
    inputs = ["LICENSE", ".cargo/config.toml", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
              "crates", "xtask", "codecs/configure.sh", "script/build-codecs.sh",
              *[SWIFT + name for name in ("Package.swift", "README.md", "docs", "Sources", "Tests")], "testdata"]
    names = subprocess.check_output(["git", "ls-files", "-z", "--", *inputs]).decode().split("\0")[:-1]
    # The archive holds the shared clips themselves where the checkout has a link to them.
    clips = SWIFT + "Tests/XVPTests/Fixtures"
    if clips in names:
        names.remove(clips)
        names += [clips + n.removeprefix("testdata") for n in names if n.startswith("testdata/")]
    match(files, set(names) | {f".tools/{v}.tar.xz" for v in VENDORS})
    for name in names:
        require(files[name] == Path(name).read_bytes(), f"Stale source {name}")
    return {n[len(SWIFT):]: files[n] for n in names if n.startswith(SWIFT)}


def pinned_inputs(source):
    codecs = source["xtask/src/codecs.rs"].decode()
    versions = dict(re.findall(r'const (FFMPEG|DAV1D): &str = "([^"]+)"', codecs))
    pins = {versions[key]: sha for key, sha in re.findall(
        r'source\(\s*(FFMPEG|DAV1D),\s*"[^"]+",\s*"([0-9a-f]{64})"', codecs)}
    pins.update(re.findall(r'name: "([^"]+)",\s*base: "[^"]+",\s*sha256: "([0-9a-f]{64})"',
                           source["xtask/src/apple/text.rs"].decode()))
    match(pins, set(VENDORS))
    return pins


def verify_notices(source, binary):
    pins = pinned_inputs(source)
    inventory = binary.pop("Licenses/index.tsv").decode().splitlines()
    require(inventory[0] == "source archive\tnotice path", "Missing notice inventory")
    expected = []
    hashes = {}
    for vendor, paths in VENDORS.items():
        name = vendor + ".tar.xz"
        body = source[".tools/" + name]
        sha = digest(body)
        require(sha == pins[vendor], f"Unpinned input {name}")
        hashes[name] = sha
        with tarfile.open(fileobj=io.BytesIO(body), mode="r:xz") as tar:
            for path in paths:
                key = vendor + "/" + path
                expected.append(name + "\t" + key)
                notice = tar.getmember(key)
                require(notice.isfile() and 0 < notice.size < 1 << 20, f"Invalid notice {key}")
                require(binary.pop("Licenses/" + key) == tar.extractfile(notice).read(),
                        f"Notice mismatch {key}")
    require(sorted(inventory[1:]) == sorted(expected), "Wrong notice index")
    rust = {target: shared["rust"](binary.pop(f"Licenses/Rust/{target}.txt"), "xvp-apple", target)
            for target in TARGETS}
    return dict(inputs=hashes, nativeNotices=len(expected), rust=rust)


def verify_bridge(source, binary):
    info = plistlib.loads(binary.pop(BRIDGE + "Info.plist"))
    require(info.get("CFBundlePackageType") == "XFWK" and info.get("XCFrameworkFormatVersion") == "1.0",
            "Unexpected framework format")
    libraries = info["AvailableLibraries"]
    require([entry["LibraryIdentifier"] for entry in libraries] ==
            [spec[0] for spec in SLICES], "Unexpected slice order or identifier")
    slices = {}
    for lib, (kind, platform, variant, archs, build_id) in zip(libraries, SLICES, strict=True):
        require(lib.get("SupportedPlatformVariant") == variant, "Unexpected slice variant")
        require(lib["SupportedPlatform"] == platform and sorted(lib["SupportedArchitectures"]) == archs,
                f"Wrong {kind} platform")
        require(lib["HeadersPath"] == "Headers" and lib["LibraryPath"] == "libxvp_apple.a"
                and lib["BinaryPath"] == lib["LibraryPath"],
                "Unexpected paths")
        prefix = BRIDGE + lib["LibraryIdentifier"] + "/"
        for name in ("XVPBridge.h", "module.modulemap"):
            require(binary.pop(prefix + "Headers/" + name) == source["crates/xvp-apple/include/" + name],
                    f"Header mismatch {name}")
        body = binary.pop(prefix + "libxvp_apple.a")
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "libxvp_apple.a"
            archive.write_bytes(body)
            found = subprocess.check_output(["xcrun", "lipo", "-archs", archive], text=True)
            require(sorted(found.split()) == archs, f"Wrong architectures in {kind} archive")
            for arch in archs:
                # Both device and simulator can contain arm64. Check Mach-O
                # build platforms independently of the XCFramework manifest.
                loads = subprocess.check_output(["xcrun", "otool", "-arch", arch, "-l", archive],
                                                text=True, stderr=subprocess.PIPE)
                platforms = set(re.findall(r"^\s*platform\s+(\S+)", loads, re.MULTILINE))
                require(platforms == {build_id},
                        f"Unexpected Mach-O platform in {kind} {arch}")
                exports = subprocess.check_output(["xcrun", "nm", "--no-llvm-bc", "-arch", arch, "-gjU", archive],
                                                  text=True, stderr=subprocess.PIPE)
                names = set(exports.splitlines())
                for sym in SYMBOLS:
                    require("_xvp_private_" + sym in names and "_" + sym not in names,
                            f"Unisolated or missing {sym} in {kind} {arch}")
                api = re.findall(rb"\b(xvp_apple_v1_\w+)\(", source["crates/xvp-apple/include/XVPBridge.h"])
                require(api and all("_" + n.decode() in names for n in api), f"Missing API in {kind} {arch}")
        slices[kind] = dict(architectures=archs, sha256=digest(body))
    return slices


def verify_engine(engine, binary):
    """The engine alone is the package without its Swift part."""
    parts = {name: body for name, body in binary.items()
             if name == "LICENSE" or name.startswith((BRIDGE, "Licenses/"))}
    match(engine, set(parts))
    for name, body in parts.items():
        require(engine[name] == body, f"Engine mismatch {name}")


def verify_manifest(manifest, checksum):
    """The package at the root of the repository takes exactly this engine."""
    version = re.search(r'^version = "([^"]+)"', Path("Cargo.toml").read_text(), re.MULTILINE)[1]
    address = f"https://github.com/xvpfoundation/xvp/releases/download/v{version}/{ENGINE}"
    require(re.findall(r'\burl: "([^"]+)"', manifest) == [address], "Package.swift has another address")
    require(re.findall(r'\bchecksum: "([^"]+)"', manifest) == [checksum],
            "Package.swift has another checksum")


def check(directory):
    archives = [directory / name for name in ARCHIVES]
    expected = [digest(file.read_bytes()) + "  " + file.name for file in archives]
    require((directory / "XVP-Apple.sha256").read_text().splitlines() == expected, "Manifest mismatch")
    source, binary, engine = map(members, archives)
    verify_engine(engine, binary)
    verify_manifest(Path("Package.swift").read_text(), digest(archives[2].read_bytes()))
    swift = verify_sources(source)
    require(binary.pop("LICENSE") == source["LICENSE"], "XVP license mismatch")
    for name, body in swift.items():
        require(binary.pop(name) == body, f"Swift package mismatch {name}")
    result = verify_notices(source, binary)
    result["slices"] = verify_bridge(source, binary)
    match(binary, set())
    return result


def compare_builds(first, second):
    require(not first.samefile(second), "Expected two independent build directories")
    hashes = {}
    for name in (*ARCHIVES, "XVP-Apple.sha256"):
        a, b = first / name, second / name
        require(not a.samefile(b), f"Shared file {name}")
        data = a.read_bytes()
        require(data == b.read_bytes(), f"Rebuild mismatch {name}")
        hashes[name] = digest(data)
    return hashes


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--repeat", type=Path, help="Compare ZIP and manifest bytes with a separate build")
    args = parser.parse_args()
    report = check(args.directory)
    if args.repeat:
        report["rebuild"] = compare_builds(args.directory, args.repeat)
    print(json.dumps(report, indent=2, sort_keys=True))
