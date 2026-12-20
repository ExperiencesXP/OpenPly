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
