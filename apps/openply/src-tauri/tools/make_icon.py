"""OpenPly app icon: a hand-drawn pawn on the UI's dark tile.

No image toolchain is required: the pixels, PNGs, multi-size ICO, and macOS ICNS are written here
directly from the same parametric geometry (256-unit design space). Regenerate with
`python3 tools/make_icon.py` (writes `icons/`).
"""

import math
import struct
import sys
import zlib
from pathlib import Path

BASE = 256.0
BACKGROUND = (0x18, 0x1B, 0x1F)
ACCENT = (0x5C, 0x7D, 0x38)
LIGHT = (0xF2, 0xF4, 0xF6)


def disc(x, y, cx, cy, radius, aa):
    d = math.hypot(x - cx, y - cy)
    return max(0.0, min(1.0, (radius - d) / aa + 0.5))


def tile(x, y, aa):
    cx = min(max(x, 44.0), BASE - 44.0)
    cy = min(max(y, 44.0), BASE - 44.0)
    return max(0.0, min(1.0, (44.0 - math.hypot(x - cx, y - cy)) / aa + 0.5))


def band(x, y, top, bottom, half_top, half_bottom, aa):
    if not (top - aa <= y <= bottom + aa):
        return 0.0
    t = max(0.0, min(1.0, (y - top) / max(1.0, bottom - top)))
    half = half_top + (half_bottom - half_top) * t
    horiz = max(0.0, min(1.0, (half - abs(x - 128.0)) / aa + 0.5))
    vert = max(0.0, min(1.0, min(y - top, bottom - y) / aa + 0.5))
    return horiz * vert


def pawn(x, y, aa):
    return max(
        disc(x, y, 128.0, 88.0, 36.0, aa),
        band(x, y, 120.0, 134.0, 46.0, 46.0, aa),
        band(x, y, 132.0, 186.0, 40.0, 26.0, aa),
        band(x, y, 186.0, 210.0, 64.0, 64.0, aa),
    )


def mix(dst, src, alpha):
    return tuple(round(d * (1 - alpha) + s * alpha) for d, s in zip(dst, src))


def render(size):
    scale = BASE / size
    aa = scale
    out = []
    for py in range(size):
        y = (py + 0.5) * scale
        row = []
        for px in range(size):
            x = (px + 0.5) * scale
            alpha = tile(x, y, aa)
            colour = (0, 0, 0)
            if alpha > 0:
                shade = 1.0 - 0.18 * (y / BASE)
                colour = tuple(round(c * shade) for c in BACKGROUND)
                colour = mix(colour, ACCENT, disc(x, y, 128.0, 122.0, 88.0, aa) * 0.95)
                colour = mix(colour, LIGHT, pawn(x, y, aa))
            row.append((*colour, round(alpha * 255)))
        out.append(row)
    return out


def encode_png(image):
    size = len(image)
    raw = b"".join(b"\x00" + bytes(v for pixel in row for v in pixel) for row in image)

    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def write_png(path, image):
    path.write_bytes(encode_png(image))


def bmp_entry(image):
    size = len(image)
    xor = b""
    for y in range(size - 1, -1, -1):
        for x in range(size):
            r, g, b, a = image[y][x]
            xor += bytes((b, g, r, a))
    mask = b"\x00" * (((size + 31) // 32) * 4 * size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    return header + xor + mask


def write_ico(path, images_by_size):
    sizes = (16, 32, 48, 64, 128, 256)
    entries = [bmp_entry(images_by_size[size]) for size in sizes]
    out = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    directory = b""
    for entry, size in zip(entries, sizes):
        directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(entry), offset)
        offset += len(entry)
    path.write_bytes(out + directory + b"".join(entries))


def write_icns(path, pngs_by_size):
    # Modern PNG-encoded ICNS entries (supported since macOS 10.7; OpenPly targets 10.15+).
    specs = (
        (b"icp4", 16),
        (b"icp5", 32),
        (b"icp6", 64),
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
        (b"ic10", 1024),
        (b"ic11", 32),   # 16x16@2x
        (b"ic12", 64),   # 32x32@2x
        (b"ic13", 256),  # 128x128@2x
        (b"ic14", 512),  # 256x256@2x
    )
    chunks = []
    for ostype, size in specs:
        data = pngs_by_size[size]
        chunks.append(ostype + struct.pack(">I", 8 + len(data)) + data)
    body = b"".join(chunks)
    path.write_bytes(b"icns" + struct.pack(">I", 8 + len(body)) + body)


def main():
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "icons"
    target.mkdir(parents=True, exist_ok=True)
    needed_sizes = (16, 32, 48, 64, 128, 256, 512, 1024)
    images = {s: render(s) for s in needed_sizes}
    pngs = {s: encode_png(images[s]) for s in (16, 32, 64, 128, 256, 512, 1024)}

    (target / "32x32.png").write_bytes(pngs[32])
    (target / "128x128.png").write_bytes(pngs[128])
    (target / "128x128@2x.png").write_bytes(pngs[256])
    (target / "icon.png").write_bytes(pngs[512])
    write_ico(target / "icon.ico", images)
    write_icns(target / "icon.icns", pngs)
    print(f"wrote full icon set into {target}")


if __name__ == "__main__":
    main()
