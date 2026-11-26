"""Synthetic tests for the open-brilly-finder context join."""

from __future__ import annotations

import csv
import gzip
import importlib.util
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).resolve().parents[1] / "obf_join.py"
SPEC = importlib.util.spec_from_file_location("obf_join", MODULE_PATH)
obf_join = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(obf_join)


@unittest.skipUnless(importlib.util.find_spec("chess"), "python-chess is only installed in the join venv")
class JoinTests(unittest.TestCase):
    def test_time_class_boundaries(self):
        self.assertEqual(obf_join.time_class("1/1"), "daily")
        self.assertEqual(obf_join.time_class("179+0"), "bullet")
        self.assertEqual(obf_join.time_class("180+0"), "blitz")
        self.assertEqual(obf_join.time_class("600+0"), "rapid")
        self.assertEqual(obf_join.time_class("3601+0"), "classical")
        self.assertEqual(obf_join.time_class("invalid"), "")

    def test_join_replays_context_and_is_byte_deterministic(self):
        import tempfile

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "source.csv.gz"
            with gzip.open(source, "wt", encoding="utf-8", newline="") as output:
                writer = csv.DictWriter(output, fieldnames=obf_join.BASE_COLS)
                writer.writeheader()
                writer.writerow({
                    "game_id": "123456",
                    "ply": "1",
                    "uci": "e2e4",
                    "chesscom_class": "best",
                    "eval_cp_white": "20",
                    "mate_white": "",
                    "depth": "18",
                    "played_is_best": "1",
                    "best_uci": "e2e4",
                    "best_eval_cp_white": "20",
                    "best_mate_white": "",
                })
            pgn = root / "game.pgn"
            pgn.write_text(
                '[Event "Live Chess"]\n'
                '[White "WhiteUser"]\n[Black "BlackUser"]\n'
                '[WhiteElo "700"]\n[BlackElo "800"]\n'
                '[TimeControl "600+0"]\n'
                '[Link "https://www.chess.com/game/live/123456"]\n\n'
                '1. e4 *\n',
                encoding="utf-8",
            )
            outputs = []
            for name in ("first.csv.gz", "second.csv.gz"):
                destination = root / name
                stats = obf_join.join(
                    source,
                    [pgn],
                    destination,
                    root / f"{name}.stats.json",
                    gzip_mtime=0,
                )
                self.assertEqual(stats["games_matched"], 1)
                self.assertEqual(stats["rows_matched"], 1)
                outputs.append(destination.read_bytes())
                with gzip.open(destination, "rt", encoding="utf-8", newline="") as handle:
                    row = next(csv.DictReader(handle))
                self.assertEqual(row["mover_elo"], "700")
                self.assertEqual(row["opponent_elo"], "800")
                self.assertEqual(row["time_class"], "rapid")
                self.assertEqual(row["san"], "e4")
                self.assertEqual(row["is_capture"], "0")
                self.assertEqual(row["prev_class"], "")
                verification = obf_join.verify_joined(destination)
                self.assertEqual(verification["errors"], [])
            self.assertEqual(outputs[0], outputs[1])


if __name__ == "__main__":
    unittest.main()
