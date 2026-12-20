"""From the UI directory, run python tools/benchmark-board.py with Pillow and CairoSVG."""
from io import BytesIO
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory
import json

import cairosvg
from PIL import Image, ImageDraw


def pieces(style):
    sprites = {}
    for symbol in "rnbqkpRNBQKP":
        name = ("w" if symbol.isupper() else "b") + symbol.upper()
        svg = Path("src/assets/pieces") / style / (name + ".svg")
        png = cairosvg.svg2png(url=str(svg), output_width=128, output_height=128)
        sprites[symbol] = Image.open(BytesIO(png)).convert("RGBA")
    return sprites


def render(flat, sprites, size, scale, colours):
    image = Image.new("RGB", (size + 264, size + 130), "#232323")
    draw = ImageDraw.Draw(image)
    for y in range(10, size, 19):
        draw.text((size + 105, y), "12. Nf3   Nc6   +0.3")
    step = round(size / 8)
    width = round(step * scale)
    inset = (step - width) // 2
    for i, symbol in enumerate(flat):
        row, col = divmod(i, 8)
        x, y = 83 + round(col * size / 8), 56 + round(row * size / 8)
        colour = "#cdd26a" if i in (20, 28) else colours[(row + col) % 2]
        draw.rectangle((x, y, x + step, y + step), fill=colour)
        if col == 0:
            draw.text((x, y), str(8 - row), fill=colours[1 - row % 2])
        if symbol != ".":
            sprite = sprites[symbol].resize((width, width))
            image.paste(sprite, (x + inset, y + inset), sprite)
        elif i in (27, 35):
            draw.ellipse((x + .38 * step, y + .38 * step, x + .62 * step, y + .62 * step),
                         fill="#888888")
    return image


positions = [
    ("r.bqk..rpppp.ppp..n..n......p.....B.P......P.N..PPP..PPPRNBQK..R",
     [192, 263, 384, 507, 624, 776], ("#82a5bb", "#be9388"), 78),
    ("r....rk.pp..bppp..n.pn....qp....P..P....Q.N.BN..P...BPPPR....RK.",
     [173, 239, 342, 455, 569, 716], ("#96b2ca", "#b0a7ba"), 68),
]
with TemporaryDirectory() as directory:
    cases = []
    for style in ["cburnett", "merida"]:
        sprites = pieces(style)
        for position, sizes, low_contrast, quality in positions:
            palettes = [("#eeeed2", "#769656"), ("#f0d9b5", "#b58863"),
                        low_contrast, ("#888888", "#444444")]
            for n, size in enumerate(sizes):
                flipped = bool(n % 2)
                scale = [1, .9, .98, .85, 1, .95][n]
                for j, colours in enumerate(palettes):
                    flat = position[::-1] if flipped else position
                    image = render(flat, sprites, size, scale, colours)
                    if flipped:
                        buf = BytesIO()
                        image.save(buf, "JPEG", quality=quality)
                        image = Image.open(buf)
                    path = Path(directory) / f"{style}-{size}-{j}.png"
                    image.save(path)
                    cases.append([str(path), flat, flipped])
    run(["node", "tools/score-board.mjs"], input=json.dumps(cases), text=True, check=True)
