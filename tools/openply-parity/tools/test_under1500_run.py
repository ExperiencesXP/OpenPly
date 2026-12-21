import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import chess

import under1500 as data
import under1500_run as runner


class RunTests(unittest.TestCase):
    def test_resume_only_complete_matching_evidence(self):
        game = dict(id="sample", initial_fen=chess.STARTING_FEN, moves=[])
        position = dict(fen=chess.STARTING_FEN, depth=18, lines=[{}, {}, {}])
        evals = dict(game_id="sample", profile=runner.PROFILE.copy(), positions=[position])
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "checkpoint.json"
            path.write_bytes(runner.encode(dict(sha256=data.sha(runner.encode(evals)), evals=evals)))
            self.assertEqual(runner.evaluate(None, game, path), evals)
            path.write_bytes(runner.encode(dict(sha256="corrupt", evals=evals)))
            with self.assertRaisesRegex(ValueError, "damaged"):
                runner.evaluate(None, game, path)
        for changes in (dict(depth=17), dict(lines=[{}]), dict(fen="other")):
            with self.assertRaises(ValueError):
                runner.verify(game, dict(evals, positions=[{**position, **changes}]))
        for changes in (dict(game_id="other"), dict(profile={}), dict(positions=[])):
            with self.assertRaises(ValueError):
                runner.verify(game, {**evals, **changes})

    @patch.object(runner.grading, "predict")
    def test_only_complete_development_can_pass_gates(self, predict):
        reviews = [data.Review("complete", "dev", "1", (700, 800), ["e2e4"], "", {1: "blunder"}),
                   data.Review("partial", "dev", "2", (900, 850), ["d2d4"], "", {1: "miss"}),
                   data.Review("complete", "test", "3", (700, 750), ["c2c4"], "", {1: "best"})]
        games = {r.name: {} for r in reviews}
        cases = runner.split_cases(reviews, games, games)
        rows = {(r.name, 1): dict(expected=r.labels[1], predicted=r.labels[1], rating=r.ratings[0])
                for r in reviews[:2]}

        def development_only(root, settings):
            self.assertEqual({p.name for p in root.iterdir()}, {r.name for r in reviews[:2]})
            return rows

        predict.side_effect = development_only
        with tempfile.TemporaryDirectory() as work, patch("builtins.print"):
            path = Path(work) / runner.OUTPUT
            runner.export(path, cases, {})
            with zipfile.ZipFile(path) as archive:
                metadata = json.loads(archive.read("metadata.json"))
                for name, digest in metadata["sha256"].items():
                    self.assertEqual(data.sha(archive.read(name)), digest)
                test = json.loads(archive.read("test-evals.json"))["cases"]
                self.assertEqual([r["name"] for r in test], [reviews[-1].name])
                self.assertNotIn("labels", test[0])
                report = json.loads(archive.read("development.json"))
        self.assertEqual(predict.call_count, 9)
        self.assertIsNone(report["full_refit"]["complete"]["gates"]["miss_recall"])
        self.assertEqual(report["full_refit"]["partial"]["classes"]["miss"]["matched"], 1)
        self.assertNotIn("gates", report["full_refit"]["partial"])
        self.assertNotIn("f1", report["full_refit"]["partial"]["classes"]["miss"])
        rows.pop((reviews[1].name, 1))
        with self.assertRaisesRegex(ValueError, "missing"):
            runner.score_development(cases["dev"])

    def test_independent_changes_precede_combinations(self):
        trials = runner.grading.settings_by_trial()
        baseline = trials["grading-14"]
        for key in list(trials)[1:6]:
            delta = {k for k in baseline if baseline[k] != trials[key][k]}
            self.assertEqual(delta, {key})
        self.assertEqual(trials["full_refit"], runner.grading.DRAFT)
