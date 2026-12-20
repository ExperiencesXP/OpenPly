import copy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import under1500 as data
import under1500_replay as replay


class ReturnedRunTests(unittest.TestCase):
    def test_refuse_unpinned_or_unexpected_files(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "returned.zip"
            with zipfile.ZipFile(path, "w") as archive:
                archive.writestr("other.json", "{}")
            with self.assertRaisesRegex(ValueError, "members"):
                replay.read_archive(path)

    def test_match_game_content_and_development_labels_without_opening_test(self):
        reviews = [data.Review("complete", "dev", "1", (700, 800), ["e2e4"], "", {1: "best"}),
                   data.Review("complete", "test", "2", (900, 850), ["d2d4"], "", {1: "good"})]
        games = {r.name: dict(id=r.game_id) for r in reviews}
        meta = dict(splits={r.split: [r.name] for r in reviews})
        cases = {r.split: [dict(name=r.name, game=games[r.name], panel=r.panel, evals={})]
                 for r in reviews}
        cases["dev"][0]["labels"] = {"1": "best"}
        with patch.object(replay.runner, "verify") as verify:
            replay.validate_cases(meta, cases, reviews, games)
            self.assertEqual(verify.call_count, 2)
            self.assertNotIn("labels", cases["test"][0])
            for split, change in (("dev", dict(labels={"1": "good"})), ("test", dict(labels={})),
                                  ("dev", dict(game=games[reviews[1].name])), ("test", dict(panel="partial"))):
                bad = copy.deepcopy(cases)
                bad[split][0].update(change)
                with self.assertRaises(ValueError):
                    replay.validate_cases(meta, bad, reviews, games)
            with self.assertRaises(ValueError):
                replay.validate_cases(meta, cases, list(reviews[:1]), games)

    def test_only_the_frozen_pair_can_run_on_the_exact_test_split(self):
        self.assertEqual(list(replay.FINAL), ["grading-14", "good_045"])
        self.assertEqual(replay.FINAL["good_045"], {
            **replay.grading.BASELINE, "good_max_ep": .045, "brilliant_max_loss_ep": .05,
        })
        dev = data.Review("complete", "dev", "1", (700, 800), ["e2e4"], "", {1: "best"})
        test = data.Review("complete", "test", "2", (900, 850), ["d2d4"], "", {1: "good"})
        source = [dev, test]
        reserved = {"name": test.name}
        joined = replay.test_cases([reserved], source)
        self.assertEqual(joined, [{"name": test.name, "labels": test.labels}])
        self.assertNotIn("labels", reserved)
        for group in ([], [reserved, reserved], [{"name": dev.name}]):
            with self.assertRaisesRegex(ValueError, "reserved"):
                replay.test_cases(group, source)

    @patch.object(replay.grading, "predict")
    def test_trace_keeps_partial_changes_out_of_the_gate_counts(self, predict):
        cases = [dict(name=p, panel=p, labels={1: "inaccuracy"}, game={}, evals={})
                 for p in ("complete", "partial")]
        predict.side_effect = [
            {(c["name"], 1): dict(expected="inaccuracy", predicted=grade, rating=780)
             for c in cases} for grade in ("good", "inaccuracy")
        ]
        with patch("builtins.print"):
            results = replay.runner.score_panels(cases, replay.FINAL, trace=True)
        self.assertEqual(predict.call_count, 2)
        r = results["good_045"]
        self.assertEqual(r["complete"]["total"], 1)
        self.assertEqual(r["partial"]["marked"], 1)
        self.assertEqual([x["panel"] for x in r["changed_plies"]], ["complete", "partial"])
        self.assertTrue(all(x["before"] == "good" and x["after"] == "inaccuracy"
                            for x in r["changed_plies"]))
