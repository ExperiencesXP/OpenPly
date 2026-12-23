"""Score frozen grading-17 experiments and audit the benchmark's main disagreements.

Build the grading_trials and parity_sweep examples in release mode first.
Only use complete labels for all-class scores. No engine or network access.
"""
import argparse
from collections import Counter, defaultdict
import csv
import gzip
import io
import json
import math
from pathlib import Path
import subprocess
import tempfile

import benchmark
import chesscom_curve
import fit_bands
import later_reviews
import obf_heldout

TRIALS = {"threat": ("brilliant",), "shared": ("mistake",), "damage": ("miss", "blunder")}
PAIRS = {
    "brilliant": ("best", "excellent"), "best": ("brilliant",),
    "mistake": ("inaccuracy", "miss", "blunder"),
    "inaccuracy": ("mistake", "miss"), "excellent": ("mistake",),
    "miss": ("mistake",), "blunder": ("mistake", "miss"),
}


def replay(cases):
    binary = benchmark.ROOT / "target/release/examples/grading_trials"
    out = subprocess.check_output([binary], input=json.dumps(cases), text=True)
    rows = list(csv.DictReader(io.StringIO(out)))
    if len(rows) != sum(len(c["game"]["moves"]) for c in cases):
        raise ValueError("incomplete trial replay")
    return rows


def scores(rows, rule):
    return benchmark.metrics([dict(expected=r["expected"], predicted=r[rule]) for r in rows])


def compare(rows):
    base = scores(rows, "baseline")
    result = {"total": len(rows), "baseline": base["matched"]}
    for trial, targets in TRIALS.items():
        new = scores(rows, trial)
        changes = {}
        for name, old in base["classes"].items():
            after = new["classes"][name]
            if old != after or name in targets:
                changes[name] = [old["f1"], after["f1"]]
        result[trial] = dict(matched=new["matched"], f1=changes,
                             changed=sum(r[trial] != r["baseline"] for r in rows))
    return result


def reference_games(path):
    if obf_heldout.sha256(path) != obf_heldout.LABELS_SHA:
        raise ValueError("wrong Game Review table")
    games = defaultdict(list)
    with gzip.open(path, "rt", encoding="utf-8") as source:
        for row in csv.DictReader(source):
            if obf_heldout.fnv(row["game_id"]) % 5 == 0:
                games[row["game_id"]].append(chesscom_curve.parse_row(row))
    return {f"obf-heldout-{i:03d}": games[key] for i, key in enumerate(sorted(games, key=int), 1)}


def loss(row, curve):
    # Reference scores already use Chess.com's centipawns. Mate scores have no CP equivalent.
    def ep(cp):
        return math.copysign(later_reviews.interpolate(curve, abs(cp)), cp)

    if row["best"] is None or row["after"] is None:
        return None
    return max(0, ep(row["best"]) - ep(row["after"]))


def cause(row, ref, ref_loss, ref_gift):
    """First diagnostic to inspect, not proof of the reference engine's reasoning."""
    f, checks = row["facts"], row["checks"]
    pair = {row["expected"], row["predicted"]}
    if "brilliant" in pair:
        if not checks["sacrifice"]:
            return "fact"
        if f["first"] != ref["best_played"]:
            return "engine"
        return "fact" if row["predicted"] == "brilliant" else "threshold"
    if ref_loss is None or f["mate_change"]:
        return "engine" if (ref_loss is None) != bool(f["mate_change"]) else "threshold"
    if row["predicted"] == "mistake" and f["loss"] <= 0.10 + 1e-9:
        return "fact"  # the material override, even though the EP band is lower
    if "miss" in pair and ref_gift is not None and (ref_gift >= .10 - 1e-9) != (f["gift"] >= .10 - 1e-9):
        return "engine"
    edge = .20 if "blunder" in pair and "miss" not in pair else .10
    if (ref_loss > edge + 1e-9) != (f["loss"] > edge + 1e-9):
        return "engine"
    if "blunder" in pair and "miss" not in pair and f["loss"] > .20 + 1e-9:
        return "fact"  # both searches clear the loss band, so inspect the refutation
    return "threshold"


def audit(cases, path):
    games = reference_games(path)
    curve = later_reviews.table((benchmark.ROOT / "crates/openply-analysis/src/chesscom.rs")
                                .read_text(encoding="utf-8"), "CURVE")
    with tempfile.TemporaryDirectory() as work:
        fit_bands.write_cases(Path(work), cases)
        output = subprocess.check_output([fit_bands.SWEEP, "--root", work, "--facts", "--brilliant-audit"],
                                         text=True)
    trials = {(r["game"], int(r["ply"])): r for r in replay(cases)}
    totals = defaultdict(Counter)
    seen = set()
    for row in map(json.loads, output.splitlines()):
        name, ply = row["case"], row["ply"]
        trial = trials[name, ply]
        row["predicted"] = trial["baseline"]
        # Before the trial every pre-existing offer required first choice,
        # even if a separate gate would also have rejected the move.
        checks = row["checks"]
        if checks["offer"] and checks["offer"]["preexisting"] and not checks["first"]:
            checks["sacrifice"] = False
        game = games[name]
        ref = game[ply - 1]
        if ((name, ply) in seen or ref["ply"] != ply or ref["class"] != row["expected"]
                or ref["uci"][:4] != row["facts"]["uci"][:4]):
            raise ValueError(f"duplicate or misaligned review at {name} ply {ply}")
        seen.add((name, ply))
        if row["predicted"] in PAIRS.get(row["expected"], ()):
            gift = loss(game[ply - 2], curve) if ply > 1 else 0
            key = row["expected"] + "/" + row["predicted"]
            totals[key][cause(row, ref, loss(ref, curve), gift)] += 1
    if len(seen) != sum(map(len, games.values())):
        raise ValueError("incomplete audit")
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--benchmark", action="store_true")
    group.add_argument("--cases", type=Path, help="JSON array of complete frozen cases")
    group.add_argument("--audit", type=Path, help="pinned chesscom-review-moves.csv.gz")
    args = parser.parse_args()
    if args.cases:
        cases = json.loads(args.cases.read_bytes())
    else:
        splits = ["heldout"] if args.benchmark or args.audit else ["dev-subset", "dev-more"]
        cases = []
        for split in splits:
            with gzip.open(benchmark.SPEC / f"obf-{split}-games.json.gz") as source:
                cases.extend(json.load(source)["cases"])
    print(json.dumps(audit(cases, args.audit) if args.audit else compare(replay(cases)), indent=2))


if __name__ == "__main__":
    main()
