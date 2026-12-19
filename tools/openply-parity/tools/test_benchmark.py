import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import benchmark


class ReportTests(unittest.TestCase):
    def test_false_positives_and_missing_support(self):
        rows = [{"expected": a, "predicted": b} for a, b in
                [("great", "great"), ("best", "great"), ("best", "forced"), ("good", "good")]]
        result = benchmark.metrics(rows)
        self.assertEqual(result["matched"], 2)
        self.assertEqual(result["confusion"]["best"]["forced"], 1)
        self.assertEqual(result["classes"]["great"], {
            "support": 1, "called": 2, "precision": .5, "recall": 1,
            "f1": 2 / 3, "overcalls_per_1000": 250,
        })
        self.assertIsNone(result["classes"]["best"]["precision"])
        self.assertIsNone(result["classes"]["miss"]["f1"])
        self.assertEqual(result["classes"]["best"]["f1"], 0)

    def test_frozen_replay_is_byte_identical(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            cmd = [sys.executable, benchmark.__file__, "--out", tmp]

            def generate():
                subprocess.run(cmd, check=True)
                return (out / "report.json").read_bytes(), (out / "report.md").read_bytes()

            first = generate()
            self.assertEqual(first, generate())
            report = json.loads(first[0])
            self.assertEqual(report["graded"], 263)
            self.assertEqual(report["game_replay"]["total"], 62)
            self.assertEqual(report["classifier_only"]["total"], 94)
            self.assertEqual(len(report["positions"]), 157)
            self.assertTrue(all(c["support"] for c in report["combined"]["classes"].values()))
            for row in report["positions"]:
                if row["ply"]:
                    self.assertIn(row["fen"], first[1].decode())
                else:
                    self.assertIsNone(row["fen"])
