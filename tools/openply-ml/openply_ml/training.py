"""Training-time adapters and game-clustered uncertainty estimates."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Any, Protocol

import numpy as np

from .features import PLAIN_CLASSES, engineered_features, feature_names, is_deterministic_best
from .metrics import classification_metrics


class Predictor(Protocol):
    def predict(self, matrix: np.ndarray) -> np.ndarray: ...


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
