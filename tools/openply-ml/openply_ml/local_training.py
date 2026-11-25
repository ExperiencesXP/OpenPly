"""Training-time local feature matrices and raked/class-weighted fitting."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Any, Protocol

import numpy as np
from sklearn.pipeline import Pipeline
from sklearn.utils.class_weight import compute_sample_weight

from .local_features import local_engineered_features, local_feature_names, local_same_search_best
from .training import resolve_class_weight


class Predictor(Protocol):
    def predict(self, matrix: np.ndarray) -> np.ndarray: ...


def local_matrix(
    records: Sequence[Mapping[str, Any]], *, include_rating: bool
) -> np.ndarray:
    """Build a float64 matrix in the exact local export feature order."""

    names = local_feature_names(include_rating=include_rating)
    vectors = [
        [local_engineered_features(record, include_rating=include_rating)[name] for name in names]
        for record in records
    ]
    return np.asarray(vectors, dtype=np.float64)


def predict_local_with_best(
    model: Predictor,
    records: Sequence[Mapping[str, Any]],
    *,
    include_rating: bool,
) -> list[str]:
    """Apply deterministic Best and invoke the learned model only for other rows."""

    predictions = ["best"] * len(records)
    non_best_indices = [
        index for index, record in enumerate(records) if not local_same_search_best(record)
    ]
    if not non_best_indices:
        return predictions
    non_best = [records[index] for index in non_best_indices]
    learned = model.predict(local_matrix(non_best, include_rating=include_rating))
    for index, label in zip(non_best_indices, learned, strict=True):
        predictions[index] = str(label)
    return predictions


def fit_local_model(
    model: Any,
    matrix: np.ndarray,
    target: np.ndarray,
    *,
    weight_mode: str,
    row_weights: Sequence[float] | None = None,
) -> str | dict[str, float] | None:
    """Fit sklearn or a pipeline with combined raking and class weights."""

    resolved = resolve_class_weight(weight_mode, target)
    sample_weight = compute_sample_weight(class_weight=resolved, y=target)
    if row_weights is not None:
        if len(row_weights) != len(target):
            raise ValueError("raking weights and target lengths differ")
        sample_weight *= np.asarray(row_weights, dtype=np.float64)
    if isinstance(model, Pipeline):
        final_step_name = model.steps[-1][0]
        model.fit(matrix, target, **{f"{final_step_name}__sample_weight": sample_weight})
    else:
        model.fit(matrix, target, sample_weight=sample_weight)
    return resolved
