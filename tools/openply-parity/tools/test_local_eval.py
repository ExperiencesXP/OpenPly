from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from local_eval import (
    LABEL_QUOTAS,
    Score,
    append_jsonl_record,
    info_to_dict,
    latest_lines,
    load_completed_keys,
    mover_eval_cp,
    parse_info,
    raking_weights,
    regression,
    score_in_white_pov,
    select_sample,
    theil_sen,
    weighted_median,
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

    def test_serialised_info_uses_white_pov(self) -> None:
        info = parse_info("info depth 18 multipv 2 score cp 35 nodes 10 time 4 pv d2d4 d7d5")
        assert info is not None
        serialised = info_to_dict(info, "8/8/8/8/8/8/4K3/4k3 b - - 0 1")
        self.assertEqual(serialised["cp_white"], -35)
        self.assertIsNone(serialised["mate_white"])
        self.assertEqual(serialised["multipv"], 2)


class ResumeTests(unittest.TestCase):
    def test_completed_keys_reload_and_append_without_duplicates(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample.jsonl"
            append_jsonl_record(path, {"game_id": "1", "ply": 2, "value": 3})
            self.assertEqual(load_completed_keys(path), {("1", "2")})
            append_jsonl_record(path, {"game_id": "4", "ply": 5, "value": 6})
            self.assertEqual(load_completed_keys(path), {("1", "2"), ("4", "5")})


class CalibrationTests(unittest.TestCase):
    def test_ols_and_robust_fit_recover_chesscom_from_local_cp(self) -> None:
        pairs = [(0.0, 10.0), (100.0, 160.0), (200.0, 310.0)]
        for fit in (regression(pairs), theil_sen(pairs)):
            self.assertAlmostEqual(fit["slope"], 1.5)
            self.assertAlmostEqual(fit["intercept_cp"], 10.0)
            self.assertAlmostEqual(fit["median_absolute_error_cp"], 0.0)
            self.assertEqual(fit["n"], 3)

    def test_weighted_median_uses_weights_not_row_count(self) -> None:
        self.assertEqual(weighted_median([1.0, 2.0, 100.0], [1.0, 1.0, 8.0]), 100.0)

    def test_raking_projects_sample_labels_to_public_corpus(self) -> None:
        records = [
            {
                "chesscom_class": label,
                "time_class": time_class,
                "mover_elo": 3000,
                "chesscom": {"is_capture": "0", "is_check": "0"},
            }
            for label, time_class in (("a", "bullet"), ("a", "bullet"), ("b", "blitz"), ("b", "blitz"))
        ]
        source = {
            "labels": {"a": 75, "b": 25},
            "time_classes": {"bullet": 50, "blitz": 50},
            "rating_buckets": {"2700+": 100},
            "tactical": {"quiet": 100},
        }
        weights = raking_weights(records, source)
        self.assertAlmostEqual(sum(weights[:2]), 3.0)
        self.assertAlmostEqual(sum(weights[2:]), 1.0)


def synthetic_rows() -> list[dict[str, str]]:
    rows: list[dict[str, str]] = []
    for label_index, label in enumerate(LABEL_QUOTAS):
        for index in range(180):
            side = "w" if index % 2 == 0 else "b"
            mover_cp = -1100 + (((index % 90) * 37) % 2200)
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
            great_game, great_ply = control["_matched_great_key"].rsplit(":", 1)
            great = by_key[(great_game, great_ply)]
            self.assertLessEqual(abs(mover_eval_cp(control) - mover_eval_cp(great)), 1)


if __name__ == "__main__":
    unittest.main()
