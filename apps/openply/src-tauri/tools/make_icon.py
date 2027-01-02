"""OpenPly app icon: a white king on the dark green 8x8 board.

No image toolchain is required: the pixels, PNGs, multi-size ICO, macOS ICNS and the SVG logo are
written here directly from the same outlines (256-unit design space). Regenerate with
`python3 tools/make_icon.py` (writes `icons/`, the UI's `favicon.svg` and
`logo.svg`, and the browser extension's icons).
"""

import math
import re
import struct
import sys
import zlib
from pathlib import Path

BASE = 256.0
CORNER = 60
INK, WHITE, SHADE = "#1a280f", "#ffffff", "#bccdae"
# Right half of the king from the dome down to the foot; the left half mirrors it.
HALF = (
    "M128 52H134C141 54 145 59 146 66C156 71 171 72 181 78C189 84 189 95 183 104C175 116 165 125 157 136"
    "C167 136 173 141 173 148C173 155 167 159 157 159C163 176 172 190 185 198C197 202 201 210 201 222"
    "C201 236 194 240 180 242Q154 246 128 246"
)
# One shade down the right side: its edge follows the crown, collar and foot, then the outline leads back up.
SIDE = (
    "M132.25 52V54C135 56 136.8 60 137.4 66C142.6 71 150.4 72 155.6 78C159.7 84 159.7 95 156.6 104"
    "C152.4 116 146.4 126 141.4 141C148.5 141.6 151.4 145 151.4 149.6C151.4 155 148.5 160 143 164"
    "C146.2 176 150.9 190 157.6 198C163.9 202 166 210 166 222C166 236 162.3 240 154 245"
)
# The crown's shadow on the collar and the collar's on the body, from corner to corner of the outline.
CONTACT = (
    "M99 136Q113.5 142 128 142Q142.5 142 157 136Q128 163 99 136Z",
    "M99 159Q113.5 165 128 165Q142.5 165 157 159Q128 188 99 159Z",
)


def numbers(path):
    """Absolute commands of a path as (letter, [coordinates])."""
    return [(c, [float(n) for n in re.findall(r"-?[\d.]+", a)]) for c, a in re.findall(r"([MLHVCQZ])([^MLHVCQZ]*)", path)]


def fmt(value):
    return f"{value:.2f}".rstrip("0").rstrip(".")


def reverse_half(path, mirror):
    """The half outline drawn backwards, mirrored to the left side or not, without its first point."""
    points, segments = None, []
    for c, a in numbers(path):
        if c == "M":
            points = (a[0], a[1])
            continue
        if c == "H":
            a = [a[0], points[1]]
        segments.append(("L" if c == "H" else c, points, a))
        points = (a[-2], a[-1])
    fx = (lambda x: BASE - x) if mirror else (lambda x: x)
    out = []
    for c, start, a in reversed(segments):
        controls = [(a[k], a[k + 1]) for k in range(0, len(a) - 2, 2)][::-1] + [start]
        out.append(c + " ".join(f"{fmt(fx(x))} {fmt(y)}" for x, y in controls))
    return "".join(out)


KING = HALF + reverse_half(HALF, True) + "Z"
# The foot's bottom edge from where the shade meets it (half of the outline's last curve), then the outline back up.
SIDE_SHADE = SIDE + "Q167 244 180 242" + reverse_half(HALF[: HALF.index("Q")], False) + "Z"


def cross(post, arm, top=13.0, middle=34.5, depth=5.5, bar=None):
    """The cross, turned slightly to the left: its front, and the strip of its right side in shade."""
    left = 128 - depth / 2
    up, low = middle - (bar or post), middle + (bar or post)

    def outline(wide):
        right = left + wide
        return (
            f"M{fmt(left - post)} {fmt(top)}H{fmt(right + post)}V{fmt(up)}H{fmt(right + arm)}V{fmt(low)}"
            f"H{fmt(right + post)}V54H{fmt(left - post)}V{fmt(low)}H{fmt(left - arm)}V{fmt(up)}H{fmt(left - post)}Z"
        )

    return outline(0), outline(depth)


def style(size):
    """Small icons get calmer squares, a thicker outline and a sturdier cross; the tiniest no shadows."""
    if size <= 20:
        return {"board": ("#456c27", "#3a5b22"), "ink": 7.0, "cross": cross(16, 32, 2, 24, 0, 8), "contact": ()}
    if size <= 40:
        return {"board": ("#456c27", "#3a5b22"), "ink": 7.0, "cross": cross(8.75, 23, 13, 34.5, 6.9), "contact": CONTACT}
    return {"board": ("#4e7a2b", "#33501f"), "ink": 5.5, "cross": cross(7, 21), "contact": CONTACT}


def layers(size):
    """(path, fill, outline width) from back to front, on top of the board."""
    look = style(size)
    front, whole = look["cross"]
    return [
        (whole, INK, look["ink"]), (KING, INK, look["ink"]),
        (KING, WHITE, 0), (whole, SHADE, 0), (front, WHITE, 0),
        (SIDE_SHADE, SHADE, 0), *((path, SHADE, 0) for path in look["contact"]),
    ]


