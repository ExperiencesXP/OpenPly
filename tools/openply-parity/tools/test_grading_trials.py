import unittest

import grading_trials as trials
from grading_validation import collateral


class GradingTrialTests(unittest.TestCase):
    def test_isolated_changes_include_the_class_that_gains_calls(self):
        rows = [dict(expected="excellent", baseline="mistake", shared="excellent",
                     threat="mistake", damage="mistake"),
                dict.fromkeys(("expected", "baseline", "shared", "threat", "damage"), "mistake")]
        report = trials.compare(rows)
        self.assertEqual(report["shared"]["f1"], {"mistake": [2/3, 1], "excellent": [0, 1]})
        self.assertEqual(report["shared"]["changed"], 1)
        self.assertEqual(report["threat"]["f1"]["brilliant"], [None, None])

    def test_collateral_only_charges_possible_lost_hits(self):
        rows = [dict(expected="brilliant", baseline="excellent", threat="brilliant"),
                dict(expected="unknown", baseline="excellent", threat="brilliant"),
                dict(expected="unknown", baseline="excellent", threat="excellent")]
        self.assertEqual(collateral(rows)["excellent"],
                         dict(calls=3, possible_hits_lost=1, max_f1_drop=2 / 3))

    def test_reference_loss_uses_mover_perspective_and_no_second_conversion(self):
        curve = [(0, 0), (100, .2)]
        self.assertAlmostEqual(trials.loss(dict(best=50, after=-25), curve), .15)
        self.assertEqual(trials.loss(dict(best=-50, after=-25), curve), 0)
        self.assertIsNone(trials.loss(dict(best=50, after=None), curve))

    def test_a_material_override_is_separate_from_a_score_crossing(self):
        row = dict(expected="inaccuracy", predicted="mistake", checks={},
                   facts=dict(loss=.10, mate_change=None))
        self.assertEqual(trials.cause(row, {}, .08, 0), "fact")
        row["facts"]["loss"] = .11
        self.assertEqual(trials.cause(row, {}, .08, 0), "engine")
        self.assertEqual(trials.cause(row, {}, .11, 0), "threshold")

    def test_offer_veto_precedes_a_difference_in_first_choice(self):
        row = dict(expected="brilliant", predicted="excellent", facts=dict(first=False),
                   checks=dict(sacrifice=False))
        self.assertEqual(trials.cause(row, dict(best_played=True), .0, .0), "fact")
        row["checks"]["sacrifice"] = True
        self.assertEqual(trials.cause(row, dict(best_played=True), .0, .0), "engine")
