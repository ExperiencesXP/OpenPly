#!/usr/bin/env python3
"""Resumable depth-18 MultiPV-3 evaluation without persisting label stubs.

openply-parity eval currently discovers games by labels.json. This wrapper gives
it one temporary staging game at a time, moves each completed evals.json into the
real corpus, and removes the staging directory. The corpus itself never needs a
labels.json file.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
from pathlib import Path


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


def evaluate(corpus: Path, parity_bin: Path, engine: Path, work_root: Path,
             depth: int = 18, multipv: int = 3, threads: int = 2,
             limit: int | None = None) -> dict:
    games = corpus_games(corpus)
    already_done = [path for path in games if (path / "evals.json").is_file()]
    pending = [path for path in games if path not in already_done]
    if limit is not None:
        pending = pending[:limit]
    work_root.mkdir(parents=True, exist_ok=True)
    completed = []
    failed: list[str] = []

    def run_one(game_dir: Path, label: str) -> bool:
        stage_root = work_root / "current"
        if stage_root.exists():
            shutil.rmtree(stage_root)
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
            result = subprocess.run(command)
            staged_evals = stage_game / "evals.json"
            if result.returncode != 0 or not staged_evals.is_file():
                # One bad game (an engine crash, a stall) must not stop the corpus run: record it
                # and retry it once after every other game.
                print(f"corpus-eval failed {game_dir.name}: exit {result.returncode}", flush=True)
                return False
            with staged_evals.open(encoding="utf-8") as source:
                positions = len(json.load(source).get("positions", []))
            os.replace(staged_evals, game_dir / "evals.json")
            completed.append(game_dir.name)
            print(f"corpus-eval wrote {game_dir.name}: {positions} positions", flush=True)
            return True
        finally:
            if stage_root.exists():
                shutil.rmtree(stage_root)

    retry = []
    for index, game_dir in enumerate(pending, 1):
        if not run_one(game_dir, f"{index}/{len(pending)}"):
            retry.append(game_dir)
    for index, game_dir in enumerate(retry, 1):
        if not run_one(game_dir, f"retry {index}/{len(retry)}"):
            failed.append(game_dir.name)
    summary = {
        "corpus_games": len(games),
        "previously_evaluated": len(already_done),
        "evaluated_this_run": len(completed),
        "completed_games": completed,
        "remaining_games": len(games) - len(already_done) - len(completed),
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
    args = parser.parse_args()
    evaluate(args.corpus, args.parity_bin, args.engine, args.work_root,
             args.depth, args.multipv, args.threads, args.limit)


if __name__ == "__main__":
    main()
