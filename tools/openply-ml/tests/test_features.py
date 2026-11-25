"""Tests for inference-available feature extraction."""

from __future__ import annotations

import math
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.features import (  # noqa: E402
    engineered_features,
    feature_names,
    is_deterministic_best,
)


def row(**changes: str) -> dict[str, str]:
    value = {
        "game_id": "secret-game",
        "ply": "9",
        "uci": "e2e4",
        "san": "e4",
        "chesscom_class": "good",
        "eval_cp_white": "30",
        "mate_white": "",
        "depth": "25",
        "played_is_best": "0",
        "best_uci": "d2d4",
        "best_eval_cp_white": "50",
        "best_mate_white": "",
        "mover_elo": "2878",
        "time_control": "60",
        "time_class": "bullet",
        "fen_before": "8/8/8/8/8/8/4P3/4K3 w - - 0 5",
        "is_capture": "0",
        "is_check": "1",
        "prev_class": "excellent",
    }
    value.update(changes)
    return value


class FeatureTests(unittest.TestCase):
    def test_best_is_deterministic_even_without_scores(self) -> None:
        value = row(played_is_best="1", eval_cp_white="", mate_white="")
        self.assertTrue(is_deterministic_best(value))
        self.assertFalse(is_deterministic_best(row()))

    def test_scores_are_converted_to_mover_perspective(self) -> None:
        features = engineered_features(row())
        self.assertEqual(features["before_score_cp"], 50.0)
        self.assertEqual(features["after_score_cp"], 30.0)
        self.assertEqual(features["score_loss_cp"], 20.0)
        self.assertEqual(features["is_capture"], 0.0)
        self.assertEqual(features["is_check"], 1.0)
        self.assertEqual(features["prev_excellent"], 1.0)
        self.assertEqual(features["time_bullet"], 1.0)
        self.assertEqual(features["mover_elo"], 2878.0)

    def test_black_orientation_reverses_white_scores(self) -> None:
        features = engineered_features(
            row(fen_before="8/8/8/8/8/8/4P3/4K3 b - - 0 5")
        )
        self.assertEqual(features["before_score_cp"], -50.0)
        self.assertEqual(features["after_score_cp"], -30.0)
        self.assertEqual(features["score_loss_cp"], -20.0)

    def test_mate_before_adds_back_the_played_move(self) -> None:
        features = engineered_features(
            row(eval_cp_white="", mate_white="-2", best_eval_cp_white="", best_mate_white="3")
        )
        self.assertEqual(features["before_mate"], 4.0)
        self.assertEqual(features["after_mate"], -2.0)
        self.assertEqual(features["before_score_cp"], 7000.0)
        self.assertEqual(features["after_score_cp"], -7000.0)
        self.assertEqual(features["score_loss_cp"], 14000.0)
        expected_ep = 0.85 / (1.0 + math.exp(-56.0)) + 0.15 / (
            1.0 + math.exp(-7000.0 / 3300.0)
        )
        self.assertAlmostEqual(features["ep_before"], expected_ep)
        self.assertAlmostEqual(features["ep_after"], 1.0 - expected_ep)

    def test_missing_and_unknown_values_are_explicit(self) -> None:
        features = engineered_features(
            row(
                eval_cp_white="",
                mate_white="",
                best_eval_cp_white="",
                best_mate_white="",
                mover_elo="",
                prev_class="not-a-label",
                time_class="",
            )
        )
        self.assertTrue(math.isnan(features["before_score_cp"]))
        self.assertTrue(math.isnan(features["after_score_cp"]))
        self.assertTrue(math.isnan(features["ep_loss"]))
        self.assertTrue(math.isnan(features["mover_elo"]))
        self.assertEqual(features["prev_unknown"], 1.0)
        self.assertEqual(features["time_unknown"], 1.0)

    def test_rating_can_be_removed(self) -> None:
        with_rating = feature_names(include_rating=True)
        without_rating = feature_names(include_rating=False)
        self.assertIn("mover_elo", with_rating)
        self.assertNotIn("mover_elo", without_rating)
        self.assertEqual(len(without_rating), len(with_rating) - 1)
        self.assertNotIn("mover_elo", engineered_features(row(), include_rating=False))

    def test_no_row_identity_depth_or_position_memorisation_features(self) -> None:
        forbidden = {"game_id", "ply", "uci", "best_uci", "san", "fen_before", "depth"}
        self.assertTrue(forbidden.isdisjoint(feature_names(include_rating=True)))


if __name__ == "__main__":
    unittest.main()
