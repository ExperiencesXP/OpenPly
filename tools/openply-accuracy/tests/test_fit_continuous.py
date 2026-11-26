import math
import csv
import gzip
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from fit_continuous import (
    AffineModel,
    Observation,
    bootstrap_rating_effect,
    build_report,
    clamped_cp,
    cross_validate,
    fit_affine,
    load_observations,
    move_accuracy,
    parse_score,
    residual_tables,
    side_accuracy,
)


class ContinuousAccuracyTests(unittest.TestCase):
    def test_move_accuracy_uses_mover_point_of_view(self):
        before = parse_score("100", "")
        after = parse_score("0", "")

        white = move_accuracy(before, after, "white")
        black = move_accuracy(parse_score("-100", ""), parse_score("0", ""), "black")

        expected_loss = 1 / (1 + math.exp(-0.00368208 * 100)) - 0.5
        expected = 103.1668 * math.exp(-4.354 * expected_loss) - 3.1669
        self.assertAlmostEqual(white, expected)
        self.assertAlmostEqual(black, expected)
        self.assertAlmostEqual(move_accuracy(after, before, "white"), 103.1668 - 3.1669)

    def test_side_accuracy_skips_forced_moves_and_clamps_mates(self):
        winning_mate = parse_score("", "1")
        slower_mate = parse_score("", "9")
        self.assertEqual(clamped_cp(winning_mate), 1000.0)
        self.assertEqual(clamped_cp(parse_score("", "-3")), -1000.0)
        self.assertEqual(clamped_cp(parse_score("5000", "")), 1000.0)
        moves = [
            {"before": winning_mate, "after": slower_mate, "side": "white", "chesscom_class": "best"},
            {
                "before": parse_score("0", ""),
                "after": parse_score("-1000", ""),
                "side": "white",
                "chesscom_class": "forced",
            },
        ]

        self.assertAlmostEqual(side_accuracy(moves), 103.1668 - 3.1669)

    def test_affine_fit_and_cross_validation_keep_games_together(self):
        observations = [
            Observation(
                game_id=f"game-{game}",
                side=side,
                rating=2800,
                time_class="rapid",
                mean_move_accuracy=float(game + (0 if side == "white" else 1)),
                actual=-100.0 + 2.0 * float(game + (0 if side == "white" else 1)),
            )
            for game in range(10)
            for side in ("white", "black")
        ]

        fitted = fit_affine(observations)
        self.assertAlmostEqual(fitted.intercept, -100.0)
        self.assertAlmostEqual(fitted.slope, 2.0)
        result = cross_validate(observations, folds=5)
        self.assertEqual(result["sides"], 20)
        self.assertAlmostEqual(result["mae"], 0.0)
        self.assertEqual(sum(fold["held_out_games"] for fold in result["folds"]), 10)

    def test_rating_variant_recovers_accuracy_points_per_100_elo(self):
        observations = []
        for game in range(16):
            rating = 2300 + game * 50
            for side in ("white", "black"):
                move_accuracy_value = 40.0 + (game % 7) + (side == "black")
                actual = (
                    20.0
                    + 1.5 * move_accuracy_value
                    + 0.75 * (rating - 2800) / 100.0
                )
                observations.append(Observation(
                    game_id=f"rating-{game}",
                    side=side,
                    rating=rating,
                    time_class="blitz",
                    mean_move_accuracy=move_accuracy_value,
                    actual=actual,
                ))

        fitted = fit_affine(observations, rating_term=True)
        self.assertAlmostEqual(fitted.intercept, 20.0)
        self.assertAlmostEqual(fitted.slope, 1.5)
        self.assertAlmostEqual(fitted.rating_per_100, 0.75)

    def test_csv_loading_uses_played_eval_for_engine_best_and_skips_forced(self):
        fields = [
            "game_id", "ply", "chesscom_class", "played_is_best",
            "eval_cp_white", "mate_white", "best_eval_cp_white", "best_mate_white",
        ]
        rows = [
            {"game_id": "g1", "ply": "1", "chesscom_class": "best", "played_is_best": "1",
             "eval_cp_white": "50", "mate_white": "", "best_eval_cp_white": "", "best_mate_white": ""},
            {"game_id": "g1", "ply": "2", "chesscom_class": "mistake", "played_is_best": "0",
             "eval_cp_white": "0", "mate_white": "", "best_eval_cp_white": "-100", "best_mate_white": ""},
            {"game_id": "g1", "ply": "3", "chesscom_class": "forced", "played_is_best": "0",
             "eval_cp_white": "-500", "mate_white": "", "best_eval_cp_white": "0", "best_mate_white": ""},
        ]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            csv_path = root / "moves.csv.gz"
            with gzip.open(csv_path, "wt", encoding="utf-8", newline="") as target:
                writer = csv.DictWriter(target, fieldnames=fields)
                writer.writeheader()
                writer.writerows(rows)
            accuracy_path = root / "accuracies.jsonl.gz"
            record = {
                "game_id": "g1", "accuracies": {"white": 90.0, "black": 80.0},
                "white": {"rating": 2500}, "black": {"rating": 2700}, "time_class": "blitz",
            }
            with gzip.open(accuracy_path, "wt", encoding="utf-8") as target:
                target.write(json.dumps(record) + "\n")

            observations = load_observations(csv_path, accuracy_path)

        self.assertEqual(len(observations), 2)
        white, black = observations
        self.assertAlmostEqual(white.mean_move_accuracy, 103.1668 - 3.1669)
        self.assertEqual(white.actual, 90.0)
        self.assertEqual(white.rating, 2500)
        expected_loss = 1 / (1 + math.exp(-0.00368208 * 100)) - 0.5
        self.assertAlmostEqual(
            black.mean_move_accuracy,
            103.1668 * math.exp(-4.354 * expected_loss) - 3.1669,
        )
        self.assertEqual(black.time_class, "blitz")

    def test_residual_tables_group_by_rating_and_time_class(self):
        observations = [
            Observation("a", "white", 2500, "rapid", 80.0, 82.0),
            Observation("b", "white", 2700, "rapid", 80.0, 78.0),
            Observation("c", "black", 3000, "blitz", 80.0, 81.0),
        ]
        model = AffineModel(intercept=0.0, slope=1.0)

        result = residual_tables(observations, model)

        self.assertEqual(result["rating_bands"]["<2600"]["n"], 1)
        self.assertEqual(result["rating_bands"]["<2600"]["mean_residual"], 2.0)
        self.assertEqual(result["rating_bands"]["2600-2899"]["mean_residual"], -2.0)
        self.assertEqual(result["time_classes"]["blitz"]["mean_residual"], 1.0)
        self.assertIn("rating_residual_correlation", result)

    def test_rating_effect_bootstrap_resamples_whole_games(self):
        observations = []
        for game in range(20):
            rating = 2300 + game * 40
            for side in ("white", "black"):
                value = 50.0 + (game % 6) + (side == "black")
                observations.append(Observation(
                    game_id=f"bootstrap-{game}",
                    side=side,
                    rating=rating,
                    time_class="rapid",
                    mean_move_accuracy=value,
                    actual=30.0 + 1.25 * value + 0.6 * (rating - 2800) / 100.0,
                ))

        result = bootstrap_rating_effect(observations, samples=40, seed=7)

        self.assertEqual(result["bootstrap_samples"], 40)
        self.assertAlmostEqual(result["estimate"], 0.6)
        self.assertAlmostEqual(result["lower95"], 0.6)
        self.assertAlmostEqual(result["upper95"], 0.6)

    def test_report_combines_baseline_rating_variant_and_residuals(self):
        observations = []
        for game in range(12):
            for side in ("white", "black"):
                value = 45.0 + game + (side == "black")
                observations.append(Observation(
                    game_id=f"report-{game}",
                    side=side,
                    rating=2400 + game * 60,
                    time_class="rapid" if game % 2 else "blitz",
                    mean_move_accuracy=value,
                    actual=10.0 + 2.0 * value,
                ))

        report = build_report(observations, bootstrap_samples=5)

        self.assertEqual(report["games"], 12)
        self.assertEqual(report["sides"], 24)
        self.assertAlmostEqual(report["baseline"]["in_sample_mae"], 0.0)
        self.assertAlmostEqual(report["baseline"]["cv_mae"], 0.0)
        self.assertAlmostEqual(report["rating_variant"]["model"]["rating_per_100"], 0.0)
        self.assertIn("rating_bands", report["residuals"])


if __name__ == "__main__":
    unittest.main()
