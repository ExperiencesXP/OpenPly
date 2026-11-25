"""Tests for read-only local-engine feature adaptation."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.local_domain import local_feature_row  # noqa: E402


def record() -> dict:
    return {
        "game_id": "game",
        "ply": 7,
        "uci": "b1d2",
        "chesscom_class": "excellent",
        "fen_before": "8/8/8/8/8/8/8/8 w - - 0 4",
        "chesscom": {
            "is_capture": "0",
            "is_check": "1",
            "prev_class": "best",
        },
        "mover_elo": 473,
        "time_class": "rapid",
        "local_before": {
            "best_uci": "g1f3",
            "best_cp_white": 100,
            "best_mate_white": None,
        },
        "local_after": {"best_cp_white": 80, "best_mate_white": None},
    }


class LocalDomainTests(unittest.TestCase):
    def test_local_scores_use_local_best_and_exact_best_flag(self) -> None:
        row = local_feature_row(record())
        self.assertEqual(row["played_is_best"], "0")
        self.assertEqual(row["best_eval_cp_white"], "100")
        self.assertEqual(row["eval_cp_white"], "80")
        self.assertEqual(row["best_mate_white"], "")
        self.assertEqual(row["mover_elo"], "473")
        self.assertEqual(row["prev_class"], "best")

    def test_provisional_scale_rounds_cp_and_preserves_mate(self) -> None:
        value = record()
        value["local_before"]["best_cp_white"] = None
        value["local_before"]["best_mate_white"] = 3
        value["local_after"]["best_cp_white"] = None
        value["local_after"]["best_mate_white"] = -2
        row = local_feature_row(value, cp_scale=1.142)
        self.assertEqual(row["best_eval_cp_white"], "")
        self.assertEqual(row["eval_cp_white"], "")
        self.assertEqual(row["best_mate_white"], "3")
        self.assertEqual(row["mate_white"], "-2")

        value = record()
        row = local_feature_row(value, cp_scale=1.142)
        self.assertEqual(row["best_eval_cp_white"], "114")
        self.assertEqual(row["eval_cp_white"], "91")

    def test_exact_local_best_is_deterministic(self) -> None:
        value = record()
        value["local_before"]["best_uci"] = value["uci"]
        self.assertEqual(local_feature_row(value)["played_is_best"], "1")

    def test_same_search_score_tie_follows_openply_best_semantics(self) -> None:
        value = record()
        value["local_before"]["played_move"] = {
            "uci": value["uci"],
            "cp_white": 100,
            "mate_white": None,
        }
        self.assertEqual(local_feature_row(value)["played_is_best"], "1")
        self.assertEqual(local_feature_row(value, best_policy="exact")["played_is_best"], "0")
        del value["local_before"]["played_move"]
        self.assertEqual(local_feature_row(value)["played_is_best"], "0")
        value["local_before"]["played_move"] = {
            "uci": value["uci"],
            "cp_white": None,
            "mate_white": None,
        }
        value["local_before"]["best_cp_white"] = None
        self.assertEqual(local_feature_row(value)["played_is_best"], "0")


if __name__ == "__main__":
    unittest.main()
