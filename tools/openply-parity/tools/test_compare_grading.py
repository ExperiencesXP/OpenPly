import unittest

import compare_grading as grading


def rows(labels):
    return {("game", i): {"expected": expected, "predicted": predicted, "rating": rating}
            for i, (expected, predicted, rating) in enumerate(labels, 1)}


class ComparisonTests(unittest.TestCase):
    def test_best_gains_cannot_hide_regressions_or_wrong_to_wrong_moves(self):
        before = rows([("blunder", "blunder", 1700), ("inaccuracy", "inaccuracy", 800),
                       ("mistake", "inaccuracy", None), ("miss", "miss", 2500)] +
                      [("best", "excellent", 2300)] * 4)
        after = rows([("blunder", "mistake", 1700), ("inaccuracy", "good", 800),
                      ("mistake", "best", None), ("miss", "blunder", 2500)] +
                     [("best", "best", 2300)] * 4)
        samples = grading.samples(before, after)
        all_moves = samples["all"]
        self.assertEqual(all_moves["matched"], 4)
        self.assertEqual(all_moves["gates"], {"blunder_recall": False, "miss_recall": False,
                                               "inaccuracy_f1": False})
        self.assertEqual(all_moves["transitions"]["inaccuracy->best"],
                         {"total": 1, "by_reference": {"mistake": 1}})
        self.assertEqual(samples["below_2300"]["total"], 2)
        self.assertEqual(samples["below_1500"]["total"], 1)
        self.assertIsNone(samples["below_2300"]["gates"]["miss_recall"])

    def test_refuse_different_data(self):
        base = rows([("good", "good", 900)])
        for changed in [[], [("good", "good", None)], [("best", "good", 900)]]:
            with self.assertRaises(ValueError):
                grading.compare(base, rows(changed))
