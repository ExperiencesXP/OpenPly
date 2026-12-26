import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import rule_trials as trials


def row(case, ply, expected, predicted, rating=1500):
    return dict(case=case, ply=ply, rating=rating, expected=expected, predicted=predicted)


class RuleTrialTests(unittest.TestCase):
    def test_a_rule_needs_a_strict_gain_and_no_big_loss(self):
        self.assertEqual(trials.verdict({"great": 0.1, "best": -0.5}, ["great"]), [])
        self.assertEqual(trials.verdict({"great": 0.0}, ["great"]), ["great +0.000"])
        self.assertEqual(trials.verdict({"great": 1, "best": -0.51}, ["great"]), ["best -0.510"])
        self.assertEqual(trials.verdict({}, ["miss"]), ["miss +0.000"])

    def test_f1_counts_misses_and_extra_calls(self):
        scores = trials.f1([("great", "great"), ("great", "best"), ("best", "best"), ("good", "best")])
        self.assertAlmostEqual(scores["great"], 200 / 3)
        self.assertAlmostEqual(scores["best"], 50)
        self.assertEqual(scores["good"], 0)

    def test_moves_are_paired_and_must_agree_on_the_label(self):
        before = [row("a", 1, "best", "great"), row("a", 2, "good", "good")]
        after = [row("a", 2, "good", "good"), row("a", 1, "best", "best")]
        rows = trials.pair(before, after)
        self.assertEqual(rows[0], ("a", 1, 1500, "best", "great", "best"))
        self.assertGreater(trials.gains(rows)["best"], 0)
        with self.assertRaises(ValueError):
            trials.pair(before, after[:1])
        with self.assertRaises(ValueError):
            trials.pair(before, [after[0], row("a", 1, "miss", "best")])

    def test_the_interval_repeats_and_holds_the_gain(self):
        rows = [(str(g), 1, 1500, "best", "great" if g % 3 else "best", "best") for g in range(30)]
        low, high = trials.interval(rows, ["best"], draws=200)["best"]
        self.assertEqual((low, high), trials.interval(rows, ["best"], draws=200)["best"])
        self.assertTrue(0 < low <= trials.gains(rows)["best"] <= high)

    def test_benchmark_moves_cannot_be_listed(self):
        with tempfile.TemporaryDirectory() as work:
            file = Path(work) / "rows.json"
            file.write_text(json.dumps([row("obf-heldout-1", 1, "best", "best")]), encoding="utf-8")
            command = ["rule_trials.py", "diff", str(file), str(file), "--target", "best", "--show", "1"]
            with mock.patch.object(sys, "argv", command), self.assertRaises(SystemExit) as stop:
                with contextlib.redirect_stdout(io.StringIO()):
                    trials.main()
            self.assertIn("totals only", str(stop.exception))


if __name__ == "__main__":
    unittest.main()
