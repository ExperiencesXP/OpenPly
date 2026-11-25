"""Corpus-weighted metrics and paired whole-game uncertainty for local validation."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Any

import numpy as np

from .features import PLAIN_CLASSES
from .metrics import classification_metrics


def rating_bucket(rating: int) -> str:
    """Use the corpus sidecar's inclusive rating buckets."""

    if rating < 1500:
        return "<1500"
    if rating < 1800:
        return "1500-1799"
    if rating < 2100:
        return "1800-2099"
    if rating < 2400:
        return "2100-2399"
    if rating < 2700:
        return "2400-2699"
    return "2700+"


def _stratum(record: Mapping[str, Any], dimension: str) -> str:
    if dimension == "labels":
        return str(record["chesscom_class"])
    if dimension == "time_classes":
        return str(record["time_class"])
    if dimension == "rating_buckets":
        return rating_bucket(int(record["mover_elo"]))
    if dimension == "tactical":
        context = record["chesscom"]
        tactical = context.get("is_capture") == "1" or context.get("is_check") == "1"
        return "tactical" if tactical else "quiet"
    raise ValueError(f"unknown raking dimension: {dimension}")


def rake_weights(
    records: Sequence[Mapping[str, Any]],
    target_marginals: Mapping[str, Mapping[str, int]],
    *,
    dimensions: Sequence[str] = ("labels", "time_classes", "tactical"),
    iterations: int = 200,
) -> dict[str, Any]:
    """Iteratively proportional-fit row weights to supplied corpus marginals.

    Empty target strata fail closed rather than silently claiming a representative estimate.
    Returned weights have mean one so class weighting retains its original relative scale.
    """

    if not records:
        raise ValueError("cannot rake an empty table")
    if iterations <= 0:
        raise ValueError("raking iterations must be positive")
    targets: dict[str, dict[str, float]] = {}
    for dimension in dimensions:
        counts = target_marginals[dimension]
        total = float(sum(counts.values()))
        if total <= 0.0 or any(count <= 0 for count in counts.values()):
            raise ValueError(f"{dimension} targets must all be positive")
        targets[dimension] = {stratum: count / total for stratum, count in counts.items()}
        observed = {_stratum(record, dimension) for record in records}
        missing = set(targets[dimension]) - observed
        if missing:
            raise ValueError(f"{dimension} target has no rows for strata: {sorted(missing)}")
        extra = observed - set(targets[dimension])
        if extra:
            raise ValueError(f"{dimension} target omits observed strata: {sorted(extra)}")

    weights = np.ones(len(records), dtype=np.float64)
    for _ in range(iterations):
        for dimension in dimensions:
            strata = [_stratum(record, dimension) for record in records]
            current = {
                stratum: float(sum(weights[index] for index, value in enumerate(strata) if value == stratum))
                for stratum in targets[dimension]
            }
            current_total = float(weights.sum())
            factors = {
                stratum: targets[dimension][stratum] / (current[stratum] / current_total)
                for stratum in targets[dimension]
            }
            weights *= np.asarray([factors[stratum] for stratum in strata])
        weights /= float(weights.mean())

    diagnostics: dict[str, Any] = {}
    max_error = 0.0
    for dimension in dimensions:
        strata = [_stratum(record, dimension) for record in records]
        total = float(weights.sum())
        achieved = {
            stratum: float(sum(weights[index] for index, value in enumerate(strata) if value == stratum)) / total
            for stratum in targets[dimension]
        }
        errors = {
            stratum: achieved[stratum] - targets[dimension][stratum]
            for stratum in targets[dimension]
        }
        max_error = max(max_error, *(abs(value) for value in errors.values()))
        diagnostics[dimension] = {
            "target": targets[dimension],
            "achieved": achieved,
            "error": errors,
        }
    return {
        "weights": weights.tolist(),
        "dimensions": list(dimensions),
        "iterations": iterations,
        "effective_sample_size": float(weights.sum() ** 2 / np.square(weights).sum()),
        "max_absolute_marginal_error": max_error,
        "marginals": diagnostics,
    }


