"""Convert the engine's binary RGB PPM snapshot to PNG without dependencies."""

import struct
import sys
import zlib
from pathlib import Path


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


def convert(source, destination):
    with Path(source).open("rb") as file:
        if file.readline() != b"P6\n":
            raise ValueError("Expected a binary PPM")
        width, height = map(int, file.readline().split())
        if file.readline() != b"255\n" or not (0 < width <= 4096 and 0 < height <= 4096):
            raise ValueError("Invalid snapshot dimensions")
        pixels = file.read()
    stride = width * 3
    if len(pixels) != stride * height:
        raise ValueError("Invalid snapshot length")
    rows = b"".join(b"\0" + pixels[y * stride:(y + 1) * stride] for y in range(height))
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rows))
    png += chunk(b"IEND", b"")
    Path(destination).write_bytes(png)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Usage: ppm_to_png.py INPUT.ppm OUTPUT.png")
    convert(sys.argv[1], sys.argv[2])
