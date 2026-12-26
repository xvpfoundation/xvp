"""Run after pack:web, with a matching staging tree and a local archive."""
import io
from pathlib import Path
import runpy
import sys
import tarfile
import unittest

audit = runpy.run_path(str(Path(__file__).with_name("check-web-package.py")))


class PackageTests(unittest.TestCase):
    def test_candidate(self):
        report = audit["check"](candidate.read_bytes())
        self.assertIn("assets/reader.wasm", report["files"])
        self.assertTrue(any(p["name"] == "wasm-bindgen" for p in report["rust"]))

    def test_changed_materials(self):
        original = audit["members"](candidate.read_bytes(), "package/", 48 << 20)
        for name, value, message in (
            ("assets/reader.wasm", b"changed", "Staging mismatch"),
            ("codecs/source.tar.gz", None, "changed inventory"),
            ("demo.html", b"unintended", "changed inventory"),
            ("index.js", original["index.js"], "Duplicate"),
        ):
            with self.subTest(name=name):
                output = io.BytesIO()
                with tarfile.open(fileobj=output, mode="w:gz", compresslevel=1) as archive:
                    contents = list(original.items()) if name == "index.js" else [
                        (key, data) for key, data in original.items() if key != name
                    ]
                    if value is not None:
                        contents.append((name, value))
                    for key, data in contents:
                        entry = tarfile.TarInfo("package/" + key)
                        entry.size = len(data)
                        archive.addfile(entry, io.BytesIO(data))
                with self.assertRaisesRegex(ValueError, message):
                    audit["check"](output.getvalue())

    def test_truncated_rust_notices(self):
        with self.assertRaisesRegex(ValueError, "Rust notices differ"):
            audit["rust"](Path("dist-web/RUST-NOTICES.txt").read_bytes()[:-1])


if __name__ == "__main__":
    candidate = Path(sys.argv.pop(1))
    unittest.main()
