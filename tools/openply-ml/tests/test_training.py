"""Tests for model/data adaptation and game-clustered uncertainty."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path
from typing import cast

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.training import (  # noqa: E402
    cluster_bootstrap,
    fit_with_class_weight,
    matrix_for,
    predict_with_best,
    resolve_class_weight,
)
from test_features import row  # noqa: E402


class DummyModel:
    def predict(self, matrix: np.ndarray) -> np.ndarray:
        return np.where(matrix[:, 0] >= 0.0, "good", "mistake")


class TrainingTests(unittest.TestCase):
    def test_matrix_uses_exported_order(self) -> None:
        matrix = matrix_for([row()], include_rating=False)
        self.assertEqual(matrix.shape, (1, 32))
        self.assertEqual(matrix[0, 0], 50.0)
        self.assertEqual(matrix[0, 2], 20.0)

    def test_best_bypasses_model_and_other_rows_keep_order(self) -> None:
        rows = [
            row(played_is_best="1"),
            row(best_eval_cp_white="-50"),
            row(best_eval_cp_white="50"),
        ]
        predicted = predict_with_best(DummyModel(), rows, include_rating=False)
        self.assertEqual(predicted, ["best", "mistake", "good"])

    def test_game_bootstrap_is_reproducible_and_bounded(self) -> None:
        rows = [{"game_id": "a"}, {"game_id": "a"}, {"game_id": "b"}, {"game_id": "b"}]
        expected = ["best", "good", "good", "mistake"]
        predicted = ["best", "mistake", "good", "good"]
        first = cluster_bootstrap(rows, expected, predicted, repetitions=50, seed=19)
        second = cluster_bootstrap(rows, expected, predicted, repetitions=50, seed=19)
        self.assertEqual(first, second)
        self.assertEqual(first["repetitions"], 50)
        self.assertEqual(first["games"], 2)
        for interval in (first["agreement_95ci"], first["balanced_recall_95ci"]):
            self.assertGreaterEqual(interval[0], 0.0)
            self.assertLessEqual(interval[0], interval[1])
            self.assertLessEqual(interval[1], 1.0)

    def test_soft_balanced_weights_are_geometric_midpoint(self) -> None:
        target = np.asarray(["a", "a", "a", "a", "b"])
        weights = cast(dict[str, float], resolve_class_weight("soft_balanced", target))
        self.assertAlmostEqual(weights["a"], np.sqrt(0.625))
        self.assertAlmostEqual(weights["b"], np.sqrt(2.5))
        self.assertEqual(resolve_class_weight("balanced", target), "balanced")
        self.assertIsNone(resolve_class_weight("none", target))

    def test_soft_weights_fit_histogram_boosting_with_string_labels(self) -> None:
        from sklearn.ensemble import HistGradientBoostingClassifier

        matrix = np.asarray([[0.0], [0.1], [0.2], [0.3], [1.0]])
        target = np.asarray(["a", "a", "a", "a", "b"])
        model = HistGradientBoostingClassifier(
            max_iter=2, max_leaf_nodes=2, early_stopping=False, random_state=7
        )
        resolved = fit_with_class_weight(model, matrix, target, "soft_balanced")
        self.assertIsInstance(resolved, dict)
        self.assertEqual(model.predict(matrix).shape, (5,))

    def test_miss_only_weight_leaves_other_classes_unweighted(self) -> None:
        target = np.asarray(["good", "good", "good", "good", "miss"])
        weights = cast(dict[str, float], resolve_class_weight("miss_balanced", target))
        self.assertEqual(weights["good"], 1.0)
        self.assertEqual(weights["miss"], 2.5)


if __name__ == "__main__":
    unittest.main()
