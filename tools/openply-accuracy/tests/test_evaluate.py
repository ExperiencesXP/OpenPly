"""evaluate.py keeps going past a failed game and retries it once at the end."""

from __future__ import annotations

import json
import os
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
(game / "evals.json").write_text(json.dumps({"positions": [1, 2, 3]}))
'''


class EvaluateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.corpus = root / "corpus"
        for name in ("a", "b", "c"):
            game = self.corpus / name
            game.mkdir(parents=True)
            (game / "game.json").write_text("{}", encoding="utf-8")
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
        self.work = root / "work"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_with(self, fail_once: str, fail_always: str) -> dict:
        (self.bin_dir / "fail_once.txt").write_text(fail_once, encoding="utf-8")
        (self.bin_dir / "fail_always.txt").write_text(fail_always, encoding="utf-8")
        return evaluate.evaluate(self.corpus, self.parity, Path("stockfish"), self.work)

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
        self.assertFalse((self.work / "current").exists())

    def test_a_game_that_fails_twice_is_reported_and_left_for_the_next_run(self) -> None:
        summary = self.run_with(fail_once="", fail_always="a")
        self.assertEqual(sorted(summary["completed_games"]), ["b", "c"])
        self.assertEqual(summary["failed_games"], ["a"])
        self.assertEqual(self.attempts("a"), 2)
        self.assertFalse((self.corpus / "a" / "evals.json").exists())


if __name__ == "__main__":
    unittest.main()
