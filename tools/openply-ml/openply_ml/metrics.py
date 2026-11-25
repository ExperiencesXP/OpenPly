"""Whole-table metrics with deterministic Best included."""

from __future__ import annotations

from collections.abc import Sequence
from typing import Any


def classification_metrics(
    expected: Sequence[str], predicted: Sequence[str], classes: Sequence[str]
) -> dict[str, Any]:
    """Return agreement, macro recall, per-class statistics and a dense confusion matrix."""

    if not expected:
        raise ValueError("cannot score an empty table")
    if len(expected) != len(predicted):
        raise ValueError("expected and predicted lengths differ")
    class_index = {label: index for index, label in enumerate(classes)}
    matrix = [[0 for _ in classes] for _ in classes]
    for truth, guess in zip(expected, predicted, strict=True):
        matrix[class_index[truth]][class_index[guess]] += 1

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
        "correct": correct,
        "agreement": correct / len(expected),
        "balanced_recall": sum(recalls) / len(recalls),
        "per_class": per_class,
        "confusion_matrix": matrix,
        "class_order": list(classes),
    }
