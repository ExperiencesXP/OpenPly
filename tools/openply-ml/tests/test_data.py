"""Tests for the leakage-free, game-held-out split."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.data import FNV_OFFSET, fnv1a_64, split_rows  # noqa: E402


class SplitTests(unittest.TestCase):
    def test_fnv_matches_grading6_partition(self) -> None:
        self.assertEqual(FNV_OFFSET, 0xCBF29CE484222325)
        self.assertEqual(fnv1a_64("145145101314"), 8119658682685251345)
        self.assertEqual(fnv1a_64("145145101314") % 5, 0)

    def test_rows_from_one_game_never_cross_partitions(self) -> None:
        rows = [
            {"game_id": game_id, "row": index}
            for game_id in ("145145101314", "a", "b", "c", "d", "e")
            for index in range(4)
        ]

        train, held_out = split_rows(rows)

        self.assertEqual(len(train) + len(held_out), len(rows))
        self.assertTrue(all(row["game_id"] == "145145101314" for row in held_out[:4]))
        for game_id in {row["game_id"] for row in rows}:
            partitions = {
                "train" if row in train else "held_out"
                for row in rows
                if row["game_id"] == game_id
            }
            self.assertEqual(len(partitions), 1)


if __name__ == "__main__":
    unittest.main()
