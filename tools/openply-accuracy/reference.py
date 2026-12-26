#!/usr/bin/env python3
"""Compare OpenPly's accuracies with Chess.com's and refit the Chess.com-style formula (needs numpy).

    cargo build --release -p openply-parity --example accuracy_replay
    python tools/openply-accuracy/reference.py CORPUS --replay TARGET/release/examples/accuracy_replay

CORPUS is what `sample_low_rated.py finalize` and `evaluate.py` leave behind: one folder per game with
game.json, evals.json and accuracy.json. Nothing is fetched and no engine runs. `--fit` also searches
the three constants; use it on development games only. See docs/accuracy-chesscom.md.
"""
import argparse
import json
from pathlib import Path
import subprocess

import numpy as np

K, DECAY, MAX_PENALTY = 0.003, 5.0, 200.0
FREE = {"book", "best", "great", "brilliant"}
ROOT = Path(__file__).resolve().parents[2]


def units(source=ROOT / "crates/openply-analysis/src/chesscom.rs"):
    """The Stockfish to Chess.com centipawn table, read from the Rust source."""
    text = source.read_text(encoding="utf-8").split("const UNITS")[1].split("= [", 1)[1].split("];")[0]
    values = [float(v) for v in text.replace("(", " ").replace(")", " ").replace(",", " ").split()]
    return np.array(values).reshape(-1, 2)


def win_chance(score, k, table):
    if score["kind"] == "mate":
        return float(score["value"] > 0)
    cp = np.copysign(np.interp(abs(score["value"]), table[:, 0], table[:, 1]), score["value"])
    return 1 / (1 + np.exp(-k * cp))


def predict(plies, table, k=K, decay=DECAY, most=MAX_PENALTY):
    """The formula of openply-analysis/accuracy.rs for one player's moves."""
    lost = [0.0 if p["class"] in FREE else
            max(0.0, win_chance(p["before"], k, table) - win_chance(p["after"], k, table))
            for p in plies if p["class"] != "forced"]
    if not lost:
        return None
    return max(0.0, 100 - most * float(np.mean(1 - np.exp(-decay * np.array(lost)))))


def load(corpus, replay):
    cases, reference = [], {}
    for folder in sorted(p for p in corpus.iterdir() if (p / "evals.json").exists()):
        game, evals, accuracy = (json.loads((folder / f"{name}.json").read_text(encoding="utf-8"))
                                 for name in ("game", "evals", "accuracy"))
        cases.append(json.dumps({"name": folder.name, "game": game, "evals": evals}))
        reference[folder.name] = accuracy.get("accuracies", accuracy)
    done = subprocess.run([str(replay)], input="\n".join(cases), encoding="utf-8",
                          stdout=subprocess.PIPE, check=True)
    sides = []
    for row in map(json.loads, done.stdout.splitlines()):
        for side in ("white", "black"):
            if row["chesscom"][side]["overall"] is not None:
                sides.append({"reference": reference[row["name"]][side],
                              "chesscom": row["chesscom"][side]["overall"],
                              "lichess": row["lichess"][side]["overall"],
                              "plies": [p for p in row["plies"] if p["white"] == (side == "white")]})
    return sides


def summary(predicted, reference):
    error = np.array(predicted) - np.array(reference)
    return {"players": len(error), "mean_error": round(float(error.mean()), 2),
            "mean_absolute_error": round(float(abs(error).mean()), 2),
            "correlation": round(float(np.corrcoef(predicted, reference)[0, 1]), 3)}


def fit(sides, table):
    """Coarse grid by squared error. The optimum is flat, so finer steps mean nothing."""
    reference = np.array([s["reference"] for s in sides])
    grid = [(k, d, m) for k in (0.002, 0.0025, 0.003, 0.0035, 0.004) for d in (4.0, 5.0, 6.0)
            for m in (180.0, 200.0, 220.0)]
    return min(grid, key=lambda c: float(np.mean(
        (np.array([predict(s["plies"], table, *c) for s in sides]) - reference) ** 2)))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--replay", type=Path, required=True)
    parser.add_argument("--fit", action="store_true")
    args = parser.parse_args()
    sides = load(args.corpus, args.replay)
    for method in ("chesscom", "lichess"):
        print(method, json.dumps(summary([s[method] for s in sides], [s["reference"] for s in sides])))
    if args.fit:
        print("k, decay, maximum penalty:", *fit(sides, units()))


if __name__ == "__main__":
    main()
