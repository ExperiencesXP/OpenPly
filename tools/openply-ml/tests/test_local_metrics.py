"""Tests for corpus raking and paired game-clustered validation metrics."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.local_metrics import (  # noqa: E402
    paired_cluster_bootstrap,
    rake_weights,
    weighted_classification_metrics,
)


def row(label: str, game_id: str, time_class: str = "blitz") -> dict:
    return {
        "chesscom_class": label,
        "game_id": game_id,
        "time_class": time_class,
        "mover_elo": 2800,
        "chesscom": {"is_capture": "0", "is_check": "0"},
    }


class LocalMetricTests(unittest.TestCase):
    def test_weighted_metrics_keep_raw_count_and_weighted_confusion(self) -> None:
        result = weighted_classification_metrics(
            ["good", "good", "mistake"],
            ["good", "mistake", "mistake"],
            ["good", "mistake"],
            [2.0, 1.0, 1.0],
        )
        self.assertEqual(result["rows"], 3)
        self.assertAlmostEqual(result["agreement"], 0.75)
        self.assertAlmostEqual(result["per_class"]["good"]["recall"], 2.0 / 3.0)
        self.assertAlmostEqual(result["per_class"]["good"]["precision"], 1.0)
        self.assertAlmostEqual(result["confusion_matrix"][0][1], 1.0)

    def test_raking_matches_target_label_and_time_marginals(self) -> None:
        rows = [
            row("good", "a", "blitz"),
            row("good", "b", "blitz"),
            row("good", "c", "rapid"),
            row("good", "d", "rapid"),
            row("mistake", "e", "blitz"),
            row("mistake", "f", "blitz"),
            row("mistake", "g", "rapid"),
            row("mistake", "h", "rapid"),
        ]
        result = rake_weights(
            rows,
            {
                "labels": {"good": 3, "mistake": 1},
                "time_classes": {"blitz": 1, "rapid": 3},
            },
            dimensions=("labels", "time_classes"),
        )
        weights = result["weights"]
        self.assertAlmostEqual(sum(weights) / len(weights), 1.0)
        self.assertGreater(result["effective_sample_size"], 0.0)
        self.assertLess(result["max_absolute_marginal_error"], 1e-8)
        good_share = sum(weight for weight, item in zip(weights, rows) if item["chesscom_class"] == "good") / sum(weights)
        rapid_share = sum(weight for weight, item in zip(weights, rows) if item["time_class"] == "rapid") / sum(weights)
        self.assertAlmostEqual(good_share, 0.75)
        self.assertAlmostEqual(rapid_share, 0.75)

    def test_raking_fails_when_a_target_stratum_has_no_held_out_rows(self) -> None:
        with self.assertRaisesRegex(ValueError, "no rows"):
            rake_weights(
                [row("good", "a")],
                {"labels": {"good": 1, "mistake": 1}},
                dimensions=("labels",),
            )

    def test_paired_game_bootstrap_is_reproducible(self) -> None:
        rows = [row("good", "a"), row("good", "a"), row("mistake", "b"), row("mistake", "b")]
        expected = ["good", "good", "mistake", "mistake"]
        candidate = ["good", "good", "mistake", "mistake"]
        baseline = ["good", "mistake", "mistake", "good"]
        first = paired_cluster_bootstrap(
            rows, expected, candidate, baseline, repetitions=50, seed=19
        )
        second = paired_cluster_bootstrap(
            rows, expected, candidate, baseline, repetitions=50, seed=19
        )
        self.assertEqual(first, second)
        self.assertEqual(first["games"], 2)
        self.assertGreaterEqual(first["agreement_delta_95ci"][0], -1.0)
        self.assertLessEqual(first["agreement_delta_95ci"][1], 1.0)


if __name__ == "__main__":
    unittest.main()
