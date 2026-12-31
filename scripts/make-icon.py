#!/usr/bin/env python3
"""Draws the app icon: crates/app/assets/icon.ico and tray.rgba (32x32)."""
import math
import struct
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "crates/app/assets"
BG, FG = (37, 99, 235), (255, 255, 255)


def covered(x, y):
    """Colour at a point of the unit square, or None outside the tile."""
    radius = 0.22
    dx, dy = max(abs(x - 0.5) - (0.5 - radius), 0), max(abs(y - 0.5) - (0.5 - radius), 0)
    if math.hypot(dx, dy) > radius:
        return None
    cx, cy = x - 0.5, y - 0.53
    if abs(cx) < 0.05 and -0.34 < cy < -0.02:
        return FG
    angle = abs(math.degrees(math.atan2(cx, -cy)))
    return FG if 0.21 < math.hypot(cx, cy) < 0.31 and angle > 38 else BG


def draw(size, samples=4):
    out = bytearray()
    for py in range(size):
        for px in range(size):
            hits = [
                covered((px + (i + 0.5) / samples) / size, (py + (j + 0.5) / samples) / size)
                for i in range(samples)
                for j in range(samples)
            ]
            inside = [h for h in hits if h]
            rgb = [sum(h[c] for h in inside) // len(inside) for c in range(3)] if inside else [0] * 3
            out += bytes([*rgb, 255 * len(inside) // len(hits)])
    return bytes(out)


def png(size, rgba):
    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    rows = b"".join(b"\0" + rgba[y * size * 4 : (y + 1) * size * 4] for y in range(size))
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, 9))
        + chunk(b"IEND", b"")
    )


sizes = [16, 24, 32, 48, 64, 256]
images = [png(s, draw(s)) for s in sizes]
offset = 6 + 16 * len(sizes)
directory = struct.pack("<HHH", 0, 1, len(sizes))
for size, image in zip(sizes, images):
    directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
    offset += len(image)
(OUT / "icon.ico").write_bytes(directory + b"".join(images))
(OUT / "tray.rgba").write_bytes(draw(32))
