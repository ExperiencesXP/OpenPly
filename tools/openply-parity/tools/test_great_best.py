import gzip
import json
import unittest

from great_best import SPEC, replay, summarize


class GreatBestTests(unittest.TestCase):
    def test_paired_changes_and_negative_controls(self):
        # Both fixes and counterexamples from the smaller development split.
        with gzip.open(SPEC / "obf-dev-subset-games.json.gz") as source:
            cases = {c["name"]: c for c in json.load(source)["cases"]}
        examples = {"obf-dev-267": 39, "obf-dev-168": 39,
                    "obf-dev-034": 13, "obf-dev-134": 43}
        rows = replay([cases[name] for name in examples])
        selected = [r for r in rows if int(r["ply"]) == examples[r["game"]]]
        self.assertEqual(len(selected), 4)
        for rule in ("save", "conversion"):
            result = summarize(selected, rule)
            self.assertEqual((result["changed"], result["fixed"], result["broken"]), (2, 1, 1))
        by_game = {r["game"]: r for r in selected}
        self.assertEqual(by_game["obf-dev-267"]["save"], "great")
        self.assertEqual(by_game["obf-dev-034"]["conversion"], "best")
        self.assertEqual(summarize(selected, "both")["matched"], 2)

    def test_confusions_exclude_moves_with_other_reference_classes(self):
        rows = [{"reference": label, "baseline": "best", "save": "great"}
                for label in ("great", "best", "excellent")]
        result = summarize(rows, "save")
        self.assertEqual((result["great_as_best"], result["best_as_great"]), (0, 1))
        self.assertEqual((result["fixed"], result["broken"], result["changed"]), (1, 1, 3))
