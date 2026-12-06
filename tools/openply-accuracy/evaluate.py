#!/usr/bin/env python3
"""Resumable depth-18 MultiPV-3 evaluation without persisting label stubs.

openply-parity eval currently discovers games by labels.json. This wrapper gives
it one temporary staging game at a time, moves each completed evals.json into the
real corpus, and removes the staging directory. The corpus itself never needs a
labels.json file.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

import chess


def corpus_games(corpus: Path) -> list[Path]:
    return sorted(
        (path for path in corpus.iterdir() if path.is_dir()
         and (path / "game.json").is_file() and (path / "accuracy.json").is_file()),
        key=lambda path: path.name,
    )


def link_or_copy(source: Path, destination: Path) -> None:
    try:
        os.link(source, destination)
    except OSError:
        shutil.copyfile(source, destination)


def checked_evals(game_file: Path, eval_file: Path, request: dict, *, cached: bool) -> dict:
    """Replay the game so short MultiPV lists and empty terminal positions are unambiguous."""
    game = json.loads(game_file.read_bytes())
    data = json.loads(eval_file.read_bytes())
    if cached and data.get("evaluation_request") != request:
        raise ValueError("missing or different evaluation request")
    moves = game["moves"]
    positions = data["positions"]
    if (data["game_id"] != game["id"] or data["profile"]["threads"] != request["threads"]
            or not isinstance(positions, list) or len(positions) != len(moves) + 1):
        raise ValueError("game, thread count or position count mismatch")

    board = chess.Board(game.get("initial_fen") or chess.STARTING_FEN)
    for ply, position in enumerate(positions):
        if ply:
            board.push_uci(moves[ply - 1]["uci"])
        legal = {move.uci() for move in board.legal_moves}
        lines = position["lines"]
        if (position["fen"] != board.fen() or not isinstance(lines, list)
                or len(lines) != min(request["multipv"], len(legal))):
            raise ValueError(f"position or MultiPV mismatch at ply {ply}")
        expected_depth = request["depth"] if legal else 0
        if position["depth"] != expected_depth:
            raise ValueError(f"position depth mismatch at ply {ply}")
        for line in lines:
            uci = line["uci"]
            score = line["score"]
            if (uci not in legal or line["depth"] != expected_depth
                    or not isinstance(line["pv"], list) or line["pv"][:1] != [uci]
                    or score["kind"] not in ("cp", "mate") or type(score["value"]) is not int):
                raise ValueError(f"invalid evaluation line at ply {ply}")
            legal.remove(uci)
    return data


# A corrupt result belongs to one game. File access errors still surface to the caller.
INVALID_RESULT = (ValueError, KeyError, TypeError, AttributeError, IndexError)


def evaluate(corpus: Path, parity_bin: Path, engine: Path, work_root: Path,
             depth: int = 18, multipv: int = 3, threads: int = 2,
             limit: int | None = None, timeout: float | None = 3600.0) -> dict:
    games = corpus_games(corpus)
    if depth < 1 or multipv < 1 or threads not in (1, 2):
        raise ValueError("depth and multipv must be positive and threads must be 1 or 2")
    if timeout is not None and timeout <= 0:
        raise ValueError("timeout must be positive seconds")
    with engine.open("rb") as binary:
        engine_hash = hashlib.file_digest(binary, "sha256").hexdigest()
    request = dict(depth=depth, multipv=multipv, threads=threads, engine_sha256=engine_hash)
    pending = []
    for game_dir in games:
        try:
            checked_evals(game_dir / "game.json", game_dir / "evals.json", request, cached=True)
        except (FileNotFoundError, *INVALID_RESULT):
            pending.append(game_dir)
    already_done = len(games) - len(pending)
    if limit is not None:
        pending = pending[:limit]
    work_root.mkdir(parents=True, exist_ok=True)
    completed = []
    failed: list[str] = []

    def run_one(game_dir: Path, label: str) -> bool:
        with tempfile.TemporaryDirectory(dir=work_root) as stage:
            stage_root = Path(stage)
            stage_game = stage_root / game_dir.name
            stage_game.mkdir(parents=True)
            link_or_copy(game_dir / "game.json", stage_game / "game.json")
            (stage_game / "labels.json").write_text("{}\n", encoding="utf-8")
            command = [
                str(parity_bin), "eval", str(stage_root),
                "--depth", str(depth), "--multipv", str(multipv),
                "--threads", str(threads), "--engine", str(engine),
            ]
            print(f"corpus-eval [{label}] {game_dir.name}", flush=True)
            try:
                # A stalled engine must not hang the corpus run forever: give up on this game,
                # like any other failure, and let the end-of-run retry have one more go.
                result = subprocess.run(command, timeout=timeout)
            except subprocess.TimeoutExpired:
                print(f"corpus-eval timed out {game_dir.name} after {timeout} s", flush=True)
                return False
            staged_evals = stage_game / "evals.json"
            if result.returncode != 0 or not staged_evals.is_file():
                # One bad game (an engine crash, a stall) must not stop the corpus run: record it
                # and retry it once after every other game.
                print(f"corpus-eval failed {game_dir.name}: exit {result.returncode}", flush=True)
                return False
            try:
                data = checked_evals(stage_game / "game.json", staged_evals, request, cached=False)
            except INVALID_RESULT as error:
                print(f"corpus-eval invalid {game_dir.name}: {error}", flush=True)
                return False
            data["evaluation_request"] = request
            # Put the temporary file on the destination filesystem for atomic replacement.
            with tempfile.NamedTemporaryFile(dir=game_dir, delete=False) as output:
                temp = Path(output.name)
            try:
                temp.write_text(json.dumps(data) + "\n", encoding="utf-8")
                os.replace(temp, game_dir / "evals.json")
            finally:
                temp.unlink(missing_ok=True)
            positions = len(data["positions"])
            completed.append(game_dir.name)
            print(f"corpus-eval wrote {game_dir.name}: {positions} positions", flush=True)
            return True

    retry = []
    for index, game_dir in enumerate(pending, 1):
        if not run_one(game_dir, f"{index}/{len(pending)}"):
            retry.append(game_dir)
    for index, game_dir in enumerate(retry, 1):
        if not run_one(game_dir, f"retry {index}/{len(retry)}"):
            failed.append(game_dir.name)
    summary = {
        "corpus_games": len(games),
        "previously_evaluated": already_done,
        "evaluated_this_run": len(completed),
        "completed_games": completed,
        "remaining_games": len(games) - already_done - len(completed),
        "failed_games": failed,
        "depth": depth,
        "multipv": multipv,
        "threads": threads,
    }
    print("corpus-eval-summary " + json.dumps(summary, sort_keys=True), flush=True)
    return summary


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--parity-bin", type=Path, required=True)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--work-root", type=Path, required=True)
    parser.add_argument("--depth", type=int, default=18)
    parser.add_argument("--multipv", type=int, default=3)
    parser.add_argument("--threads", type=int, default=2)
    parser.add_argument("--limit", type=int)
    parser.add_argument("--timeout", type=float, default=3600.0,
                        help="seconds allowed per game before it counts as failed (default 3600)")
    args = parser.parse_args()
    summary = evaluate(args.corpus, args.parity_bin, args.engine, args.work_root,
                       args.depth, args.multipv, args.threads, args.limit,
                       args.timeout)
    if summary["failed_games"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
