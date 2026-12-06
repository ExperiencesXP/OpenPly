"""evaluate.py keeps going past a failed game and retries it once at the end."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import evaluate  # noqa: E402

# A stand-in for openply-parity: `eval <stage_root> ...` writes evals.json for the one staged game,
# except that games listed in FAIL_ONCE fail on their first attempt and games in FAIL_ALWAYS never
# succeed. Attempts are counted in marker files next to the script.
FAKE = r'''
import json, sys
from pathlib import Path
here = Path(__file__).parent
stage = Path(sys.argv[2])
game = next(p for p in stage.iterdir() if p.is_dir())
marker = here / f"{game.name}.attempts"
attempts = int(marker.read_text()) + 1 if marker.exists() else 1
marker.write_text(str(attempts))
fail_once = (here / "fail_once.txt").read_text().split()
fail_always = (here / "fail_always.txt").read_text().split()
if game.name in fail_always or (game.name in fail_once and attempts == 1):
    sys.exit(1)
if (here / f"{game.name}.hang").exists() and attempts == 1:
    import time
    time.sleep(60)
import chess
def option(name):
    return int(sys.argv[sys.argv.index(name) + 1])
record = json.loads((game / "game.json").read_text())
board = chess.Board(record.get("initial_fen") or chess.STARTING_FEN)
positions = []
for move in [None, *record["moves"]]:
    if move:
        board.push_uci(move["uci"])
    moves = list(board.legal_moves)[:option("--multipv")]
    lines = [{"uci": m.uci(), "pv": [m.uci()], "depth": option("--depth"),
              "score": {"kind": "cp", "value": 0}} for m in moves]
    positions.append({"fen": board.fen(), "depth": option("--depth") if lines else 0, "lines": lines})
output = {"game_id": record["id"], "profile": {"threads": option("--threads")}, "positions": positions}
if (here / f"{game.name}.bad").exists():
    output = {}
(game / "evals.json").write_text(json.dumps(output))
'''


class EvaluateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.corpus = root / "corpus"
        for name in ("a", "b", "c"):
            game = self.corpus / name
            game.mkdir(parents=True)
            record = {"id": name, "moves": [{"uci": "e2e4"}, {"uci": "e7e5"}]}
            (game / "game.json").write_text(json.dumps(record), encoding="utf-8")
            (game / "accuracy.json").write_text("{}", encoding="utf-8")
        self.bin_dir = root / "bin"
        self.bin_dir.mkdir()
        (self.bin_dir / "fake_parity.py").write_text(FAKE, encoding="utf-8")
        if os.name == "nt":
            self.parity = self.bin_dir / "fake_parity.cmd"
            self.parity.write_text(
                f'@"{sys.executable}" "%~dp0fake_parity.py" %*\r\n', encoding="utf-8")
        else:
            self.parity = self.bin_dir / "fake_parity"
            self.parity.write_text(
                f'#!/bin/sh\nexec "{sys.executable}" "$(dirname "$0")/fake_parity.py" "$@"\n',
                encoding="utf-8")
            self.parity.chmod(0o755)
        self.engine = root / "stockfish"
        self.engine.write_bytes(b"fake engine")
        self.work = root / "work"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_with(self, fail_once: str, fail_always: str) -> dict:
        (self.bin_dir / "fail_once.txt").write_text(fail_once, encoding="utf-8")
        (self.bin_dir / "fail_always.txt").write_text(fail_always, encoding="utf-8")
        return evaluate.evaluate(self.corpus, self.parity, self.engine, self.work)

    def attempts(self, name: str) -> int:
        return int((self.bin_dir / f"{name}.attempts").read_text())

    def test_a_failed_game_does_not_stop_the_run_and_is_retried_once(self) -> None:
        summary = self.run_with(fail_once="b", fail_always="")
        self.assertEqual(sorted(summary["completed_games"]), ["a", "b", "c"])
        self.assertEqual(summary["failed_games"], [])
        self.assertEqual(self.attempts("b"), 2)
        self.assertEqual(self.attempts("c"), 1)
        for name in ("a", "b", "c"):
            evals = json.loads((self.corpus / name / "evals.json").read_text(encoding="utf-8"))
            self.assertEqual(len(evals["positions"]), 3)
        self.assertEqual(list(self.work.iterdir()), [])

    def test_a_game_that_fails_twice_is_reported_and_left_for_the_next_run(self) -> None:
        summary = self.run_with(fail_once="", fail_always="a")
        self.assertEqual(sorted(summary["completed_games"]), ["b", "c"])
        self.assertEqual(summary["failed_games"], ["a"])
        self.assertEqual(self.attempts("a"), 2)
        self.assertFalse((self.corpus / "a" / "evals.json").exists())

    def test_a_stalled_game_times_out_and_is_retried(self) -> None:
        (self.bin_dir / "fail_once.txt").write_text("", encoding="utf-8")
        (self.bin_dir / "fail_always.txt").write_text("", encoding="utf-8")
        (self.bin_dir / "b.hang").write_text("", encoding="utf-8")
        summary = evaluate.evaluate(self.corpus, self.parity, self.engine, self.work, timeout=2.0)
        self.assertEqual(sorted(summary["completed_games"]), ["a", "b", "c"])
        self.assertEqual(summary["failed_games"], [])
        self.assertEqual(self.attempts("b"), 2)
        with self.assertRaises(ValueError):
            evaluate.evaluate(self.corpus, self.parity, self.engine, self.work, timeout=0)

    def test_real_parity_fixture_includes_forced_moves_and_checkmate(self) -> None:
        fixture = Path(__file__).resolve().parents[3] / "spec" / "parity" / "kjsdiweh"
        result = evaluate.checked_evals(fixture / "game.json", fixture / "evals.json",
                                        dict(depth=24, multipv=3, threads=2), cached=False)
        self.assertEqual(result["positions"][-1]["lines"], [])
        self.assertTrue(any(len(position["lines"]) == 1 for position in result["positions"]))

    def test_cache_validation_and_changed_request(self) -> None:
        self.run_with("", "")
        self.assertEqual(self.run_with("", "")["previously_evaluated"], 3)
        for name, content in (("a", "{}"), ("b", '{"positions":')):
            (self.corpus / name / "evals.json").write_text(content)
        path = self.corpus / "c" / "evals.json"
        data = json.loads(path.read_text())
        data["positions"][1]["fen"] = data["positions"][0]["fen"]
        path.write_text(json.dumps(data))
        self.assertEqual(self.run_with("", "")["evaluated_this_run"], 3)
        for depth, multipv in ((19, 3), (19, 2)):
            summary = evaluate.evaluate(self.corpus, self.parity, self.engine, self.work,
                                        depth=depth, multipv=multipv)
            self.assertEqual(summary["evaluated_this_run"], 3)
            self.assertEqual(summary["failed_games"], [])

    def test_malformed_staged_result_is_retried_without_replacing_previous_file(self) -> None:
        (self.bin_dir / "a.bad").touch()
        previous = self.corpus / "a" / "evals.json"
        previous.write_text("{}")
        summary = self.run_with("", "")
        self.assertEqual(summary["failed_games"], ["a"])
        self.assertEqual(summary["completed_games"], ["b", "c"])
        self.assertEqual(self.attempts("a"), 2)
        self.assertEqual(previous.read_text(), "{}")

    def test_cli_reports_partial_failure_and_successful_resume(self) -> None:
        (self.bin_dir / "fail_once.txt").write_text("")
        failures = self.bin_dir / "fail_always.txt"
        failures.write_text("a")
        args = [sys.executable, evaluate.__file__, "--corpus", self.corpus, "--work-root", self.work,
                "--parity-bin", self.parity, "--engine", self.engine]
        for expected_status, failed in ((1, ["a"]), (0, [])):
            result = subprocess.run(args, capture_output=True, text=True)
            self.assertEqual(result.returncode, expected_status, result.stderr)
            summary = json.loads(result.stdout.splitlines()[-1].removeprefix("corpus-eval-summary "))
            self.assertEqual(summary["failed_games"], failed)
            failures.write_text("")


if __name__ == "__main__":
    unittest.main()
