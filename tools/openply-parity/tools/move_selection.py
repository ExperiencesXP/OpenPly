"""Measure reference move ranks in frozen MultiPV searches without fitting grading."""
import argparse
from pathlib import Path
from collections import Counter, defaultdict
import csv
import gzip
import json
import random
from contextlib import closing

from local_eval import Stockfish

from obf_heldout import CHESSCOM_CLASS, LABELS_SHA, ROOT, fnv, sha256


def references(path, heldout):
    if sha256(path) != LABELS_SHA:
        raise ValueError("Unexpected review file SHA-256")
    games = defaultdict(list)
    with gzip.open(path, "rt", encoding="utf-8") as source:
        for row in csv.DictReader(source):
            if (fnv(row["game_id"]) % 5 == 0) == heldout:
                games[row["game_id"]].append(row)
    index = {}
    for rows in games.values():
        rows.sort(key=lambda r: int(r["ply"]))
        key = tuple(r["uci"][:4] for r in rows)
        if key in index:
            raise ValueError("Ambiguous game sequence")
        index[key] = rows
    return index


def candidate(lines, target):
    """Match coordinates because upstream omits promotion pieces. Never price mate in cp."""
    for rank, line in enumerate(lines, 1):
        if line["uci"][:4] == target[:4]:
            if rank == 1:
                return "first", None
            top, other = lines[0]["score"], line["score"]
            gap = None
            if top["kind"] == other["kind"] == "cp":
                gap = top["value"] - other["value"]
            return ("second" if rank == 2 else "third"), gap
    return "absent", None


def close_search(lines):
    """Decide whether to request another search using local evidence alone."""
    if len(lines) < 2:
        return False
    first, second = (line["score"] for line in lines[:2])
    return (first["kind"] == second["kind"] == "cp"
            and 0 <= first["value"] - second["value"] <= 10)


def recheck(engine, sample):
    """Compare the original and selective first choices on exactly the same positions."""
    stats = Counter(plies=len(sample), searches=0, fixed=0, broken=0, before=0, after=0)
    for position, target in sample:
        lines = position["lines"]
        before = lines[0]["uci"][:4] == target[:4]
        after = before
        if close_search(lines):
            engine.prepare(position["fen"], [], multipv=1)
            choice = engine.search(14).bestmove
            if choice in ("0000", "(none)"):
                raise ValueError("Missing best move for a played position")
            after = choice[:4] == target[:4]
            stats["searches"] += 1
        stats["before"] += before
        stats["after"] += after
        stats["fixed"] += after and not before
        stats["broken"] += before and not after
    return stats


def measure(cases, index, positions=None):
    totals = {key: Counter() for key in ("all", "explicit", "inferred")}
    for case in cases:
        key = tuple(m["uci"][:4] for m in case["game"]["moves"])
        rows = index.pop(key, None)
        if rows is None or len(rows) != len(case["labels"]):
            raise ValueError(f"{case['name']}: missing, duplicate or incomplete game")
        for ply, row in enumerate(rows, 1):
            label = row["chesscom_class"]
            if int(row["ply"]) != ply or case["labels"][str(ply)] != CHESSCOM_CLASS.get(label, label):
                raise ValueError(f"{case['name']} ply {ply}: label mismatch")
            inferred = row["played_is_best"] == "1"
            target = row["uci"] if inferred else row["best_uci"]
            lines = case["evals"]["positions"][ply - 1]["lines"]
            if not target or not 1 <= len(lines) <= 3:
                raise ValueError(f"{case['name']} ply {ply}: invalid target or search")
            if positions is not None:
                positions.append((case["evals"]["positions"][ply - 1], target))
            retry = close_search(lines)
            rank, gap = candidate(lines, target)
            for counts in (totals["all"], totals["inferred" if inferred else "explicit"]):
                counts["plies"] += 1
                counts[rank] += 1
                if retry:
                    counts["retry_plies"] += 1
                    counts["retry_already_correct"] += rank == "first"
                    counts["retry_rerankable"] += rank in ("second", "third")
                if rank in ("second", "third"):
                    counts["rerankable"] += 1
                    if gap is None:
                        counts["mate"] += 1
                    else:
                        counts["within_10cp"] += gap <= 10
                        counts["within_20cp"] += gap <= 20
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--moves", required=True, type=Path)
    parser.add_argument("--heldout", action="store_true")
    parser.add_argument("--engine", type=Path, help="Run the selective depth-14 experiment")
    parser.add_argument("--sample", type=int, default=764, help="Positions to sample with --engine")
    args = parser.parse_args()
    names = ["heldout"] if args.heldout else ["dev-subset", "dev-more"]
    index = references(args.moves, args.heldout)
    cases = []
    for name in names:
        with gzip.open(ROOT / f"spec/grading/obf-{name}-games.json.gz") as source:
            cases.extend(json.load(source)["cases"])
    positions = []
    totals = measure(cases, index, positions)
    if args.heldout and index:
        raise ValueError("Some held-out games were not scored")
    report = {"split": "heldout" if args.heldout else "development",
              "games": len(cases), "counts": totals}
    if args.engine:
        if not 1 <= args.sample <= len(positions):
            parser.error("--sample must be positive and no larger than the split")
        # Match the original search sweep, which evaluated a prefix of a 1,400-ply draw.
        draw = random.Random(1618).sample(positions, max(1400, args.sample))
        sample = draw[:args.sample]
        with closing(Stockfish(args.engine, threads=1, hash_mb=16, timeout_seconds=60)) as engine:
            report["engine"] = engine.name
            report["selective"] = recheck(engine, sample)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
