"""Write the relinking sources without checkout paths, owners or timestamps."""
import gzip
import io
from pathlib import Path
import sys
import tarfile


def bundle(output, sources):
    with open(output, "wb") as file:
        with gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w|", format=tarfile.USTAR_FORMAT) as tar:
                for name in sorted(sources):
                    path = Path(name)
                    if path.is_absolute() or ".." in path.parts or path.is_symlink():
                        raise ValueError(f"Expected a relative source file: {name}")
                    data = path.read_bytes()
                    info = tarfile.TarInfo(path.as_posix())
                    info.mode = 0o644
                    info.size = len(data)
                    tar.addfile(info, io.BytesIO(data))


if __name__ == "__main__":
    bundle(sys.argv[1], sys.argv[2:])
