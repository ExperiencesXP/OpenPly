"""Tests for compact HistGradientBoosting export and its Python reference runtime."""

from __future__ import annotations

import math
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.export import export_histogram_model, predict_exported  # noqa: E402


def manual_model() -> dict:
    # Node layout: leaf flag, feature, threshold, missing-left, left, right, value.
    tree = {
        "nodes": [
            [0, 0, 1.5, 1, 1, 2, 0.0],
            [1, 0, 0.0, 0, 0, 0, 0.25],
            [1, 0, 0.0, 0, 0, 0, -0.75],
        ]
    }
    leaf = {"nodes": [[1, 0, 0.0, 0, 0, 0, 0.125]]}
    return {
        "format": "openply-hist-gradient-boosting-v1",
        "feature_names": ["x"],
        "classes": ["excellent", "good"],
        "baseline_prediction": [0.0, 0.0],
        "trees": [[tree, leaf]],
        "provenance": {"training_seed": 20261125},
    }


class ExportTests(unittest.TestCase):
    def test_threshold_ties_go_left_and_missing_uses_learned_branch(self) -> None:
        model = manual_model()
        tied = predict_exported(model, [1.5])
        right = predict_exported(model, [2.0])
        missing = predict_exported(model, [math.nan])

        self.assertEqual(tied, missing)
        self.assertEqual(tied["label"], "excellent")
        self.assertEqual(right["label"], "good")
        expected_tie = math.exp(0.25) / (math.exp(0.25) + math.exp(0.125))
        expected_right = math.exp(-0.75) / (math.exp(-0.75) + math.exp(0.125))
        self.assertAlmostEqual(tied["probabilities"][1], expected_tie)
        self.assertAlmostEqual(right["probabilities"][1], expected_right)

    def test_best_bypasses_the_learned_trees(self) -> None:
        prediction = predict_exported(manual_model(), [math.nan], played_is_best=True)
        self.assertEqual(prediction["label"], "best")
        self.assertEqual(prediction["probabilities"], [1.0, 0.0, 0.0])

    def test_exported_sklearn_model_matches_predict_proba_with_nan(self) -> None:
        from sklearn.ensemble import HistGradientBoostingClassifier

        rng = np.random.default_rng(73)
        x = rng.normal(size=(90, 4))
        y = np.where(
            x[:, 0] + x[:, 1] > 0.6,
            "good",
            np.where(x[:, 0] < -0.4, "blunder", "excellent"),
        )
        model = HistGradientBoostingClassifier(
            max_iter=3,
            max_leaf_nodes=4,
            early_stopping=False,
            random_state=19,
        ).fit(x, y)
        exported = export_histogram_model(model, ["a", "b", "c", "d"], {"test": True})
        probes = np.array(
            [
                [-2.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 0.0],
                [2.0, 2.0, 0.0, 0.0],
                [math.nan, 0.0, 0.0, 0.0],
                [0.5, math.nan, 1.0, -1.0],
            ]
        )

        expected = model.predict_proba(probes)
        for index, vector in enumerate(probes):
            actual = predict_exported(exported, vector.tolist())["probabilities"][1:]
            np.testing.assert_allclose(actual, expected[index], rtol=1e-12, atol=1e-12)


if __name__ == "__main__":
    unittest.main()
