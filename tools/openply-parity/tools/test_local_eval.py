from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from local_eval import (
    LABEL_QUOTAS,
    Score,
    latest_lines,
    mover_eval_cp,
    parse_info,
    score_in_white_pov,
    select_sample,
)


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


def synthetic_rows() -> list[dict[str, str]]:
    rows: list[dict[str, str]] = []
    for label_index, label in enumerate(LABEL_QUOTAS):
        for index in range(180):
            side = "w" if index % 2 == 0 else "b"
            mover_cp = -1100 + ((index * 37 + label_index * 11) % 2200)
            eval_white = mover_cp if side == "w" else -mover_cp
            played_best = label in {"best", "book", "forced", "great", "brilliant"}
            rows.append(
                {
                    "game_id": f"game-{label}-{index // 8}",
                    "ply": str(index % 8 + 1),
                    "uci": f"a{index % 7 + 1}a{index % 7 + 2}",
                    "chesscom_class": label,
                    "eval_cp_white": str(eval_white),
                    "mate_white": "",
                    "played_is_best": "1" if played_best else "0",
                    "best_uci": "" if played_best else "b1b2",
                    "best_eval_cp_white": "" if played_best else str(eval_white + 50),
                    "best_mate_white": "",
                    "mover_elo": "1400" if index == 0 else str(1500 + (index * 13) % 1900),
                    "opponent_elo": "1800",
                    "time_class": ("bullet", "blitz", "rapid")[index % 3],
                    "time_control": "60",
                    "fen_before": f"8/8/8/8/8/8/4K3/4k3 {side} - - 0 1",
                    "is_capture": "1" if index % 4 == 0 else "0",
                    "is_check": "1" if index % 5 == 0 else "0",
                }
            )
    return rows


class SamplingTests(unittest.TestCase):
    def test_sampling_is_deterministic_stratified_and_includes_all_low_ratings(self) -> None:
        rows = synthetic_rows()
        first = select_sample(rows, seed=20261125)
        second = select_sample(rows, seed=20261125)
        different = select_sample(rows, seed=42)
        keys = lambda sample: [(row["game_id"], row["ply"]) for row in sample]
        self.assertEqual(keys(first), keys(second))
        self.assertNotEqual(keys(first), keys(different))
        self.assertEqual(len(first), 600)
        self.assertEqual(len(set(keys(first))), 600)
        selected_keys = set(keys(first))
        for row in rows:
            if int(row["mover_elo"]) < 1500:
                self.assertIn((row["game_id"], row["ply"]), selected_keys)
        for label, target in LABEL_QUOTAS.items():
            self.assertEqual(sum(row["chesscom_class"] == label for row in first), target)
        self.assertEqual({row["time_class"] for row in first}, {"bullet", "blitz", "rapid"})

    def test_every_matched_control_is_best_and_near_the_great_mover_eval(self) -> None:
        sample = select_sample(synthetic_rows(), seed=20261125)
        by_key = {(row["game_id"], row["ply"]): row for row in sample}
        controls = [row for row in sample if row["_sample_role"] == "great_control"]
        self.assertEqual(len(controls), 96)
        for control in controls:
            self.assertEqual(control["chesscom_class"], "best")
            great_key = tuple(control["_matched_great_key"].rsplit(":", 1))
            self.assertLessEqual(abs(mover_eval_cp(control) - mover_eval_cp(by_key[great_key])), 1)


if __name__ == "__main__":
    unittest.main()
