from __future__ import annotations

import json
import os
import queue
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import local_eval
from local_eval import (
    LABEL_QUOTAS,
    Score,
    Stockfish,
    analyse_records,
    analyse_row,
    append_jsonl_record,
    build_parser,
    gap_for_record,
    info_to_dict,
    is_tactical,
    latest_lines,
    load_completed_keys,
    mover_eval_cp,
    parse_info,
    raking_weights,
    regression,
    run_evaluation,
    score_in_white_pov,
    search_result_from_output,
    search_to_json,
    select_sample,
    select_training_sample,
    summary_path_for,
    theil_sen,
    threshold_metrics,
    training_label_quotas,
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

    def test_each_jsonl_append_is_fsynced(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample.jsonl"
            with patch("local_eval.os.fsync", wraps=os.fsync) as fsync:
                append_jsonl_record(path, {"game_id": "1", "ply": 2})
            fsync.assert_called_once()

    def test_malformed_and_duplicate_jsonl_rows_fail_closed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample.jsonl"
            path.write_text("{not-json}\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "invalid JSONL record"):
                load_completed_keys(path)
            duplicate = json.dumps({"game_id": "1", "ply": 2}) + "\n"
            path.write_text(duplicate * 2, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "duplicate game_id"):
                load_completed_keys(path)


class FakeEngine:
    def __init__(self, results: list[object]) -> None:
        self.results = iter(results)
        self.prepare_calls: list[tuple[list[str], int, bool]] = []

    def prepare(self, fen: str, moves: list[str], multipv: int, show_board: bool = False) -> str | None:
        self.prepare_calls.append((moves, multipv, show_board))
        return "8/8/8/8/8/8/4K3/4k3 b - - 0 1" if moves else None

    def search(self, depth: int) -> object:
        return next(self.results)


class TerminalSearchTests(unittest.TestCase):
    def test_no_scored_pv_is_a_terminal_result_with_bestmove(self) -> None:
        result = search_result_from_output(["info depth 18 currmove a1a2", "bestmove 0000"], 7)
        self.assertTrue(result.terminal)
        self.assertEqual(result.terminal_reason, "no_scored_pv")
        self.assertEqual(result.bestmove, "0000")
        self.assertEqual(result.lines, [])
        serialised = search_to_json(result, "8/8/8/8/8/8/4K3/4k3 b - - 0 1", 18, 1)
        self.assertEqual(serialised["status"], "terminal")
        self.assertIsNone(serialised["best_uci"])

    def test_before_terminal_records_explicit_after_not_searched(self) -> None:
        engine = FakeEngine([search_result_from_output(["bestmove 0000"], 1)])
        row = synthetic_rows()[0]
        row["_sample_role"] = "test"
        record = analyse_row(engine, row, 18)  # type: ignore[arg-type]
        self.assertEqual(len(engine.prepare_calls), 1)
        self.assertIsNone(record["fen_after"])
        self.assertEqual(record["local_after"]["status"], "not_searched")
        self.assertEqual(record["local_after"]["reason"], "before_position_terminal")
        self.assertEqual(record["chesscom_class"], row["chesscom_class"])

    def test_after_terminal_is_written_with_label_and_context(self) -> None:
        normal = search_result_from_output(
            ["info depth 18 multipv 1 score cp 20 pv a1a2", "bestmove a1a2"], 5
        )
        engine = FakeEngine([normal, search_result_from_output(["bestmove 0000"], 2)])
        row = synthetic_rows()[0]
        row["_sample_role"] = "test"
        record = analyse_row(engine, row, 18)  # type: ignore[arg-type]
        self.assertEqual(record["local_after"]["status"], "terminal")
        self.assertEqual(record["local_after"]["bestmove"], "0000")
        self.assertEqual(record["chesscom"]["game_id"], row["game_id"])
        self.assertIsNotNone(record["fen_after"])


class PromotionUciTests(unittest.TestCase):
    @staticmethod
    def normalise(row: dict[str, str]) -> str:
        function = getattr(local_eval, "normalise_played_uci", lambda source: source["uci"])
        return function(row)

    def test_all_four_promotion_pieces_are_appended_from_san(self) -> None:
        cases = (
            ("e2e1", "e1=Q+", "e2e1q"),
            ("a7b8", "axb8=R", "a7b8r"),
            ("c7d8", "cxd8=B#", "c7d8b"),
            ("h7g8", "hxg8=N+", "h7g8n"),
        )
        for uci, san, expected in cases:
            with self.subTest(san=san):
                self.assertEqual(self.normalise({"uci": uci, "san": san}), expected)

    def test_ordinary_and_already_full_uci_moves_stay_unchanged(self) -> None:
        self.assertEqual(self.normalise({"uci": "e2e4", "san": "e4"}), "e2e4")
        self.assertEqual(self.normalise({"uci": "e2e1q", "san": "e1=Q+"}), "e2e1q")
        self.assertEqual(self.normalise({"uci": "g1f3", "san": ""}), "g1f3")

    def test_promotion_destination_must_agree_with_san(self) -> None:
        with self.assertRaisesRegex(ValueError, "inconsistent with SAN"):
            self.normalise({"uci": "e2d1", "san": "e1=Q+"})

    def test_engine_replay_and_played_line_matching_use_full_promotion_uci(self) -> None:
        before = search_result_from_output(
            ["info depth 18 multipv 1 score cp 20 pv e2e1q", "bestmove e2e1q"], 5
        )
        after = search_result_from_output(
            ["info depth 18 multipv 1 score cp 20 pv a1a2", "bestmove a1a2"], 5
        )
        engine = FakeEngine([before, after])
        row = synthetic_rows()[0]
        row.update({"uci": "e2e1", "san": "e1=Q+", "_sample_role": "test"})
        record = analyse_row(engine, row, 18)  # type: ignore[arg-type]
        self.assertEqual(engine.prepare_calls[1][0], ["e2e1q"])
        self.assertEqual(record["uci"], "e2e1q")
        self.assertEqual(record["dataset_uci"], "e2e1")
        self.assertEqual(record["local_before"]["played_move"]["uci"], "e2e1q")
        self.assertEqual(local_eval.effective_chesscom_best_uci(record), "e2e1q")


class StockfishRecoveryTests(unittest.TestCase):
    def test_eof_diagnostic_includes_process_return_code(self) -> None:
        class DeadProcess:
            returncode = 17

            def poll(self) -> int:
                return self.returncode

        engine = Stockfish.__new__(Stockfish)
        engine.timeout_seconds = 0.01
        engine._lines = queue.Queue()
        engine._lines.put(None)
        engine._process = DeadProcess()  # type: ignore[assignment]
        with self.assertRaisesRegex(RuntimeError, "return code: 17"):
            engine._read_through("readyok")

    def test_close_never_masks_active_error_and_still_reaps_process(self) -> None:
        class BrokenCloseStream:
            def __init__(self) -> None:
                self.closed = False

            def write(self, _text: str) -> None:
                pass

            def flush(self) -> None:
                pass

            def close(self) -> None:
                self.closed = True
                raise OSError(22, "Invalid argument")

        class RunningProcess:
            def __init__(self) -> None:
                self.returncode: int | None = None
                self.stdin = BrokenCloseStream()
                self.stdout = BrokenCloseStream()
                self.wait_calls: list[int] = []

            def poll(self) -> int | None:
                return self.returncode

            def wait(self, timeout: int) -> int:
                self.wait_calls.append(timeout)
                self.returncode = 0
                return 0

        class FakeReader:
            def __init__(self) -> None:
                self.join_calls: list[int] = []

            def join(self, timeout: int) -> None:
                self.join_calls.append(timeout)

        engine = Stockfish.__new__(Stockfish)
        process = RunningProcess()
        reader = FakeReader()
        engine._process = process  # type: ignore[assignment]
        engine._reader = reader  # type: ignore[assignment]
        with self.assertRaisesRegex(ValueError, "active analysis failure"):
            try:
                raise ValueError("active analysis failure")
            finally:
                engine.close()
        self.assertEqual(process.wait_calls, [10])
        self.assertTrue(process.stdin.closed)
        self.assertTrue(process.stdout.closed)
        self.assertEqual(reader.join_calls, [5])


class CalibrationTests(unittest.TestCase):
    def test_ols_and_robust_fit_recover_chesscom_from_local_cp(self) -> None:
        pairs = [(0.0, 10.0), (100.0, 160.0), (200.0, 310.0)]
        for fit in (regression(pairs), theil_sen(pairs)):
            self.assertAlmostEqual(fit["slope"], 1.5)
            self.assertAlmostEqual(fit["intercept_cp"], 10.0)
            self.assertAlmostEqual(fit["median_absolute_error_cp"], 0.0)
            self.assertAlmostEqual(fit["median_absolute_raw_error_cp"], 60.0)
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
            for label, time_class in (("a", "bullet"), ("a", "blitz"), ("b", "bullet"), ("b", "blitz"))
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


class GreatGapTests(unittest.TestCase):
    def test_cp_gap_is_mover_pov_and_mates_rank_beyond_cp(self) -> None:
        record = {
            "fen_before": "8/8/8/8/8/8/4K3/4k3 b - - 0 1",
            "mover_elo": 2300,
            "local_before": {
                "best_cp_white": -200,
                "best_mate_white": None,
                "second_cp_white": -50,
                "second_mate_white": None,
            },
        }
        gap = gap_for_record(record)
        self.assertEqual(gap["cp"], 150)
        self.assertGreater(gap["ep"], 0)
        record["local_before"] = {
            "best_cp_white": None,
            "best_mate_white": -3,
            "second_cp_white": -100,
            "second_mate_white": None,
        }
        self.assertEqual(gap_for_record(record)["cp"], 6900)

    def test_threshold_metrics_report_both_classes(self) -> None:
        metrics = threshold_metrics([0.20, 0.05], [0.15, 0.01], 0.10)
        self.assertEqual((metrics["tp"], metrics["fn"], metrics["fp"], metrics["tn"]), (1, 1, 1, 1))
        self.assertEqual(metrics["precision"], 0.5)
        self.assertEqual(metrics["balanced_accuracy"], 0.5)


class AnalysisTests(unittest.TestCase):
    def test_report_derives_best_uci_and_fits_public_rows(self) -> None:
        records = [
            {
                "game_id": "1",
                "ply": 1,
                "chesscom_class": "best",
                "time_class": "bullet",
                "mover_elo": 3000,
                "sample_role": "best_stratified",
                "fen_before": "8/8/8/8/8/8/4K3/4k3 w - - 0 1",
                "chesscom": {
                    "uci": "e2e4",
                    "played_is_best": "1",
                    "best_uci": "",
                    "eval_cp_white": "50",
                    "mate_white": "",
                    "best_eval_cp_white": "",
                    "best_mate_white": "",
                    "is_capture": "0",
                    "is_check": "0",
                },
                "local_before": {
                    "best_uci": "e2e4",
                    "best_cp_white": 40,
                    "best_mate_white": None,
                    "lines": [{"uci": "e2e4"}],
                },
                "local_after": {"best_cp_white": 40, "best_mate_white": None},
                "elapsed_ms": 100,
                "completed_utc": "2026-01-01T00:00:00+00:00",
            },
            {
                "game_id": "2",
                "ply": 2,
                "chesscom_class": "mistake",
                "time_class": "bullet",
                "mover_elo": 3000,
                "sample_role": "mistake_stratified",
                "fen_before": "8/8/8/8/8/8/4K3/4k3 w - - 0 1",
                "chesscom": {
                    "uci": "a2a3",
                    "played_is_best": "0",
                    "best_uci": "d2d4",
                    "eval_cp_white": "-100",
                    "mate_white": "",
                    "best_eval_cp_white": "100",
                    "best_mate_white": "",
                    "is_capture": "0",
                    "is_check": "0",
                },
                "local_before": {
                    "best_uci": "d2d4",
                    "best_cp_white": 80,
                    "best_mate_white": None,
                    "lines": [{"uci": "d2d4"}],
                },
                "local_after": {"best_cp_white": -80, "best_mate_white": None},
                "elapsed_ms": 200,
                "completed_utc": "2026-01-01T00:00:01+00:00",
            },
        ]
        source = {
            "labels": {"best": 50, "mistake": 50},
            "time_classes": {"bullet": 100},
            "rating_buckets": {"2700+": 100},
            "tactical": {"quiet": 100},
        }
        report = analyse_records(records, source)
        self.assertEqual(report["rows"], 2)
        self.assertAlmostEqual(report["local_vs_chesscom"]["after_played"]["ols"]["slope"], 1.25)
        self.assertEqual(report["local_vs_chesscom"]["best_uci"]["exact"], 2)
        self.assertEqual(report["local_vs_chesscom"]["best_uci"]["agreement"], 1.0)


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


def training_synthetic_rows() -> list[dict[str, str]]:
    rows: list[dict[str, str]] = []
    for copy in range(6):
        for source in synthetic_rows():
            row = dict(source)
            row["game_id"] = f"copy-{copy}-{source['game_id']}"
            rows.append(row)
    return rows


class TrainingSamplingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.rows = training_synthetic_rows()
        cls.diagnostic = select_sample(cls.rows, seed=20261125)
        cls.excluded = {(row["game_id"], row["ply"]) for row in cls.diagnostic}
        eligible = [row for row in cls.rows if (row["game_id"], row["ply"]) not in cls.excluded]
        cls.quotas = training_label_quotas(eligible)
        cls.first = select_training_sample(cls.rows, cls.excluded)
        cls.second = select_training_sample(cls.rows, cls.excluded, seed=20261126)
        cls.different = select_training_sample(cls.rows, cls.excluded, seed=20261125)

    @staticmethod
    def keys(sample: list[dict[str, str]]) -> list[tuple[str, str]]:
        return [(row["game_id"], row["ply"]) for row in sample]

    def test_training_selection_uses_a_deterministic_new_seed(self) -> None:
        self.assertEqual(self.keys(self.first), self.keys(self.second))
        self.assertNotEqual(self.keys(self.first), self.keys(self.different))

    def test_training_selection_is_6000_disjoint_rows_and_preserves_low_ratings(self) -> None:
        first_keys = set(self.keys(self.first))
        self.assertEqual(len(self.first), 6000)
        self.assertEqual(len(first_keys), 6000)
        self.assertTrue(first_keys.isdisjoint(self.excluded))
        covered = first_keys | self.excluded
        for row in self.rows:
            if int(row["mover_elo"]) < 1500:
                self.assertIn((row["game_id"], row["ply"]), covered)

    def test_training_quotas_cover_every_class_with_a_plain_majority(self) -> None:
        plain_labels = {"best", "excellent", "good", "inaccuracy", "mistake", "blunder", "miss"}
        self.assertEqual(sum(self.quotas.values()), 6000)
        self.assertEqual(sum(self.quotas[label] for label in plain_labels), 5100)
        self.assertEqual(
            {label: self.quotas[label] for label in ("great", "brilliant", "book", "forced")},
            {"great": 360, "brilliant": 180, "book": 180, "forced": 180},
        )
        selected_counts = {
            label: sum(row["chesscom_class"] == label for row in self.first)
            for label in LABEL_QUOTAS
        }
        self.assertEqual(selected_counts, self.quotas)
        self.assertGreater(sum(selected_counts[label] for label in plain_labels), 3000)
        self.assertEqual({row["time_class"] for row in self.first}, {"bullet", "blitz", "rapid"})
        self.assertTrue(any(is_tactical(row) for row in self.first))
        self.assertTrue(any(not is_tactical(row) for row in self.first))


class TrainingRunTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.rows = training_synthetic_rows()
        cls.diagnostic = select_sample(cls.rows, seed=20261125)
        cls.excluded = {(row["game_id"], row["ply"]) for row in cls.diagnostic}
        cls.eligible = [row for row in cls.rows if (row["game_id"], row["ply"]) not in cls.excluded]
        cls.selected = select_training_sample(cls.rows, cls.excluded)

    def parser_args(self, output: Path, exclude: Path) -> object:
        return build_parser().parse_args(
            [
                "run",
                "--profile",
                "training",
                "--input",
                "ignored.csv.gz",
                "--output",
                str(output),
                "--exclude",
                str(exclude),
                "--engine",
                "fake-stockfish",
                "--max-rows",
                "1",
            ]
        )

    def write_exclusion(self, path: Path) -> None:
        path.write_text(
            "".join(
                json.dumps({"game_id": row["game_id"], "ply": int(row["ply"])}) + "\n"
                for row in self.diagnostic
            ),
            encoding="utf-8",
        )

    def run_fake(self, args: object, failures: int = 0) -> list[tuple[str, str]]:
        analysed: list[tuple[str, str]] = []
        self.last_attempts = analysed
        self.created_engines = []
        test_case = self

        class FakeStockfish:
            name = "Fake Stockfish"

            def __init__(self, *_: object) -> None:
                self.pid = 4242 + len(test_case.created_engines)
                self.closed = False
                test_case.created_engines.append(self)

            def close(self) -> None:
                self.closed = True

        def analyse(_engine: object, row: dict[str, str], _depth: int) -> dict[str, object]:
            analysed.append((row["game_id"], row["ply"]))
            if len(analysed) <= failures:
                error_type = getattr(local_eval, "StockfishDiedError", RuntimeError)
                raise error_type("Stockfish stdout closed (return code: -9)")
            return {
                "game_id": row["game_id"],
                "ply": int(row["ply"]),
                "chesscom_class": row["chesscom_class"],
                "elapsed_ms": 1,
            }

        with (
            patch("local_eval.load_source", return_value=self.rows),
            patch("local_eval.Stockfish", FakeStockfish),
            patch("local_eval.analyse_row", side_effect=analyse),
        ):
            run_evaluation(args)  # type: ignore[arg-type]
        return analysed

    def test_training_profile_resumes_without_reanalysing_completed_keys(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "training.jsonl"
            exclude = Path(directory) / "diagnostic.jsonl"
            self.write_exclusion(exclude)
            first = self.run_fake(self.parser_args(output, exclude))
            second = self.run_fake(self.parser_args(output, exclude))
            self.assertEqual(first, [(self.selected[0]["game_id"], self.selected[0]["ply"])])
            self.assertEqual(second, [(self.selected[1]["game_id"], self.selected[1]["ply"])])
            self.assertEqual(len(load_completed_keys(output)), 2)

    def test_engine_death_restarts_and_retries_current_row_without_duplicate_append(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "training.jsonl"
            exclude = Path(directory) / "diagnostic.jsonl"
            self.write_exclusion(exclude)
            completed = self.selected[0]
            current = self.selected[1]
            append_jsonl_record(
                output,
                {"game_id": completed["game_id"], "ply": int(completed["ply"]), "elapsed_ms": 1},
            )
            attempts = self.run_fake(self.parser_args(output, exclude), failures=1)
            current_key = (current["game_id"], current["ply"])
            self.assertEqual(attempts, [current_key, current_key])
            self.assertEqual(len(self.created_engines), 2)
            self.assertTrue(self.created_engines[0].closed)
            self.assertEqual(len(output.read_text(encoding="utf-8").splitlines()), 2)
            self.assertEqual(
                load_completed_keys(output),
                {(completed["game_id"], completed["ply"]), current_key},
            )

    def test_repeated_engine_death_fails_after_three_consecutive_restarts(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "training.jsonl"
            exclude = Path(directory) / "diagnostic.jsonl"
            self.write_exclusion(exclude)
            completed = self.selected[0]
            append_jsonl_record(
                output,
                {"game_id": completed["game_id"], "ply": int(completed["ply"]), "elapsed_ms": 1},
            )
            with self.assertRaisesRegex(RuntimeError, "after 3 consecutive restarts"):
                self.run_fake(self.parser_args(output, exclude), failures=100)
            current = self.selected[1]
            self.assertEqual(
                self.last_attempts,
                [(current["game_id"], current["ply"])] * 4,
            )
            self.assertEqual(len(self.created_engines), 4)
            self.assertEqual(len(output.read_text(encoding="utf-8").splitlines()), 1)

    def test_training_summary_records_quotas_exclusion_and_raking(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "training.jsonl"
            exclude = Path(directory) / "diagnostic.jsonl"
            self.write_exclusion(exclude)
            self.run_fake(self.parser_args(output, exclude))
            summary = json.loads(summary_path_for(output).read_text(encoding="utf-8"))
            self.assertEqual(summary["profile"], "training")
            self.assertEqual(summary["seed"], 20261126)
            self.assertEqual(summary["label_quotas"], training_label_quotas(self.eligible))
            self.assertEqual(summary["exclusion"], {"path": str(exclude), "rows": 600})
            self.assertEqual(summary["source_counts"], summary["raking"]["eligible_corpus_counts"])
            self.assertEqual(
                summary["low_rating_preservation"],
                {"source": 66, "excluded": 66, "selected": 0, "covered": 66},
            )

    def test_training_profile_refuses_to_overwrite_the_excluded_diagnostic(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            diagnostic = Path(directory) / "diagnostic.jsonl"
            self.write_exclusion(diagnostic)
            args = self.parser_args(diagnostic, diagnostic)
            with self.assertRaisesRegex(ValueError, "must differ"):
                run_evaluation(args)  # type: ignore[arg-type]


if __name__ == "__main__":
    unittest.main()
