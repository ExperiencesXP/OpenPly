"""Tests for whole-table classification metrics."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.metrics import classification_metrics  # noqa: E402


class MetricTests(unittest.TestCase):
    def test_agreement_recall_precision_and_confusion(self) -> None:
        expected = ["best", "best", "good", "good", "mistake", "blunder"]
        predicted = ["best", "good", "good", "mistake", "mistake", "mistake"]
        classes = ["best", "good", "mistake", "blunder"]

        result = classification_metrics(expected, predicted, classes)

        self.assertEqual(result["rows"], 6)
        self.assertEqual(result["correct"], 3)
        self.assertAlmostEqual(result["agreement"], 0.5)
        self.assertAlmostEqual(result["per_class"]["best"]["recall"], 0.5)
        self.assertAlmostEqual(result["per_class"]["best"]["precision"], 1.0)
        self.assertAlmostEqual(result["per_class"]["good"]["recall"], 0.5)
        self.assertAlmostEqual(result["per_class"]["good"]["precision"], 0.5)
        self.assertAlmostEqual(result["per_class"]["mistake"]["precision"], 1.0 / 3.0)
        self.assertEqual(result["per_class"]["blunder"]["recall"], 0.0)
        self.assertEqual(result["confusion_matrix"][3][2], 1)
        expected_balanced = (0.5 + 0.5 + 1.0 + 0.0) / 4.0
        self.assertAlmostEqual(result["balanced_recall"], expected_balanced)

    def test_empty_input_is_rejected(self) -> None:
        with self.assertRaises(ValueError):
            classification_metrics([], [], ["best"])


if __name__ == "__main__":
    unittest.main()
