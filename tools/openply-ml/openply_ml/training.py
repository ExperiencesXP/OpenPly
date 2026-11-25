"""Training-time adapters and game-clustered uncertainty estimates."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Any, Protocol

import numpy as np
from sklearn.utils.class_weight import compute_class_weight, compute_sample_weight

from .features import PLAIN_CLASSES, engineered_features, feature_names, is_deterministic_best
from .metrics import classification_metrics


class Predictor(Protocol):
    def predict(self, matrix: np.ndarray) -> np.ndarray: ...


def resolve_class_weight(mode: str, target: np.ndarray) -> str | dict[str, float] | None:
    """Resolve full or square-root-balanced (geometric-midpoint) class weights."""

    if mode == "none":
        return None
    if mode == "balanced":
        return "balanced"
    if mode not in {"soft_balanced", "miss_balanced"}:
        raise ValueError(f"unknown class-weight mode: {mode}")
    classes = np.unique(target)
    balanced = compute_class_weight(class_weight="balanced", classes=classes, y=target)
    if mode == "miss_balanced":
        return {
            str(label): float(weight) if label == "miss" else 1.0
            for label, weight in zip(classes, balanced, strict=True)
        }
    return {
        str(label): float(np.sqrt(weight))
        for label, weight in zip(classes, balanced, strict=True)
    }


def fit_with_class_weight(
    model: Any, matrix: np.ndarray, target: np.ndarray, mode: str
) -> str | dict[str, float] | None:
    """Fit with explicit sample weights for HGB's encoded-label soft-weight path."""

    resolved = resolve_class_weight(mode, target)
    if isinstance(resolved, dict):
        sample_weight = compute_sample_weight(class_weight=resolved, y=target)
        model.fit(matrix, target, sample_weight=sample_weight)
    else:
        model.fit(matrix, target)
    return resolved


def matrix_for(
    rows: Sequence[Mapping[str, str | None]], *, include_rating: bool
) -> np.ndarray:
    """Build a float64 matrix in the exact exported feature order."""

    names = feature_names(include_rating=include_rating)
    vectors = [
        [engineered_features(row, include_rating=include_rating)[name] for name in names]
        for row in rows
    ]
    return np.asarray(vectors, dtype=np.float64)


def predict_with_best(
    model: Predictor,
    rows: Sequence[Mapping[str, str | None]],
    *,
    include_rating: bool,
) -> list[str]:
    """Apply deterministic Best and invoke the learned model only for other moves."""

    predictions = ["best"] * len(rows)
    non_best_indices = [
        index for index, row in enumerate(rows) if not is_deterministic_best(row)
    ]
    if not non_best_indices:
        return predictions
    non_best_rows = [rows[index] for index in non_best_indices]
    learned = model.predict(matrix_for(non_best_rows, include_rating=include_rating))
    for index, label in zip(non_best_indices, learned, strict=True):
        predictions[index] = str(label)
    return predictions


def cluster_bootstrap(
    rows: Sequence[Mapping[str, str | None]],
    expected: Sequence[str],
    predicted: Sequence[str],
    *,
    repetitions: int,
    seed: int,
) -> dict[str, Any]:
    """Percentile intervals resampling whole games, not correlated individual moves."""

    if repetitions <= 0:
        raise ValueError("repetitions must be positive")
    grouped: dict[str, list[int]] = {}
    for index, row in enumerate(rows):
        grouped.setdefault(str(row["game_id"]), []).append(index)
    game_rows = list(grouped.values())
    rng = np.random.default_rng(seed)
    expected_array = np.asarray(expected)
    predicted_array = np.asarray(predicted)
    agreements: list[float] = []
    balanced: list[float] = []
    recalls: dict[str, list[float]] = {label: [] for label in PLAIN_CLASSES}

    for sampled_games in rng.integers(
        0, len(game_rows), size=(repetitions, len(game_rows))
    ):
        indices = [
            row_index
            for game_index in sampled_games
            for row_index in game_rows[int(game_index)]
        ]
        result = classification_metrics(
            expected_array[indices].tolist(), predicted_array[indices].tolist(), PLAIN_CLASSES
        )
        agreements.append(result["agreement"])
        balanced.append(result["balanced_recall"])
        for label in PLAIN_CLASSES:
            recall = result["per_class"][label]["recall"]
            if recall is not None:
                recalls[label].append(recall)

    def interval(values: Sequence[float]) -> list[float]:
        return np.percentile(values, [2.5, 97.5]).tolist()

    return {
        "method": "game-cluster percentile bootstrap",
        "repetitions": repetitions,
        "games": len(game_rows),
        "seed": seed,
        "agreement_95ci": interval(agreements),
        "balanced_recall_95ci": interval(balanced),
        "recall_95ci": {
            label: interval(values) if values else None for label, values in recalls.items()
        },
    }
