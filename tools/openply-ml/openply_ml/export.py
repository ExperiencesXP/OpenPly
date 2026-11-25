"""Compact, runtime-neutral export for sklearn HistGradientBoostingClassifier."""

from __future__ import annotations

import json
import math
import sys
from pathlib import Path
from typing import Any

import numpy as np
from sklearn.ensemble import HistGradientBoostingClassifier

MODEL_FORMAT = "openply-hist-gradient-boosting-v1"


def export_histogram_model(
    model: HistGradientBoostingClassifier,
    feature_names: list[str] | tuple[str, ...],
    provenance: dict[str, Any],
) -> dict[str, Any]:
    """Export actual (not binned) thresholds and pre-shrunk leaf values.

    sklearn's private predictor structure is intentionally isolated here. The integration test
    against ``predict_proba`` guards the pinned training version; native inference has no sklearn
    or Python dependency.
    """

    if not model._is_fitted():
        raise ValueError("model must be fitted")
    trees: list[list[dict[str, list[list[float | int]]]]] = []
    for iteration in model._predictors:
        class_trees: list[dict[str, list[list[float | int]]]] = []
        for predictor in iteration:
            nodes: list[list[float | int]] = []
            for node in predictor.nodes:
                is_leaf = bool(node["is_leaf"])
                threshold = float(node["num_threshold"])
                if math.isnan(threshold):
                    raise ValueError("HGB split threshold is NaN")
                if math.isinf(threshold):
                    # sklearn uses +/-inf for a boundary split. The largest finite float keeps
                    # every reachable finite-feature branch identical and satisfies compact JSON.
                    threshold = math.copysign(sys.float_info.max, threshold)
                nodes.append(
                    [
                        int(is_leaf),
                        0 if is_leaf else int(node["feature_idx"]),
                        0.0 if is_leaf else threshold,
                        0 if is_leaf else int(bool(node["missing_go_to_left"])),
                        0 if is_leaf else int(node["left"]),
                        0 if is_leaf else int(node["right"]),
                        float(node["value"]),
                    ]
                )
            class_trees.append({"nodes": nodes})
        trees.append(class_trees)

    return {
        "format": MODEL_FORMAT,
        "feature_names": list(feature_names),
        "classes": [str(label) for label in model.classes_],
        "baseline_prediction": [float(value) for value in model._baseline_prediction.ravel()],
        "trees": trees,
        "provenance": provenance,
    }


def _softmax(values: list[float]) -> list[float]:
    peak = max(values)
    exponentials = [math.exp(value - peak) for value in values]
    total = sum(exponentials)
    return [value / total for value in exponentials]


def predict_exported(
    model: dict[str, Any],
    vector: list[float] | tuple[float, ...] | np.ndarray,
    *,
    played_is_best: bool = False,
) -> dict[str, Any]:
    """Reference implementation of the native JSON inference contract."""

    if model["format"] != MODEL_FORMAT:
        raise ValueError(f"unsupported model format: {model['format']}")
    learned_classes = [str(label) for label in model["classes"]]
    includes_best = "best" in learned_classes
    classes = learned_classes if includes_best else ["best", *learned_classes]
    if played_is_best:
        probabilities = [0.0] * len(classes)
        probabilities[classes.index("best")] = 1.0
        return {"label": "best", "probabilities": probabilities}
    if len(vector) != len(model["feature_names"]):
        raise ValueError("feature vector length does not match the model")

    raw = [float(value) for value in model["baseline_prediction"]]
    for class_trees in model["trees"]:
        for class_index, predictor in enumerate(class_trees):
            nodes = predictor["nodes"]
            node_index = 0
            while True:
                node = nodes[node_index]
                if node[0] == 1:
                    raw[class_index] += float(node[6])
                    break
                value = float(vector[int(node[1])])
                go_left = bool(node[3]) if math.isnan(value) else value <= float(node[2])
                node_index = int(node[4] if go_left else node[5])

    probabilities = _softmax(raw)
    best_index = max(range(len(probabilities)), key=probabilities.__getitem__)
    if includes_best:
        return {"label": classes[best_index], "probabilities": probabilities}
    return {"label": classes[best_index + 1], "probabilities": [0.0, *probabilities]}


def write_model_json(model: dict[str, Any], path: Path) -> int:
    """Write deterministic compact JSON and return its exact byte size."""

    path.parent.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(model, ensure_ascii=True, separators=(",", ":"), allow_nan=False) + "\n"
    path.write_text(payload, encoding="utf-8", newline="\n")
    return path.stat().st_size
