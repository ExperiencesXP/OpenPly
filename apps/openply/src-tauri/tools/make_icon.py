"""OpenPly app icon: a hand-drawn pawn on the UI's dark tile.

No image toolchain is required, so the pixels, PNGs, multi-size ICO and macOS ICNS are written
here directly using the Python standard library. Regenerate with:

    python3 apps/openply/src-tauri/tools/make_icon.py
"""

import math
import struct
import sys
import zlib
from pathlib import Path

BASE_SIZE = 256.0
BACKGROUND = (0x18, 0x1B, 0x1F)
ACCENT = (0x5C, 0x7D, 0x38)
LIGHT = (0xF2, 0xF4, 0xF6)


def mix(dst, src, alpha):
    inv = 1.0 - alpha
    return (
        round(dst[0] * inv + src[0] * alpha),
        round(dst[1] * inv + src[1] * alpha),
        round(dst[2] * inv + src[2] * alpha),
    )


def render_rgba(size):
    """Render the OpenPly icon analytically at `size` x `size` as a list of RGBA rows."""
    scale = size / BASE_SIZE
    corner_r = 44.0 * scale
    corner_max = size - corner_r
    cx_mid = 128.0 * scale

    disc_accent_cy = 122.0 * scale
    disc_accent_r = 88.0 * scale

    head_cy = 88.0 * scale
    head_r = 36.0 * scale

    collar_top, collar_bot = 120.0 * scale, 134.0 * scale
    collar_half = 46.0 * scale

    stem_top, stem_bot = 132.0 * scale, 186.0 * scale
    stem_span = max(1.0, stem_bot - stem_top)
    stem_half_top, stem_half_bot = 40.0 * scale, 26.0 * scale

    base_top, base_bot = 186.0 * scale, 210.0 * scale
    base_half = 64.0 * scale

    hypot = math.hypot
    out = []
    for y in range(size):
        py = y + 0.5
        cy = min(max(py, corner_r), corner_max)
        shade = 1.0 - 0.18 * (y / size)
        bg = (
            round(BACKGROUND[0] * shade),
            round(BACKGROUND[1] * shade),
            round(BACKGROUND[2] * shade),
        )
        in_collar = collar_top <= py <= collar_bot
        in_stem = stem_top <= py <= stem_bot
        stem_half = (
            stem_half_top + (stem_half_bot - stem_half_top) * ((py - stem_top) / stem_span)
            if in_stem
            else 0.0
        )
        in_base = base_top <= py <= base_bot

        dy_accent = py - disc_accent_cy
        dy_head = py - head_cy
        dy_tile = py - cy

        row = []
        for x in range(size):
            px = x + 0.5
            cx = min(max(px, corner_r), corner_max)
            alpha = max(0.0, min(1.0, corner_r - hypot(px - cx, dy_tile) + 0.5))
            if alpha <= 0.0:
                row.append((0, 0, 0, 0))
                continue

            dx_mid = px - cx_mid
            adx = abs(dx_mid)
            accent_a = max(0.0, min(1.0, disc_accent_r - hypot(dx_mid, dy_accent) + 0.5)) * 0.95
            colour = mix(bg, ACCENT, accent_a) if accent_a > 0.0 else bg

            pawn_a = max(0.0, min(1.0, head_r - hypot(dx_mid, dy_head) + 0.5))
            if in_collar:
                a = max(0.0, min(1.0, collar_half - adx + 0.5))
                if a > pawn_a:
                    pawn_a = a
            if in_stem:
                a = max(0.0, min(1.0, stem_half - adx + 0.5))
                if a > pawn_a:
                    pawn_a = a
            if in_base:
                a = max(0.0, min(1.0, base_half - adx + 0.5))
                if a > pawn_a:
                    pawn_a = a

            if pawn_a > 0.0:
                colour = mix(colour, LIGHT, pawn_a)
            row.append((*colour, round(alpha * 255)))
        out.append(row)
    return out


def encode_png(size, rows):
    raw = b"".join(b"\x00" + bytes(v for pixel in row for v in pixel) for row in rows)

    def chunk(tag, data):
        body = tag + data
        return (
            struct.pack(">I", len(data))
            + body
            + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def bmp_ico_entry(size, rows):
    xor = bytearray()
    for y in range(size - 1, -1, -1):
        for r, g, b, a in rows[y]:
            xor.extend((b, g, r, a))
    mask = b"\x00" * (((size + 31) // 32) * 4 * size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    return header + bytes(xor) + mask


def write_ico(path, rendered_rows, png_bytes):
    # Classic BMP entries for <=128px (maximum compatibility with NSIS, WiX and Windows Explorer)
    # and PNG entry for 256px (the standard Windows Vista+ ICO format).
    sizes = (16, 24, 32, 48, 64, 128, 256)
    entries = [
        png_bytes[size] if size == 256 else bmp_ico_entry(size, rendered_rows[size])
        for size in sizes
    ]
    out = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    directory = bytearray()
    for entry, size in zip(entries, sizes):
        dim = 0 if size == 256 else size
        directory.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(entry), offset))
        offset += len(entry)
    path.write_bytes(out + bytes(directory) + b"".join(entries))


def write_icns(path, png_bytes):
    # Standard macOS ICNS types including Retina @2x slots up to 1024x1024.
    slots = (
        (b"icp4", 16),
        (b"icp5", 32),
        (b"ic11", 32),   # 16x16@2x
        (b"icp6", 64),
        (b"ic12", 64),   # 32x32@2x
        (b"ic07", 128),
        (b"ic13", 256),  # 128x128@2x
        (b"ic08", 256),
        (b"ic14", 512),  # 256x256@2x
        (b"ic09", 512),
        (b"ic10", 1024), # 512x512@2x
    )
    body = bytearray()
    for ostype, size in slots:
        data = png_bytes[size]
        body.extend(ostype)
        body.extend(struct.pack(">I", 8 + len(data)))
        body.extend(data)
    header = b"icns" + struct.pack(">I", 8 + len(body))
    path.write_bytes(header + bytes(body))


def main():
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "icons"
    target.mkdir(parents=True, exist_ok=True)

    needed_sizes = (16, 24, 32, 48, 64, 128, 256, 512, 1024)
    rendered_rows = {size: render_rgba(size) for size in needed_sizes}
    png_bytes = {size: encode_png(size, rendered_rows[size]) for size in needed_sizes}

    outputs = {
        "32x32.png": png_bytes[32],
        "128x128.png": png_bytes[128],
        "128x128@2x.png": png_bytes[256],
        "icon.png": png_bytes[512],
    }
    for name, data in outputs.items():
        (target / name).write_bytes(data)

    write_ico(target / "icon.ico", rendered_rows, png_bytes)
    write_icns(target / "icon.icns", png_bytes)

    written = ", ".join([*outputs.keys(), "icon.ico", "icon.icns"])
    print(f"wrote {written} in {target}")


if __name__ == "__main__":
    main()
