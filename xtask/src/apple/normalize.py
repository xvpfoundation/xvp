"""Write the same Apple package archive for the same regular files and compression toolchain."""
from pathlib import Path
import plistlib
import shutil
import stat
import sys
import zipfile


def normalize(path):
    # Both package ZIPs contain data only. Rebuild entries without host directory
    # order, empty directories, ownership, umask or checkout and build times.
    output = path.with_suffix(".normalized")
    with zipfile.ZipFile(path) as source, zipfile.ZipFile(output, "x") as target:
        seen = set()
        for item in sorted(source.infolist(), key=lambda entry: entry.filename):
            name = item.filename
            parts = name.rstrip("/").split("/")
            if any(part in ("", ".", "..") for part in parts) or "\\" in name or name in seen:
                raise ValueError(f"Unexpected member {name}")
            seen.add(name)
            mode = item.external_attr >> 16
            if item.is_dir() and stat.S_ISDIR(mode):
                continue
            if item.is_dir() or not stat.S_ISREG(mode):
                raise ValueError(f"Expected regular file {name}")
            entry = zipfile.ZipInfo(name, (2000, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.external_attr = (stat.S_IFREG | 0o644) << 16
            entry.compress_type = zipfile.ZIP_DEFLATED
            with source.open(item) as reader, target.open(entry, "w") as writer:
                if name == "XVPBridge.xcframework/Info.plist":
                    # xcodebuild varies the order of device and simulator slices.
                    # Only this generated, unsigned framework index is unordered.
                    manifest = plistlib.load(reader)
                    manifest["AvailableLibraries"].sort(key=lambda lib: lib["LibraryIdentifier"])
                    plistlib.dump(manifest, writer)
                else:
                    shutil.copyfileobj(reader, writer, 1024 * 1024)
    output.replace(path)


if __name__ == "__main__":
    normalize(Path(sys.argv[1]))
