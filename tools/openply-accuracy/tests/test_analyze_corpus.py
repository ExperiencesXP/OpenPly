import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from analyze_corpus import analyze_corpus, observations_from_game
from fit_continuous import AffineModel, move_accuracy, parse_score


def line(uci, cp=None, mate=None):
    score = {"kind": "mate" if mate is not None else "cp", "value": mate if mate is not None else cp}
    return {"uci": uci, "score": score, "pv": [uci], "depth": 18, "nodes": 1000}


def position(fen, lines):
    return {"fen": fen, "depth": 18 if lines else 0, "lines": lines}


class AnalyzeCorpusTests(unittest.TestCase):
    def test_local_eval_pov_forced_exclusion_and_terminal_mate(self):
        game = {
            "id": "chesscom:g1",
            "external_id": "g1",
            "white": {"rating": 450},
            "black": {"rating": 550},
            "time_control": {"speed": "rapid"},
            "moves": [
                {"ply": 1, "uci": "f2f3", "san": "f3"},
                {"ply": 2, "uci": "e7e5", "san": "e5"},
                {"ply": 3, "uci": "g2g4", "san": "g4"},
                {"ply": 4, "uci": "d8h4", "san": "Qh4#"},
            ],
        }
        evals = {"positions": [
            position("start w", [line("f2f3", 0), line("g2g4", -20)]),
            position("after-f3 b", [line("e7e5", 0)]),  # one legal move: forced
            position("after-e5 w", [line("f2f4", 50), line("g2g4", 0)]),
            position("after-g4 b", [line("d8h4", mate=1), line("e5e4", 0)]),
            position("mate w", []),
        ]}

        observations = observations_from_game(game, {"white": 80.0, "black": 70.0}, evals)

        self.assertEqual(len(observations), 2)
        white, black = observations
        perfect = 103.1668 - 3.1669
        white_loss = move_accuracy(parse_score("50", ""), parse_score("", "-1"), "white")
        self.assertAlmostEqual(white.mean_move_accuracy, (perfect + white_loss) / 2)
        self.assertAlmostEqual(black.mean_move_accuracy, perfect)
        self.assertEqual(white.actual, 80.0)
        self.assertEqual(black.actual, 70.0)
        self.assertEqual(white.rating, 450)
        self.assertEqual(black.rating, 550)
        self.assertEqual(white.time_class, "rapid")

    def test_tiny_corpus_reports_bootstrap_intervals_and_guards_partial_data(self):
        model = AffineModel(intercept=-111.846, slope=2.1119)
        model_report = {"baseline": {"model": {
            "intercept": model.intercept,
            "slope": model.slope,
            "rating_per_100": 0.0,
            "rating_center": 2800.0,
        }}}
        with tempfile.TemporaryDirectory() as temporary:
            corpus = Path(temporary)
            for game_number, time_class in ((1, "rapid"), (2, "blitz")):
                directory = corpus / f"g{game_number}"
                directory.mkdir()
                game = {
                    "id": f"chesscom:g{game_number}",
                    "external_id": f"g{game_number}",
                    "white": {"rating": 450},
                    "black": {"rating": 550},
                    "time_control": {"speed": time_class},
                    "moves": [
                        {"ply": 1, "uci": "e2e4", "san": "e4"},
                        {"ply": 2, "uci": "e7e5", "san": "e5"},
                    ],
                }
                evals = {"positions": [
                    position("start w", [line("e2e4", 0), line("d2d4", -10)]),
                    position("after-e4 b", [line("e7e5", 0), line("c7c5", -10)]),
                    position("after-e5 w", [line("g1f3", 0), line("b1c3", -10)]),
                ]}
                (directory / "game.json").write_text(json.dumps(game), encoding="utf-8")
                (directory / "evals.json").write_text(json.dumps(evals), encoding="utf-8")
                (directory / "accuracy.json").write_text(json.dumps({
                    "white": 75.0 + game_number * 5,
                    "black": 65.0 + game_number * 5,
                }), encoding="utf-8")

            report = analyze_corpus(corpus, model_report, bootstrap_samples=20, seed=7)

            self.assertFalse(report["partial"])
            self.assertEqual(report["corpus_games"], 2)
            self.assertEqual(report["evaluated_games"], 2)
            self.assertEqual(report["sides"], 4)
            self.assertEqual(len(report["per_side"]), 4)
            self.assertEqual(report["residuals"]["rating_bands"]["100-499"]["n_sides"], 2)
            self.assertEqual(report["residuals"]["rating_bands"]["500-799"]["n_games"], 2)
            self.assertEqual(report["residuals"]["time_classes"]["rapid"]["n_sides"], 2)
            interval = report["residuals"]["overall"]["mean_residual_ci95"]
            self.assertLessEqual(interval[0], report["residuals"]["overall"]["mean_residual"])
            self.assertGreaterEqual(interval[1], report["residuals"]["overall"]["mean_residual"])

            (corpus / "g2" / "evals.json").unlink()
            with self.assertRaisesRegex(ValueError, "missing evals.json"):
                analyze_corpus(corpus, model_report, bootstrap_samples=0)
            partial = analyze_corpus(corpus, model_report, bootstrap_samples=0, allow_partial=True)
            self.assertTrue(partial["partial"])
            self.assertEqual(partial["evaluated_games"], 1)
            self.assertEqual(partial["sides"], 2)
            self.assertEqual(partial["missing_evals"], ["g2"])


if __name__ == "__main__":
    unittest.main()
