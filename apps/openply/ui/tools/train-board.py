"""Rebuild the optional square classifier from cburnett and Merida artwork.
Run with OPENBLAS_NUM_THREADS=1 python tools/train-board.py, then pin the printed
SHA-256 in boardModel.ts. Requires numpy, pillow, cairosvg, scikit-learn and onnx.
No player data or screenshots are used. Training versions: Python 3.12, numpy
2.5.5, Pillow 13.0.0, CairoSVG 2.9.1, scikit-learn 1.10.0 and onnx 1.24.0.
"""
from hashlib import sha256
from io import BytesIO
from pathlib import Path

import cairosvg
import numpy as np
from onnx import TensorProto, checker, helper, numpy_helper
from PIL import Image, ImageDraw, ImageFilter
from sklearn.neural_network import MLPClassifier

ASSETS = Path(__file__).resolve().parents[1] / "src/assets"
rng = np.random.default_rng(42)


def examples(piece, artwork):
    # Render a variety of scales, offsets, board colours, contrast and blur.
    if piece != ".":
        name = ("w" if piece.isupper() else "b") + piece.upper()
        svg = artwork / (name + ".svg")
        png = cairosvg.svg2png(url=str(svg), output_width=128, output_height=128)
        sprite = Image.open(BytesIO(png)).convert("RGBA")
    for _ in range(1000):
        bg = int(rng.integers(45, 256))
        tile = Image.new("L", (48, 48), bg)
        if piece != ".":
            w, h = rng.integers(38, 54, size=2)
            x, y = rng.integers(-2, 3, size=2)
            img = sprite.resize((w, h))
            floor, ceiling = rng.integers(0, min(65, bg)), rng.integers(215, 256)
            grey = img.convert("L").point(lambda p: floor + p * (ceiling - floor) / 255)
            tile.paste(grey, ((48-w)//2 + x, (48-h)//2 + y), img)
        elif rng.random() < 0.6:
            # Legal destination dots.
            radius = int(rng.integers(4, 10))
            ink = int(np.clip(bg + rng.integers(-65, 36), 0, 255))
            ImageDraw.Draw(tile).ellipse((24-radius, 24-radius, 24+radius, 24+radius), fill=ink)
        tile = tile.filter(ImageFilter.GaussianBlur(rng.uniform(0, 1.25)))
        pixels = np.array(tile, dtype=float) + rng.normal(0, 4, (48, 48))
        d = pixels - bg
        feature = np.where(abs(d) < 12, 0, d / np.where(d < 0, max(80, bg), max(22, 255-bg)))
        feature = feature.reshape(16, 3, 16, 3).mean(axis=(1, 3))
        # Square labels and annotations at the corners.
        for _ in range(4):
            i, j = rng.choice([0, 14], 2)
            feature[i:i+2, j:j+2] = rng.uniform(-0.45, 0.45)
        # Masked arrows and grid lines.
        if rng.random() < 0.35:
            width = rng.integers(2, 5)
            col = rng.integers(1, 16 - width)
            if rng.random() < 0.5:
                col = (16 - width) // 2
            # JPEG bleed at the edges of a saturated arrow can leave
            # narrow traces of contrast on either side of the mask.
            view = feature if rng.random() < 0.8 else feature.T
            view[:, col:col+width] = 0
            view[:, [col-1, col+width]] += rng.uniform(-0.15, 0.15)
        if rng.random() < 0.5:
            feature[[0, -1], :] = rng.uniform(-0.4, 0.4)
            feature[:, [0, -1]] = rng.uniform(-0.4, 0.4)
        yield feature.flatten()


artworks = [ASSETS / "pieces/cburnett", ASSETS / "pieces/merida"]
data = [(v, i) for i, piece in enumerate(".PNBRQKpnbrqk")
        for artwork in artworks for v in examples(piece, artwork)]
x, y = zip(*data)
net = MLPClassifier((128,), random_state=42, max_iter=160, early_stopping=True,
                    n_iter_no_change=15, validation_fraction=0.15)
net.fit(np.array(x, dtype=np.float32), y)
print("Synthetic validation accuracy", net.best_validation_score_)
weights = [numpy_helper.from_array(a, name) for a, name in
           zip(net.coefs_ + net.intercepts_, ["w0", "w1", "b0", "b1"])]
graph = helper.make_graph([
    helper.make_node("Gemm", ["tiles", "w0", "b0"], ["hidden"]),
    helper.make_node("Relu", ["hidden"], ["activated"]),
    helper.make_node("Gemm", ["activated", "w1", "b1"], ["logits"]),
    helper.make_node("Softmax", ["logits"], ["scores"], axis=1),
], "OpenPly squares", [helper.make_tensor_value_info("tiles", TensorProto.FLOAT, [64, 256])],
    [helper.make_tensor_value_info("scores", TensorProto.FLOAT, [64, 13])], weights)
model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 13)], ir_version=8)
checker.check_model(model)
body = model.SerializeToString()
(ASSETS / "board.onnx").write_bytes(body)
print(sha256(body).hexdigest())
