"""Reproduce the authored 8x8 RGBA PNG fixture; refuse overwrites."""
from pathlib import Path
import struct
import zlib


def chunk(kind, data):
    return (struct.pack("!I", len(data)) + kind + data
            + struct.pack("!I", zlib.crc32(kind + data)))


pixels = b"".join(
    b"\0" + b"".join(
        bytes((40, 190, 210, 255) if (x // 2 + y // 2) % 2 == 0
              else (240, 180, 60, 255))
        for x in range(8))
    for y in range(8))
image = (b"\x89PNG\r\n\x1a\n"
         + chunk(b"IHDR", struct.pack("!2I5B", 8, 8, 8, 6, 0, 0, 0))
         + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
path = Path(__file__).resolve().parent.parent / "samples/sprite-project/checker.png"
with path.open("xb") as output:
    output.write(image)
print(f"{path.name}: {len(image)} bytes")