def flatten(path):
    points, cx, cy = [], 0.0, 0.0
    for c, a in numbers(path):
        if c == "Z":
            continue
        if c == "H":
            a = [a[0], cy]
        elif c == "V":
            a = [cx, a[0]]
        if c in "CQ":
            ctrl = [(cx, cy)] + [(a[k], a[k + 1]) for k in range(0, len(a), 2)]
            for step in range(1, 25):
                t, level = step / 24, ctrl
                while len(level) > 1:
                    level = [(p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t) for p, q in zip(level, level[1:])]
                points.append(level[0])
        else:
            points.append((a[0], a[1]))
        cx, cy = a[-2], a[-1]
    return points


def crossings(points, y):
    xs = []
    for (x0, y0), (x1, y1) in zip(points, points[1:] + points[:1]):
        if (y0 > y) != (y1 > y):
            xs.append(x0 + (y - y0) * (x1 - x0) / (y1 - y0))
    xs.sort()
    return list(zip(xs[::2], xs[1::2]))


def outline_spans(points, y, radius):
    """Where the row crosses a round-jointed line of the given radius along the closed outline."""
    spans = []
    for (x0, y0), (x1, y1) in zip(points, points[1:] + points[:1]):
        if not min(y0, y1) - radius < y < max(y0, y1) + radius:
            continue
        if abs(y - y0) < radius:
            half = math.sqrt(radius * radius - (y - y0) ** 2)
            spans.append((x0 - half, x0 + half))
        length = math.hypot(x1 - x0, y1 - y0)
        if length:
            nx, ny = (y0 - y1) / length * radius, (x1 - x0) / length * radius
            spans += crossings([(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)], y)
    return spans


def tile_span(y):
    d = max(CORNER - y, y - (BASE - CORNER), 0.0)
    inset = CORNER - math.sqrt(max(0.0, CORNER * CORNER - d * d))
    return inset, BASE - inset


def rgb(colour):
    return tuple(int(colour[k:k + 2], 16) for k in (1, 3, 5))


def render(size):
    scale = BASE / size
    rows = 4 if size >= 256 else 16
    board = [rgb(c) for c in style(size)["board"]]
    shapes = [(flatten(path), rgb(fill), width) for path, fill, width in layers(size)]
    out = []
    for py in range(size):
        total = [[0.0, 0.0, 0.0, 0.0] for _ in range(size)]
        for sub in range(rows):
            y = (py + (sub + 0.5) / rows) * scale
            left, right = tile_span(y)
            painted = [(f * 32.0, f * 32.0 + 32.0, board[(f + int(y // 32)) % 2]) for f in range(8)]
            for points, colour, width in shapes:
                spans = crossings(points, y) + (outline_spans(points, y, width / 2) if width else [])
                painted += [(a, b, colour) for a, b in spans]
            cuts = sorted({left, right, *(min(max(v, left), right) for a, b, _ in painted for v in (a, b))})
            for a, b in zip(cuts, cuts[1:]):
                mid = (a + b) / 2
                colour = next(c for s, e, c in reversed(painted) if s <= mid <= e)
                a, b = a / scale, b / scale
                for px in range(int(a), min(size, math.ceil(b))):
                    cover = min(b, px + 1) - max(a, px)
                    if cover > 0:
                        cell = total[px]
                        cell[0] += colour[0] * cover
                        cell[1] += colour[1] * cover
                        cell[2] += colour[2] * cover
                        cell[3] += cover
        out.append([
            (*(min(255, round(v / c[3])) for v in c[:3]), min(255, round(c[3] / rows * 255))) if c[3] > 0 else (0, 0, 0, 0)
            for c in total
        ])
    return out


def board_path():
    """The dark squares, with the ones at the corners cut to the tile's rounding."""
    k = CORNER - math.sqrt(CORNER * CORNER - 28 * 28)
    n, f = fmt(k), fmt(BASE - k)
    arc = f"A{CORNER} {CORNER} 0 0 1 "
    cut = {
        (0, 1): f"M32 {n}{arc}60 0H64V32H32Z", (1, 0): f"M{n} 32H32V64H0V60{arc}{n} 32Z",
        (0, 7): f"M224 {n}{arc}{f} 32H224Z", (7, 0): f"M32 {f}{arc}{n} 224H32Z",
        (7, 6): f"M224 {f}{arc}196 256H192V224H224Z", (6, 7): f"M{f} 224H224V192H256V196{arc}{f} 224Z",
    }
    return "".join(
        cut.get((r, c), f"M{c * 32} {r * 32}h32v32h-32z") for r in range(8) for c in range(8) if (r + c) % 2
    )


def svg(size, attributes=""):
    light, dark = style(size)["board"]
    shapes = "".join(
        f'<path d="{path}" fill="{fill}"' + (f' stroke="{fill}" stroke-width="{fmt(width)}" stroke-linejoin="round"' if width else "") + "/>"
        for path, fill, width in layers(size)
    )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg"{attributes} viewBox="0 0 256 256"><rect width="256" height="256" rx="{CORNER}" fill="{light}"/>'
        f'<path d="{board_path()}" fill="{dark}"/>{shapes}</svg>'
    )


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
    if len(sys.argv) <= 1:
        ui = Path(__file__).resolve().parents[2] / "ui"
        extension = Path(__file__).resolve().parents[4] / "extension" / "icons"
        for size in (32, 128):
            (extension / f"{size}.png").write_bytes(pngs[size])
        (ui / "public" / "favicon.svg").write_text(svg(256) + "\n", encoding="utf-8", newline="\n")
        (ui / "src" / "assets" / "logo.svg").write_text(svg(32) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote full icon set into {target}")


if __name__ == "__main__":
    main()
