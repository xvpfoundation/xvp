"""Negative controls for a local Apple SDK package, run in its matching checkout."""
from pathlib import Path
import plistlib
import runpy
import shutil
import stat
import sys
import tempfile
import unittest
import zipfile

audit = runpy.run_path(str(Path(__file__).with_name("check-apple-package.py")))


normalize = runpy.run_path(str(Path(__file__).resolve().parents[1] /
                               "xtask/src/apple/normalize.py"))["normalize"]


class NormalizationTests(unittest.TestCase):
    def test_compare_builds(self):
        compare = audit["compare_builds"]
        with tempfile.TemporaryDirectory() as tmp:
            a, b = Path(tmp) / "first", Path(tmp) / "second"
            for path in [a, b]:
                path.mkdir()
                for name in (*audit["ARCHIVES"], "XVP-Apple.sha256"):
                    (path / name).write_bytes(name.encode())
            self.assertEqual(len(compare(a, b)), 4)
            with self.assertRaisesRegex(ValueError, "independent build"):
                compare(a, a)
            # Identical manifests cannot hide changed ZIP content.
            second = b / "XVP-Apple.zip"
            second.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "Rebuild mismatch XVP-Apple.zip"):
                compare(a, b)
            second.unlink()
            second.symlink_to(a / second.name)
            with self.assertRaisesRegex(ValueError, "Shared file"):
                compare(a, b)

    def test_framework_slice_order(self):
        index = "XVPBridge.xcframework/Info.plist"
        device = {"LibraryIdentifier": "ios-arm64", "SupportedArchitectures": ["arm64"]}
        sim = {"LibraryIdentifier": "ios-arm64-simulator", "SupportedArchitectures": ["arm64"]}
        with tempfile.TemporaryDirectory() as tmp:
            results = []
            for slices in ([device, sim], [sim, device]):
                path = Path(tmp) / "slices.zip"
                manifest = {"AvailableLibraries": slices, "CFBundlePackageType": "XFWK"}
                original = plistlib.dumps(manifest)
                with zipfile.ZipFile(path, "w") as archive:
                    info = zipfile.ZipInfo(index)
                    info.external_attr = (stat.S_IFREG | 0o644) << 16
                    archive.writestr(info, original)
                normalize(path)
                result = audit["members"](path)[index]
                self.assertEqual(plistlib.loads(result), {**manifest, "AvailableLibraries": [device, sim]})
                results.append(path.read_bytes())
            self.assertEqual(*results)

    def test_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            results = []
            for year, order, mode in [(2010, "ab", 0o600), (2026, "ba", 0o664)]:
                path = Path(tmp) / f"{year}.zip"
                with zipfile.ZipFile(path, "w") as archive:
                    for name in order:
                        info = zipfile.ZipInfo(name, (year, 3, 1, 0, 0, 0))
                        info.external_attr = (stat.S_IFREG | mode) << 16
                        archive.writestr(info, name.encode())
                normalize(path)
                self.assertEqual(audit["members"](path), {"a": b"a", "b": b"b"})
                results.append(path.read_bytes())
            self.assertEqual(*results)

    def test_symlink(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "links.zip"
            with zipfile.ZipFile(path, "w") as archive:
                info = zipfile.ZipInfo("link")
                info.external_attr = (stat.S_IFLNK | 0o777) << 16
                archive.writestr(info, b"target")
            before = path.read_bytes()
            with self.assertRaisesRegex(ValueError, "Expected regular file"):
                normalize(path)
            self.assertEqual(before, path.read_bytes())


class PackageTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.source = audit["members"](directory / "XVP-Apple-sources.zip")
        cls.binary = audit["members"](directory / "XVP-Apple.zip")

    def test_canonical_archives(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in audit["ARCHIVES"]:
                copy = Path(tmp) / name
                shutil.copyfile(directory / name, copy)
                normalize(copy)
                self.assertEqual(audit["digest"](copy.read_bytes()),
                                 audit["digest"]((directory / name).read_bytes()))

    def test_stale_source(self):
        with self.assertRaisesRegex(ValueError, "Stale source Cargo.lock"):
            audit["verify_sources"]({**self.source, "Cargo.lock": b""})

    def test_swapped_verified_inputs(self):
        # Both archives have legitimate hashes, but only one belongs to dav1d.
        source = dict(self.source)
        source[".tools/dav1d-1.5.4.tar.xz"] = source[".tools/ffmpeg-9.0.3.tar.xz"]
        with self.assertRaisesRegex(ValueError, "Unpinned input dav1d"):
            audit["verify_notices"](source, dict(self.binary))

    def test_notice_changes(self):
        for name, message in [
            ("Licenses/ffmpeg-9.0.3/LICENSE.md", "Notice mismatch"),
            ("Licenses/index.tsv", "Wrong notice index"),
            (f"Licenses/Rust/{audit['TARGETS'][1]}.txt", "Rust notices differ"),
        ]:
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, message):
                audit["verify_notices"](self.source, {**self.binary, name: self.binary[name] + b"x"})

    def test_stale_header(self):
        source = {**self.source, "crates/xvp-apple/include/XVPBridge.h": b"stale"}
        with self.assertRaisesRegex(ValueError, "Header mismatch"):
            audit["verify_bridge"](source, dict(self.binary))

    def test_slice_inventory(self):
        binary = dict(self.binary)
        name = "XVPBridge.xcframework/Info.plist"
        manifest = plistlib.loads(binary[name])
        slices = manifest["AvailableLibraries"]
        # In another order, twice, and without one of the platforms.
        for wrong in (slices[::-1], slices * 2, slices[:-1]):
            binary[name] = plistlib.dumps({**manifest, "AvailableLibraries": wrong})
            with self.assertRaisesRegex(ValueError, "Unexpected slice order"):
                audit["verify_bridge"](self.source, dict(binary))

    def test_wrong_slice_contents(self):
        # All of them contain only arm64. Their build platforms differ.
        library = "XVPBridge.xcframework/{}/libxvp_apple.a".format
        for name, donor in [("ios-arm64", "ios-arm64-simulator"), ("macos-arm64", "ios-arm64"),
                            ("tvos-arm64", "tvos-arm64-simulator")]:
            binary = {**self.binary, library(name): self.binary[library(donor)]}
            with self.subTest(name=name), self.assertRaisesRegex(
                    ValueError, f"Unexpected Mach-O platform in {name} arm64"):
                audit["verify_bridge"](self.source, binary)

    def test_engine(self):
        engine = audit["members"](directory / audit["ENGINE"])
        audit["verify_engine"](engine, self.binary)
        with self.assertRaisesRegex(ValueError, "Engine mismatch LICENSE"):
            audit["verify_engine"]({**engine, "LICENSE": b""}, self.binary)
        with self.assertRaises(ValueError):
            audit["verify_engine"]({**engine, "Package.swift": b""}, self.binary)

    def test_manifest(self):
        checksum = audit["digest"]((directory / audit["ENGINE"]).read_bytes())
        manifest = Path("Package.swift").read_text()
        audit["verify_manifest"](manifest, checksum)
        with self.assertRaisesRegex(ValueError, "another checksum"):
            audit["verify_manifest"](manifest, "0" * 64)
        with self.assertRaisesRegex(ValueError, "another address"):
            audit["verify_manifest"](manifest.replace("/download/v", "/download/v9"), checksum)

    def test_unsafe_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "test.zip"
            with zipfile.ZipFile(path, "w") as archive:
                archive.writestr("../escaped", b"x")
            with self.assertRaisesRegex(ValueError, "Unexpected path"):
                audit["members"](path)


if __name__ == "__main__":
    directory = Path(sys.argv.pop(1))
    unittest.main()
