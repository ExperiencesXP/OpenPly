"""Refit grading knobs on the frozen development subset (Python 3.12, standard library only).

The openply-grading-15 band and curve fit, reproducible from the repository:

    cargo build --release -p openply-analysis --example parity_sweep
    python tools/openply-parity/tools/fit_bands.py score            # shipped defaults
    python tools/openply-parity/tools/fit_bands.py fit              # coordinate descent, all games
    python tools/openply-parity/tools/fit_bands.py folds            # fit one half, score the other
    python tools/openply-parity/tools/fit_bands.py score --set mistake_max_ep=0.28

Data: spec/grading/obf-dev-subset-games.json.gz, 120 open-brilly-finder development games
(never the held-out split) with Stockfish 18 depth-18 MultiPV-3 evaluations made like the held-out
fixture (tools/openply-parity/colab/dev_evals.ipynb). The objective is the mean of overall
agreement and macro-F1 over the 11 chess.com classes: agreement alone trades rare classes away.

Do not score candidate settings on the held-out games while tuning: that sample is for one final
check (docs/review-spec.md section 3.9).
"""
import argparse
import collections
import gzip
import json
from pathlib import Path
import random
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[3]
FIXTURE = ROOT / "spec/grading/obf-dev-subset-games.json.gz"
SWEEP = ROOT / "target/release/examples/parity_sweep"
GRID = {
    "scale_cp": [90, 100, 110, 120, 130, 140, 160],
    "core_weight": [0.6, 0.7, 0.75, 0.8, 0.85, 0.9, 1.0],
    "tail_scale_cp": [2200, 3300, 5000, 10000, 15000],
    "rating_scale_per_100": [0, 0.035, 0.05, 0.07, 0.1],
    "step_weight": [0, 0.06, 0.12, 0.2, 0.3],
    "excellent_decided_max_ep": [0.02, 0.03, 0.04, 0.05],
    "best_tie_root_cp": [-1, 0, 5, 10, 15],
    "engine_cp_scale": [0.8, 0.9, 1.0, 1.1, 1.2],
    "best_raw_tolerance_cp": [-1, 0, 2, 5, 8, 12, 20],
    "excellent_max_ep": [0.015, 0.02, 0.025, 0.03, 0.035, 0.04],
    "good_max_ep": [0.03, 0.04, 0.05, 0.06, 0.07],
    "inaccuracy_max_ep": [0.06, 0.07, 0.08, 0.1, 0.12],
    "mistake_max_ep": [0.16, 0.2, 0.24, 0.28, 0.32, 0.36, 0.42],
}


def unpack(work):
    """Write the fixture as a parity_sweep game corpus; return the case names."""
    data = json.loads(gzip.decompress(FIXTURE.read_bytes()))
    return write_cases(work, data["cases"])


def write_cases(work, cases):
    names = []
    for case in cases:
        folder = work / case["name"]
        folder.mkdir(parents=True)
        (folder / "game.json").write_text(json.dumps(case["game"]), encoding="utf-8")
        (folder / "evals.json").write_text(json.dumps(case["evals"]), encoding="utf-8")
        moves = {}
        for ply, label in case["labels"].items():
            ply = int(ply)
            row = moves.setdefault((ply + 1) // 2, {"move": (ply + 1) // 2, "white": None, "black": None})
            row["white" if ply % 2 else "black"] = label
        (folder / "labels.json").write_text(
            json.dumps({"source": "chesscom", "moves": [moves[k] for k in sorted(moves)]}), encoding="utf-8")
        names.append(case["name"])
    return names


def subset(work, names, label):
    """A folder of symlinks to some of the unpacked games."""
    folder = work / label
    folder.mkdir()
    for name in names:
        (folder / name).symlink_to(work / "all" / name)
    return folder


def evaluate(root, fixed):
    """Agreement, macro-F1 and per-class F1 for one setting, from parity_sweep's detail output."""
    cmd = [str(SWEEP), "--root", str(root), "--detail", "--plies"]
    for knob, value in fixed.items():
        cmd += ["--set", f"{knob}={value}"]
    out = subprocess.run(cmd, capture_output=True, text=True, check=True).stdout
    detail = out.split("best setting:")[1]
    hits, support, called = {}, {}, collections.Counter()
    for m in re.finditer(r"^\s+(\w+)\s+(\d+)/(\d+)\s+[\d.]+%$", detail, re.M):
        hits[m[1]], support[m[1]] = int(m[2]), int(m[3])
    for m in re.finditer(r"^\s+\S+\s+\d+\s+\S+\s+(\w+)\s+-> (\w+)$", detail, re.M):
        called[m[2]] += 1
    for name, hit in hits.items():
        called[name] += hit
    accuracy = 100 * sum(hits.values()) / sum(support.values())
    f1 = {name: 200 * hits[name] / (support[name] + called[name]) for name in support}
    macro = sum(f1.values()) / len(f1)
    return {"accuracy": accuracy, "macro_f1": macro, "objective": (accuracy + macro) / 2, "f1": f1}


def descend(root, fixed, grid, log=print):
    """Coordinate descent on the objective; a knob moves only for a strict improvement."""
    fixed = dict(fixed)
    current = evaluate(root, fixed)
    for round_ in range(3):
        moved = False
        for knob, values in grid.items():
            for value in values:
                if fixed.get(knob) == value:
                    continue
                trial = evaluate(root, {**fixed, knob: value})
                if trial["objective"] > current["objective"] + 0.01:
                    fixed[knob], current, moved = value, trial, True
            log(f"round {round_} {knob}={fixed.get(knob, 'default')} "
                f"agreement {current['accuracy']:.2f} macro-F1 {current['macro_f1']:.2f}")
        if not moved:
            break
    return fixed, current


def show(label, result):
    print(f"{label}: agreement {result['accuracy']:.2f}%, macro-F1 {result['macro_f1']:.2f}%")
    print("  F1 " + ", ".join(f"{k} {v:.1f}" for k, v in sorted(result["f1"].items())))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["score", "fit", "folds"])
    parser.add_argument("--set", action="append", default=[], metavar="KNOB=VALUE",
                        help="fixed override (repeatable); fits start from these")
    parser.add_argument("--grid", type=Path, help="JSON object of knob -> candidate values")
    args = parser.parse_args()
    if not SWEEP.is_file():
        raise SystemExit(f"{SWEEP} is missing: cargo build --release -p openply-analysis --example parity_sweep")
    fixed = {k: float(v) for k, v in (item.split("=", 1) for item in args.set)}
    grid = json.loads(args.grid.read_text()) if args.grid else GRID
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        names = unpack(work / "all")
        everything = work / "all"
        if args.command == "score":
            show("development subset", evaluate(everything, fixed))
        elif args.command == "fit":
            show("start", evaluate(everything, fixed))
            best, result = descend(everything, fixed, grid)
            show("fitted", result)
            print("settings:", json.dumps(best))
        else:
            shuffled = sorted(names)
            random.Random(7).shuffle(shuffled)
            halves = {"A": subset(work, shuffled[1::2], "A"), "B": subset(work, shuffled[::2], "B")}
            for train, test in (("A", "B"), ("B", "A")):
                best, _ = descend(halves[train], fixed, grid, log=lambda _: None)
                before, after = evaluate(halves[test], fixed), evaluate(halves[test], best)
                print(f"fit on {train}, score {test}: agreement {before['accuracy']:.2f} -> {after['accuracy']:.2f}, "
                      f"macro-F1 {before['macro_f1']:.2f} -> {after['macro_f1']:.2f}  {json.dumps(best)}")


if __name__ == "__main__":
    main()
