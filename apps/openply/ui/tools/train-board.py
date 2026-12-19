"""Rebuild the optional square classifier from OpenPly's bundled cburnett artwork.
Run with OPENBLAS_NUM_THREADS=1 python tools/train-board.py, then pin the printed
SHA-256 in boardModel.ts. Requires numpy, pillow, cairosvg, scikit-learn and onnx.
No player data or screenshots are used.
"""
from hashlib import sha256
from io import BytesIO
from pathlib import Path

import cairosvg
import numpy as np
from onnx import TensorProto, checker, helper, numpy_helper
from PIL import Image, ImageFilter
from sklearn.neural_network import MLPClassifier

ASSETS = Path(__file__).resolve().parents[1] / "src/assets"
rng = np.random.default_rng(42)


def examples(piece):
    # Render a variety of scales, offsets, board colours, contrast and blur.
    if piece != ".":
        name = ("w" if piece.isupper() else "b") + piece.upper()
        svg = ASSETS / "pieces/cburnett" / (name + ".svg")
        png = cairosvg.svg2png(url=str(svg), output_width=128, output_height=128)
        sprite = Image.open(BytesIO(png)).convert("RGBA")
    for _ in range(650):
        bg = int(rng.integers(80, 246))
        tile = Image.new("L", (48, 48), bg)
        if piece != ".":
            w, h = rng.integers(42, 53, size=2)
            x, y = rng.integers(-2, 3, size=2)
            img = sprite.resize((w, h))
            floor, ceiling = rng.integers(0, 60), rng.integers(215, 256)
            grey = img.convert("L").point(lambda p: floor + p * (ceiling - floor) / 255)
            tile.paste(grey, ((48-w)//2 + x, (48-h)//2 + y), img)
        tile = tile.filter(ImageFilter.GaussianBlur(rng.uniform(0, 1.25)))
        pixels = np.array(tile, dtype=float) + rng.normal(0, 4, (48, 48))
        d = pixels - bg
        feature = np.where(abs(d) < 12, 0, d / np.where(d < 0, max(80, bg), max(55, 255-bg)))
        feature = feature.reshape(16, 3, 16, 3).mean(axis=(1, 3))
        # Square labels and annotations at the corners.
        for _ in range(4):
            i, j = rng.choice([0, 14], 2)
            feature[i:i+2, j:j+2] = rng.uniform(-0.45, 0.45)
        yield feature.flatten()


data = [(v, i) for i, piece in enumerate(".PNBRQKpnbrqk") for v in examples(piece)]
x, y = zip(*data)
net = MLPClassifier((64,), random_state=42, max_iter=160, early_stopping=True,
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
