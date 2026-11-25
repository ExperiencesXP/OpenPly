"""Tests for compact HistGradientBoosting export and its Python reference runtime."""

from __future__ import annotations

import math
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.export import (  # noqa: E402
    export_histogram_model,
    export_logistic_model,
    predict_exported,
)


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

    def test_learned_best_class_is_not_duplicated(self) -> None:
        model = manual_model()
        model["classes"] = ["best", "good"]
        model["baseline_prediction"] = [0.0, 0.25]
        model["trees"] = [[{"nodes": [[1, 0, 0.0, 0, 0, 0, 0.0]]}, {"nodes": [[1, 0, 0.0, 0, 0, 0, 0.0]]}]]
        learned = predict_exported(model, [0.0])
        deterministic = predict_exported(model, [math.nan], played_is_best=True)
        self.assertEqual(learned["label"], "good")
        self.assertEqual(len(learned["probabilities"]), 2)
        self.assertEqual(deterministic, {"label": "best", "probabilities": [1.0, 0.0]})

    def test_infinite_hgb_threshold_becomes_a_branch_preserving_finite_float(self) -> None:
        dtype = [
            ("is_leaf", "u1"),
            ("feature_idx", "i4"),
            ("num_threshold", "f8"),
            ("missing_go_to_left", "u1"),
            ("left", "i4"),
            ("right", "i4"),
            ("value", "f8"),
        ]
        nodes = np.zeros(3, dtype=dtype)
        nodes[0]["num_threshold"] = math.inf
        nodes[0]["left"] = 1
        nodes[0]["right"] = 2
        nodes[1]["is_leaf"] = 1
        nodes[1]["value"] = 0.25
        nodes[2]["is_leaf"] = 1
        nodes[2]["value"] = -0.75
        predictor = SimpleNamespace(nodes=nodes)
        leaf_nodes = np.zeros(1, dtype=dtype)
        leaf_nodes[0]["is_leaf"] = 1
        leaf_nodes[0]["value"] = 0.125
        model = SimpleNamespace(
            _is_fitted=lambda: True,
            _predictors=[[SimpleNamespace(nodes=nodes), SimpleNamespace(nodes=leaf_nodes)]],
            _baseline_prediction=np.zeros((1, 2)),
            classes_=np.asarray(["best", "good"]),
        )
        exported = export_histogram_model(model, ["x"], {})
        self.assertEqual(exported["trees"][0][0]["nodes"][0][2], sys.float_info.max)
        self.assertTrue(math.isfinite(exported["trees"][0][0]["nodes"][0][2]))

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

    def test_exported_logistic_pipeline_matches_impute_scale_and_softmax(self) -> None:
        from sklearn.impute import SimpleImputer
        from sklearn.linear_model import LogisticRegression
        from sklearn.pipeline import make_pipeline
        from sklearn.preprocessing import StandardScaler

        rng = np.random.default_rng(91)
        x = rng.normal(size=(90, 4))
        x[::7, 1] = math.nan
        y = np.where(x[:, 0] + np.nan_to_num(x[:, 1]) > 0.6, "best", np.where(x[:, 0] < -0.4, "blunder", "excellent"))
        model = make_pipeline(
            SimpleImputer(strategy="median", add_indicator=True),
            StandardScaler(),
            LogisticRegression(max_iter=1000, random_state=19),
        ).fit(x, y)
        exported = export_logistic_model(model, ["a", "b", "c", "d"], {"test": True})
        probes = np.array([
            [-2.0, 0.0, 0.0, 0.0],
            [0.0, math.nan, 0.0, 0.0],
            [2.0, 2.0, 0.0, 0.0],
            [math.nan, 0.0, 0.0, 0.0],
            [0.5, math.nan, 1.0, -1.0],
        ])
        expected = model.predict_proba(probes)
        self.assertEqual(exported["format"], "openply-logistic-regression-v1")
        self.assertEqual(exported["missing_indicator_features"], [1])
        for index, vector in enumerate(probes):
            actual = predict_exported(exported, vector.tolist())
            self.assertEqual(actual["label"], str(model.classes_[expected[index].argmax()]))
            np.testing.assert_allclose(actual["probabilities"], expected[index], rtol=1e-12, atol=1e-12)


if __name__ == "__main__":
    unittest.main()
