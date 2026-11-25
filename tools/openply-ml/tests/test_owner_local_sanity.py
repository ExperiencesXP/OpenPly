"""Tests for read-only owner-game local feature construction."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from owner_local_sanity import owner_records, score_to_white  # noqa: E402


class OwnerSanityTests(unittest.TestCase):
    def test_engine_side_to_move_score_becomes_white_pov(self) -> None:
        self.assertEqual(score_to_white({"kind": "cp", "value": -32}, "8/8/8/8/8/8/8/8 b - - 0 1"), (32, None))
        self.assertEqual(score_to_white({"kind": "mate", "value": -2}, "8/8/8/8/8/8/8/8 w - - 0 1"), (None, -2))

    def test_one_ply_owner_record_has_local_multipv_and_no_san_input(self) -> None:
        game = {
            "id": "owner",
            "white": {"rating": 763},
            "black": {"rating": 670},
            "time_control": {"speed": "rapid"},
            "moves": [{"ply": 1, "uci": "e2e4", "san": "e4"}],
        }
        before = "8/8/8/8/8/8/4P3/4K3 w - - 0 1"
        after = "8/8/8/8/8/8/4P3/4K3 b - - 0 1"
        evals = {
            "positions": [
                {"fen": before, "lines": [{"uci": "e2e4", "score": {"kind": "cp", "value": 38}, "pv": ["e2e4"]}]},
                {"fen": after, "lines": [{"uci": "e7e5", "score": {"kind": "cp", "value": -32}, "pv": ["e7e5"]}]},
            ]
        }
        labels = {"moves": [{"move": 1, "white": "best", "black": None}]}
        records = owner_records(game, evals, labels)
        self.assertEqual(len(records), 1)
        record = records[0]
        self.assertEqual(record["local_before"]["best_cp_white"], 38)
        self.assertEqual(record["local_after"]["best_cp_white"], 32)
        self.assertEqual(record["local_before"]["played_move"]["multipv"], 1)
        self.assertNotIn("san", record["chesscom"])
        self.assertEqual(record["mover_elo"], 763)


if __name__ == "__main__":
    unittest.main()
