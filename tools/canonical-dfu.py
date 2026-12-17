"""Normalize ZIP metadata without modifying the bootloader payloads."""

from pathlib import Path
import sys
from zipfile import ZipFile, ZipInfo


def normalize(path: Path) -> None:
    with ZipFile(path) as package:
        files = {name: package.read(name) for name in package.namelist()}
        if len(files) != len(package.infolist()) or "manifest.json" not in files:
            raise ValueError("unexpected DFU package")
    # ZipInfo defaults to 1980-01-01. Use uncompressed entries across zlib versions.
    temporary = path.with_suffix(".tmp")
    with ZipFile(temporary, "w") as package:
        for name, data in sorted(files.items()):
            package.writestr(ZipInfo(name), data)
    temporary.replace(path)


if __name__ == "__main__":
    normalize(Path(sys.argv[1]))
