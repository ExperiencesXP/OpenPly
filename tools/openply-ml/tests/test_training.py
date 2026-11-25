"""Tests for model/data adaptation and game-clustered uncertainty."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.training import cluster_bootstrap, matrix_for, predict_with_best  # noqa: E402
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


if __name__ == "__main__":
    unittest.main()