def weighted_classification_metrics(
    expected: Sequence[str],
    predicted: Sequence[str],
    classes: Sequence[str],
    weights: Sequence[float],
) -> dict[str, Any]:
    """Compute weighted agreement, per-class statistics and a weighted confusion matrix."""

    if not expected:
        raise ValueError("cannot score an empty table")
    if len(expected) != len(predicted) or len(expected) != len(weights):
        raise ValueError("expected, predicted and weight lengths differ")
    if any(weight < 0.0 for weight in weights):
        raise ValueError("weights must be non-negative")
    class_index = {label: index for index, label in enumerate(classes)}
    matrix = [[0.0 for _ in classes] for _ in classes]
    for truth, guess, weight in zip(expected, predicted, weights, strict=True):
        matrix[class_index[truth]][class_index[guess]] += weight
    total_weight = float(sum(weights))
    if total_weight <= 0.0:
        raise ValueError("weights must have a positive sum")

    per_class: dict[str, dict[str, int | float | None]] = {}
    recalls: list[float] = []
    for index, label in enumerate(classes):
        support = sum(matrix[index])
        predicted_count = sum(row[index] for row in matrix)
        correct = matrix[index][index]
        recall = correct / support if support else None
        precision = correct / predicted_count if predicted_count else None
        if recall is not None:
            recalls.append(recall)
        per_class[label] = {
            "support": support,
            "predicted": predicted_count,
            "correct": correct,
            "recall": recall,
            "precision": precision,
        }
    correct = sum(matrix[index][index] for index in range(len(classes)))
    return {
        "rows": len(expected),
        "weight_sum": total_weight,
        "correct": correct,
        "agreement": correct / total_weight,
        "balanced_recall": sum(recalls) / len(recalls),
        "per_class": per_class,
        "confusion_matrix": matrix,
        "class_order": list(classes),
    }


def paired_cluster_bootstrap(
    rows: Sequence[Mapping[str, Any]],
    expected: Sequence[str],
    candidate: Sequence[str],
    baseline: Sequence[str],
    *,
    repetitions: int,
    seed: int,
) -> dict[str, Any]:
    """Percentile intervals for paired candidate-minus-baseline deltas over whole games."""

    if repetitions <= 0:
        raise ValueError("repetitions must be positive")
    grouped: dict[str, list[int]] = {}
    for index, row in enumerate(rows):
        grouped.setdefault(str(row["game_id"]), []).append(index)
    game_rows = list(grouped.values())
    rng = np.random.default_rng(seed)
    expected_array = np.asarray(expected)
    candidate_array = np.asarray(candidate)
    baseline_array = np.asarray(baseline)
    agreement_deltas: list[float] = []
    balanced_deltas: list[float] = []
    recall_deltas: dict[str, list[float]] = {label: [] for label in PLAIN_CLASSES}
    for sampled_games in rng.integers(0, len(game_rows), size=(repetitions, len(game_rows))):
        indices = [
            row_index
            for game_index in sampled_games
            for row_index in game_rows[int(game_index)]
        ]
        truth = expected_array[indices].tolist()
        candidate_result = classification_metrics(
            truth, candidate_array[indices].tolist(), PLAIN_CLASSES
        )
        baseline_result = classification_metrics(
            truth, baseline_array[indices].tolist(), PLAIN_CLASSES
        )
        agreement_deltas.append(candidate_result["agreement"] - baseline_result["agreement"])
        balanced_deltas.append(candidate_result["balanced_recall"] - baseline_result["balanced_recall"])
        for label in PLAIN_CLASSES:
            candidate_recall = candidate_result["per_class"][label]["recall"]
            baseline_recall = baseline_result["per_class"][label]["recall"]
            if candidate_recall is not None and baseline_recall is not None:
                recall_deltas[label].append(candidate_recall - baseline_recall)

    def interval(values: Sequence[float]) -> list[float] | None:
        return np.percentile(values, [2.5, 97.5]).tolist() if values else None

    return {
        "method": "paired game-cluster percentile bootstrap",
        "repetitions": repetitions,
        "games": len(game_rows),
        "seed": seed,
        "agreement_delta_95ci": interval(agreement_deltas),
        "balanced_recall_delta_95ci": interval(balanced_deltas),
        "recall_delta_95ci": {label: interval(values) for label, values in recall_deltas.items()},
    }
