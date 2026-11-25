"""Tests for local model matrices, prediction and weighted fitting."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.local_features import local_feature_names  # noqa: E402
from openply_ml.local_training import (  # noqa: E402
    fit_local_model,
    local_matrix,
    predict_local_with_best,
)
from test_local_features import local_record  # noqa: E402


class DummyModel:
    def predict(self, matrix: np.ndarray) -> np.ndarray:
        return np.where(matrix[:, 0] >= 0.0, "good", "mistake")


class LocalTrainingTests(unittest.TestCase):
    def test_matrix_uses_local_exported_order(self) -> None:
        matrix = local_matrix([local_record()], include_rating=False)
        self.assertEqual(matrix.shape, (1, len(local_feature_names(include_rating=False))))
        self.assertEqual(matrix[0, 0], 100.0)
        self.assertEqual(matrix[0, 3], 20.0)

    def test_best_bypasses_model_and_other_rows_keep_order(self) -> None:
        best = local_record()
        best["local_before"]["best_uci"] = best["uci"]
        not_best = local_record()
        predicted = predict_local_with_best(
            DummyModel(), [best, not_best], include_rating=False
        )
        self.assertEqual(predicted, ["best", "good"])

    def test_unweighted_fit_uses_unit_sample_weights(self) -> None:
        model = LogisticRegression(max_iter=100)
        matrix = np.asarray([[0.0], [0.1], [1.0], [1.1]])
        target = np.asarray(["good", "good", "miss", "miss"])
        resolved = fit_local_model(model, matrix, target, weight_mode="none")
        self.assertIsNone(resolved)
        self.assertEqual(model.predict(matrix).shape, (4,))

    def test_raked_sample_weights_fit_a_logistic_pipeline(self) -> None:
        model = make_pipeline(StandardScaler(), LogisticRegression(max_iter=100))
        matrix = np.asarray([[0.0], [0.1], [0.2], [0.3], [1.0], [1.1]])
        target = np.asarray(["good", "good", "good", "good", "miss", "miss"])
        resolved = fit_local_model(
            model,
            matrix,
            target,
            weight_mode="soft_balanced",
            row_weights=[1.0, 1.0, 1.0, 1.0, 2.0, 2.0],
        )
        self.assertIsInstance(resolved, dict)
        self.assertEqual(model.predict(matrix).shape, (6,))


if __name__ == "__main__":
    unittest.main()
