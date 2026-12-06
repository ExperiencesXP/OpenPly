"""Tests for the leakage-free, game-held-out split."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.data import FNV_OFFSET, REPO_ROOT, fnv1a_64, portable_path, split_rows  # noqa: E402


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


class PortablePathTests(unittest.TestCase):
    def test_provenance_paths_are_repo_relative_data_relative_or_bare_names(self) -> None:
        model = REPO_ROOT / "crates" / "openply-ml" / "model" / "chesscom-local-plain-v1.json"
        self.assertEqual(
            portable_path(model), "crates/openply-ml/model/chesscom-local-plain-v1.json"
        )
        with tempfile.TemporaryDirectory() as data, tempfile.TemporaryDirectory() as other:
            corpus = Path(data) / "open-brilly-finder" / "local-eval-corpus.jsonl"
            self.assertEqual(
                portable_path(corpus, data_root=data),
                "$OPENPLY_DATA/open-brilly-finder/local-eval-corpus.jsonl",
            )
            # Outside both roots only the file name survives: no home directory or user name.
            elsewhere = Path(other) / "example_player" / "local-eval-sample.jsonl"
            self.assertEqual(portable_path(elsewhere, data_root=data), "local-eval-sample.jsonl")

    def test_committed_artifacts_carry_no_personal_absolute_paths(self) -> None:
        paths = [
            REPO_ROOT / "crates" / "openply-ml" / "model" / "chesscom-local-plain-v1.json",
            *sorted((REPO_ROOT / "tools" / "openply-ml" / "artifacts").glob("*.json")),
        ]
        for path in paths:
            text = path.read_text(encoding="utf-8")
            for marker in ("C:\\\\Users", "C:/Users", "/home/", "/Users/"):
                self.assertNotIn(marker, text, path.name)
