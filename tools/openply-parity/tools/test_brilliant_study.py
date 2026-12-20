import unittest

import brilliant_study as study


def checks(**overrides):
    offer = dict(net=2, preexisting=False, direct=True, repeated=False, offset=False, clearance=False)
    return dict(dict(sacrifice=True, near_best=True, safe=True, precedence=False, alternative_wins=False,
                     first=True, tied_best=True, mate=True, alternative=dict(kind="cp", value=40),
                     material=2, refuted=False, gain=-2, fallback="best", offer=offer), **overrides)


class BrilliantStudyTests(unittest.TestCase):
    def test_overlap_is_counted_once_and_extras_separately(self):
        rows = {1: dict(expected="brilliant", predicted="best",
                        checks=checks(sacrifice=False, alternative_wins=True)),
                2: dict(expected="good", predicted="brilliant", checks=checks())}
        result = study.attribution(rows)
        self.assertEqual(result["missed"], {"sacrifice+alternative": 1})
        self.assertEqual(result["extra"], {"good": 1})
        self.assertEqual(study.classify(rows[1]["checks"], alternative="no_limit"), "best")

    def test_mating_line_needs_both_scores_a_qualifying_move_and_an_offer(self):
        base = checks(alternative_wins=True, alternative=dict(kind="mate", value=6))
        self.assertEqual(study.classify(base), "best")
        self.assertEqual(study.classify(base, alternative="mate_pair"), "brilliant")
        for changed in [dict(alternative=None), dict(alternative=dict(kind="cp", value=7000)),
                        dict(mate=False), dict(tied_best=False), dict(sacrifice=False), dict(near_best=False),
                        dict(safe=False), dict(precedence=True)]:
            self.assertEqual(study.classify(dict(base, **changed), alternative="mate_pair"), "best")

    def test_direct_clearance_still_checks_the_other_move_and_history(self):
        c = checks(sacrifice=False, material=0)
        c["offer"].update(offset=True, clearance=True)
        self.assertEqual(study.classify(c, sacrifice="clearance"), "brilliant")
        self.assertEqual(study.classify(dict(c, alternative_wins=True), sacrifice="clearance"), "best")
        c["offer"]["clearance"] = False
        self.assertEqual(study.classify(c, sacrifice="clearance"), "best")
        self.assertEqual(study.classify(c, sacrifice="direct_offset"), "brilliant")
        c["offer"]["preexisting"] = True
        self.assertEqual(study.classify(dict(c, first=False), sacrifice="direct_offset"), "best")

    def test_fallback_is_the_actual_remaining_grade(self):
        rows = {("a", 19): dict(expected="inaccuracy", predicted="brilliant", rating=1000,
                                checks=checks(alternative=dict(kind="cp", value=500), fallback="inaccuracy"))}
        result = study.replay(rows, alt="limit_500")
        self.assertEqual(result["matched"], 1)
        self.assertTrue(result["gates"]["inaccuracy_f1"])
        self.assertEqual(result["transitions"]["brilliant->inaccuracy"]["total"], 1)

    def test_freeze_changes_only_the_alternative_check(self):
        labels = {("game", i): dict(expected="brilliant", predicted="best", rating=1200,
                                    checks=checks(sacrifice=real, alternative_wins=True,
                                                  alternative=dict(kind="mate", value=4)))
                  for i, real in enumerate((True, False), 1)}
        final = study.frozen(labels)
        self.assertEqual(list(final), ["mate_pair"])
        self.assertEqual([r["ply"] for r in final["mate_pair"]["changes"]], [1])
