"""OpenPly app icon: a hand-drawn pawn on the UI's dark tile.

No image toolchain is available in this repo, so the pixels, the PNG and the multi-size ICO are
written here directly. Regenerate with `python tools/make_icon.py` (writes `icons/`).
"""

import math
import struct
import sys
import zlib
from pathlib import Path

SIZE = 256
BACKGROUND = (0x18, 0x1B, 0x1F)
ACCENT = (0x5C, 0x7D, 0x38)
LIGHT = (0xF2, 0xF4, 0xF6)


def disc(x, y, cx, cy, radius):
    d = math.hypot(x + 0.5 - cx, y + 0.5 - cy)
    return max(0.0, min(1.0, radius - d + 0.5))


def tile(x, y):
    px, py = x + 0.5, y + 0.5
    cx = min(max(px, 44.0), SIZE - 44.0)
    cy = min(max(py, 44.0), SIZE - 44.0)
    return max(0.0, min(1.0, 44.0 - math.hypot(px - cx, py - cy) + 0.5))


def band(x, y, top, bottom, half_top, half_bottom):
    px, py = x + 0.5, y + 0.5
    if not (top <= py <= bottom):
        return 0.0
    t = (py - top) / max(1.0, bottom - top)
    half = half_top + (half_bottom - half_top) * t
    return max(0.0, min(1.0, half - abs(px - 128.0) + 0.5))


def pawn(x, y):
    return max(
        disc(x, y, 128.0, 88.0, 36.0),
        band(x, y, 120.0, 134.0, 46.0, 46.0),
        band(x, y, 132.0, 186.0, 40.0, 26.0),
        band(x, y, 186.0, 210.0, 64.0, 64.0),
    )


def mix(dst, src, alpha):
    return tuple(round(d * (1 - alpha) + s * alpha) for d, s in zip(dst, src))


def rows():
    out = []
    for y in range(SIZE):
        row = []
        for x in range(SIZE):
            alpha = tile(x, y)
            colour = (0, 0, 0)
            if alpha > 0:
                shade = 1.0 - 0.18 * (y / SIZE)
                colour = tuple(round(c * shade) for c in BACKGROUND)
                colour = mix(colour, ACCENT, disc(x, y, 128.0, 122.0, 88.0) * 0.95)
                colour = mix(colour, LIGHT, pawn(x, y))
            row.append((*colour, round(alpha * 255)))
        out.append(row)
    return out


def write_png(path, image):
    raw = b"".join(b"\x00" + bytes(v for pixel in row for v in pixel) for row in image)

    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def bmp_entry(image, size):
    step = SIZE // size
    sample = [
        [image[min(SIZE - 1, y * step + step // 2)][min(SIZE - 1, x * step + step // 2)] for x in range(size)]
        for y in range(size)
    ]
    xor = b""
    for y in range(size - 1, -1, -1):
        for x in range(size):
            r, g, b, a = sample[y][x]
            xor += bytes((b, g, r, a))
    mask = b"\x00" * (((size + 31) // 32) * 4 * size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    return header + xor + mask


def write_ico(path, image):
    sizes = (16, 32, 48, 64, 128, 256)
    entries = [bmp_entry(image, size) for size in sizes]
    out = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    directory = b""
    for entry, size in zip(entries, sizes):
        directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(entry), offset)
        offset += len(entry)
    path.write_bytes(out + directory + b"".join(entries))


def main():
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "icons"
    target.mkdir(parents=True, exist_ok=True)
    image = rows()
    write_png(target / "icon.png", image)
    write_ico(target / "icon.ico", image)
    print(f"wrote {target / 'icon.png'} and {target / 'icon.ico'}")


if __name__ == "__main__":
    main()
