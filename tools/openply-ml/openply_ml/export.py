"""Compact, runtime-neutral export for sklearn tree ensembles and logistic pipelines."""

from __future__ import annotations

import json
import math
import sys
from pathlib import Path
from typing import Any

import numpy as np
from sklearn.ensemble import HistGradientBoostingClassifier

MODEL_FORMAT = "openply-hist-gradient-boosting-v1"
LOGISTIC_MODEL_FORMAT = "openply-logistic-regression-v1"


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


def export_logistic_model(
    model: Any,
    feature_names: list[str] | tuple[str, ...],
    provenance: dict[str, Any],
) -> dict[str, Any]:
    """Export median imputation, missing indicators, scaling and multiclass coefficients."""

    if len(model.steps) != 3:
        raise ValueError("expected imputer, scaler and logistic regression pipeline")
    imputer = model.steps[0][1]
    scaler = model.steps[1][1]
    logistic = model.steps[2][1]
    classes = [str(label) for label in logistic.classes_]
    if len(classes) < 3:
        raise ValueError("the compact logistic format requires multiclass softmax")
    indicators = (
        [int(index) for index in imputer.indicator_.features_]
        if imputer.indicator_ is not None
        else []
    )
    transformed = len(feature_names) + len(indicators)
    if len(scaler.mean_) != transformed or logistic.coef_.shape[1] != transformed:
        raise ValueError("logistic pipeline dimensions do not match feature names")
    return {
        "format": LOGISTIC_MODEL_FORMAT,
        "feature_names": list(feature_names),
        "classes": classes,
        "imputer_medians": [float(value) for value in imputer.statistics_],
        "missing_indicator_features": indicators,
        "scaler_mean": [float(value) for value in scaler.mean_],
        "scaler_scale": [float(value) for value in scaler.scale_],
        "intercept": [float(value) for value in logistic.intercept_],
        "coefficients": [
            [float(value) for value in row] for row in logistic.coef_
        ],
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

    if model["format"] not in {MODEL_FORMAT, LOGISTIC_MODEL_FORMAT}:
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

    if model["format"] == LOGISTIC_MODEL_FORMAT:
        transformed = [
            float(model["imputer_medians"][index]) if math.isnan(float(value)) else float(value)
            for index, value in enumerate(vector)
        ]
        transformed.extend(
            1.0 if math.isnan(float(vector[index])) else 0.0
            for index in model["missing_indicator_features"]
        )
        standardized = [
            (value - float(mean)) / float(scale)
            for value, mean, scale in zip(
                transformed, model["scaler_mean"], model["scaler_scale"], strict=True
            )
        ]
        raw = []
        for intercept, coefficients in zip(
            model["intercept"], model["coefficients"], strict=True
        ):
            raw.append(
                float(intercept)
                + sum(
                    value * float(coefficient)
                    for value, coefficient in zip(standardized, coefficients, strict=True)
                )
            )
    else:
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
