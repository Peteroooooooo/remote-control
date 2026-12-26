"""Check the library in the actual APK. zipalign does not check ELF segments."""

from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile


def check_segments(headers):
    loads = [line.split() for line in headers.splitlines() if line.lstrip().startswith("LOAD ")]
    if not loads:
        raise ValueError("missing ELF LOAD segments")
    for row in loads:
        alignment = int(row[-1], 16)
        if alignment < 16384 or alignment & (alignment - 1) or (int(row[1], 16) - int(row[2], 16)) % 16384:
            raise ValueError(f"LOAD segment incompatible with 16 KiB pages: {' '.join(row)}")
    return len(loads)


def verify(apk):
    with zipfile.ZipFile(apk) as archive, tempfile.TemporaryDirectory() as temp:
        library = Path(temp) / "librc_android.so"
        library.write_bytes(archive.read("lib/arm64-v8a/librc_android.so"))
        header = subprocess.check_output(["readelf", "-h", library], text=True)
        if "AArch64" not in header or "ELF64" not in header:
            raise ValueError("expected a 64-bit ARM library")
        count = check_segments(subprocess.check_output(["readelf", "-lW", library], text=True))
        print(f"{Path(apk).name}: AArch64, {count} LOAD segments compatible with 16 KiB pages")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("expected one APK")
    verify(sys.argv[1])
