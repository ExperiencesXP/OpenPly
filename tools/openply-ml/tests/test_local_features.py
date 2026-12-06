"""Tests for local MultiPV feature extraction and previous-model adaptation."""

from __future__ import annotations

import math
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.local_features import (  # noqa: E402
    local_engineered_features,
    local_feature_names,
    local_native_input,
    local_same_search_best,
)


def local_record(**changes) -> dict:
    played = {
        "uci": "d2d4",
        "multipv": 2,
        "cp_white": 80,
        "mate_white": None,
    }
    value = {
        "game_id": "secret-game",
        "ply": 9,
        "uci": "d2d4",
        "chesscom_class": "excellent",
        "mover_elo": 1500,
        "time_class": "rapid",
        "fen_before": "8/8/8/8/8/8/3PP3/4K3 w - - 0 5",
        "fen_after": "8/8/8/8/8/8/3P4/4K3 b - - 0 5",
        "chesscom": {"is_capture": "0", "is_check": "1", "prev_class": "book"},
        "local_before": {
            "best_uci": "e2e4",
            "best_cp_white": 100,
            "best_mate_white": None,
            "second_cp_white": 60,
            "second_mate_white": None,
            "third_cp_white": 20,
            "third_mate_white": None,
            "played_move": played,
        },
        "local_after": {"best_cp_white": 70, "best_mate_white": None},
    }
    value.update(changes)
    return value


class LocalFeatureTests(unittest.TestCase):
    def test_white_pov_scores_become_mover_relative_without_an_extra_after_flip(self) -> None:
        features = local_engineered_features(local_record())
        self.assertEqual(features["best_score_cp"], 100.0)
        self.assertEqual(features["played_score_cp"], 80.0)
        self.assertEqual(features["after_score_cp"], 70.0)
        self.assertEqual(features["same_search_loss_cp"], 20.0)
        self.assertEqual(features["after_loss_cp"], 30.0)
        self.assertEqual(features["classification_loss_cp"], 20.0)
        self.assertEqual(features["best_second_gap_cp"], 40.0)
        self.assertEqual(features["played_multipv_rank"], 2.0)
        self.assertEqual(features["same_search_best"], 0.0)
        self.assertEqual(features["prev_book"], 1.0)
        self.assertEqual(features["time_rapid"], 1.0)

    def test_black_orientation_matches_the_equivalent_white_row(self) -> None:
        white = local_record()
        black = local_record(fen_before="8/8/8/8/8/8/3PP3/4K3 b - - 0 5")
        for section in ("local_before", "local_after"):
            for key, value in list(black[section].items()):
                if key.endswith("cp_white") and value is not None:
                    black[section][key] = -value
        black["local_before"]["played_move"]["cp_white"] = -80
        white_features = local_engineered_features(white)
        black_features = local_engineered_features(black)
        for name in (
            "best_score_cp",
            "played_score_cp",
            "after_score_cp",
            "same_search_loss_cp",
            "after_loss_cp",
            "classification_loss_cp",
            "best_second_gap_cp",
        ):
            self.assertEqual(black_features[name], white_features[name], name)

    def test_absent_played_line_uses_the_public_third_line_loss_floor(self) -> None:
        value = local_record()
        value["local_before"]["played_move"] = None
        features = local_engineered_features(value)
        self.assertTrue(math.isnan(features["played_score_cp"]))
        self.assertTrue(math.isnan(features["played_multipv_rank"]))
        self.assertEqual(features["played_in_multipv"], 0.0)
        self.assertEqual(features["classification_loss_cp"], 80.0)
        self.assertGreater(features["ep_classification_loss"], features["ep_after_loss"])

    def test_same_search_best_accepts_an_identically_scoped_multipv_line(self) -> None:
        value = local_record()
        value["local_before"]["played_move"]["cp_white"] = 100
        self.assertTrue(local_same_search_best(value))
        self.assertFalse(local_same_search_best(value, policy="exact"))
        with self.assertRaises(ValueError):
            local_same_search_best(value, policy="unknown")

    def test_mate_distances_do_not_acquire_the_csv_before_offset(self) -> None:
        value = local_record()
        value["local_before"].update(best_cp_white=None, best_mate_white=3)
        value["local_before"]["played_move"].update(cp_white=None, mate_white=2)
        value["local_after"].update(best_cp_white=None, best_mate_white=-2)
        features = local_engineered_features(value)
        self.assertEqual(features["best_mate"], 3.0)
        self.assertEqual(features["played_mate"], 2.0)
        self.assertEqual(features["after_mate"], -2.0)
        self.assertEqual(features["best_score_cp"], 7000.0)
        self.assertEqual(features["after_score_cp"], -7000.0)

    def test_mate_zero_after_a_mating_move_is_a_mover_win_for_either_colour(self) -> None:
        # White-POV mate 0 has no sign; like features._score (and the native crates) it means the
        # mover just delivered checkmate, so Black's mating move must not read as being mated.
        for fen in ("8/8/8/8/8/8/3PP3/4K3 w - - 0 5", "8/8/8/8/8/8/3PP3/4K3 b - - 0 5"):
            value = local_record(fen_before=fen)
            value["local_after"].update(best_cp_white=None, best_mate_white=0)
            features = local_engineered_features(value)
            self.assertEqual(features["after_mate"], 1.0, fen)
            self.assertEqual(features["after_score_cp"], 7000.0, fen)
            self.assertEqual(features["after_is_mate"], 1.0, fen)

    def test_native_input_preserves_white_pov_scores_and_explicit_missing_lines(self) -> None:
        value = local_record(fen_before="8/8/8/8/8/8/3PP3/4K3 b - - 0 5")
        value["local_before"]["played_move"] = None
        native = local_native_input(value)
        self.assertFalse(native["mover_is_white"])
        self.assertEqual(native["after_eval_cp_white"], 70)
        self.assertIsNone(native["played_eval_cp_white"])
        self.assertIsNone(native["played_multipv_rank"])
        self.assertFalse(native["played_is_best"])
        self.assertEqual(native["previous_class"], "book")

    def test_feature_order_excludes_identity_eval_depth_and_san(self) -> None:
        names = local_feature_names(include_rating=True)
        forbidden = {"game_id", "ply", "uci", "best_uci", "san", "depth", "chesscom"}
        self.assertTrue(forbidden.isdisjoint(names))
        self.assertIn("played_multipv_rank", names)
        self.assertIn("same_search_best", names)
        self.assertIn("best_second_gap_cp", names)
        self.assertNotIn("mover_elo", local_feature_names(include_rating=False))


if __name__ == "__main__":
    unittest.main()
