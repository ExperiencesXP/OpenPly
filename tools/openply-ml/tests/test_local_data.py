"""Tests for the read-only local JSONL corpus adapter."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from openply_ml.local_data import (  # noqa: E402
    PLAIN_CLASSES,
    read_local_jsonl,
    split_local_rows,
    validate_local_records,
)


def record(game_id: str = "game-a", ply: int = 1, label: str = "best") -> dict:
    return {
        "game_id": game_id,
        "ply": ply,
        "uci": "e2e4",
        "chesscom_class": label,
        "mover_elo": 1500,
        "time_class": "rapid",
        "fen_before": "8/8/8/8/8/8/4P3/4K3 w - - 0 1",
        "fen_after": "8/8/8/8/8/8/4P3/4K3 b - - 0 1",
        "chesscom": {"is_capture": "0", "is_check": "0", "prev_class": "book"},
        "local_before": {
            "best_uci": "e2e4",
            "best_cp_white": 20,
            "best_mate_white": None,
            "lines": [],
        },
        "local_after": {"best_cp_white": -20, "best_mate_white": None},
    }


class LocalDataTests(unittest.TestCase):
    def test_read_validate_and_split_combined_sources_without_overlap(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            corpus = root / "corpus.jsonl"
            sample = root / "sample.jsonl"
            corpus.write_text(
                json.dumps(record()) + "\n" + json.dumps(record(ply=2, label="good")) + "\n",
                encoding="utf-8",
            )
            sample.write_text(json.dumps(record(game_id="game-b", label="miss")) + "\n", encoding="utf-8")
            rows = read_local_jsonl(corpus) + read_local_jsonl(sample)

        validate_local_records(rows, expected_rows=3)
        plain = [row for row in rows if row["chesscom_class"] in PLAIN_CLASSES]
        train, held_out = split_local_rows(plain)
        self.assertEqual(len(train) + len(held_out), 3)
        self.assertFalse({row["game_id"] for row in train} & {row["game_id"] for row in held_out})

    def test_duplicate_game_ply_across_sources_fails_closed(self) -> None:
        rows = [record(), record(label="good")]
        with self.assertRaisesRegex(ValueError, "duplicate game_id\\+ply"):
            validate_local_records(rows, expected_rows=2)

    def test_malformed_jsonl_is_not_skipped(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "bad.jsonl"
            path.write_text('{"game_id":"a"}\nnot-json\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "bad.jsonl:2"):
                read_local_jsonl(path)

    def test_non_plain_classes_stay_out_of_model_scope(self) -> None:
        self.assertNotIn("great", PLAIN_CLASSES)
        self.assertNotIn("brilliant", PLAIN_CLASSES)
        self.assertNotIn("book", PLAIN_CLASSES)
        self.assertNotIn("forced", PLAIN_CLASSES)


if __name__ == "__main__":
    unittest.main()
