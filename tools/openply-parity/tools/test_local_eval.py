from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from local_eval import Score, latest_lines, parse_info, score_in_white_pov


class UciParsingTests(unittest.TestCase):
    def test_parses_final_depth_cp_and_mate_lines(self) -> None:
        infos = [
            parse_info(
                "info depth 17 seldepth 30 multipv 1 score cp 41 nodes 100 "
                "nps 2000 time 50 pv e2e4 e7e5"
            ),
            parse_info(
                "info depth 18 seldepth 31 multipv 1 score mate -4 nodes 200 "
                "nps 2000 time 100 pv d1h5 e8g8"
            ),
            parse_info(
                "info depth 18 seldepth 28 multipv 2 score cp 17 lowerbound "
                "nodes 200 time 100 pv d2d4 d7d5"
            ),
            parse_info("info depth 18 nodes 200 time 100"),
        ]
        lines = latest_lines([info for info in infos if info is not None])
        self.assertEqual(len(lines), 2)
        self.assertEqual(lines[0].depth, 18)
        self.assertEqual(lines[0].score.mate, -4)
        self.assertEqual(lines[0].uci, "d1h5")
        self.assertEqual(lines[0].pv, ["d1h5", "e8g8"])
        self.assertEqual(lines[1].score.cp, 17)
        self.assertEqual(lines[1].bound, "lowerbound")

    def test_converts_side_to_move_scores_to_white_pov(self) -> None:
        white_fen = "8/8/8/8/8/8/4K3/4k3 w - - 0 1"
        black_fen = "8/8/8/8/8/8/4K3/4k3 b - - 0 1"
        self.assertEqual(score_in_white_pov(Score(cp=35), white_fen), Score(cp=35))
        self.assertEqual(score_in_white_pov(Score(cp=35), black_fen), Score(cp=-35))
        self.assertEqual(score_in_white_pov(Score(mate=3), black_fen), Score(mate=-3))
        self.assertEqual(score_in_white_pov(Score(mate=-2), black_fen), Score(mate=2))


if __name__ == "__main__":
    unittest.main()
