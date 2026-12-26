"""Compare two builds of the grader on the same frozen lines, one row per labelled move.

    cargo build --locked --release -p openply-analysis --example parity_sweep
    python tools/openply-parity/tools/rule_trials.py save before.json
    # change a rule, rebuild
    python tools/openply-parity/tools/rule_trials.py save after.json
    python tools/openply-parity/tools/rule_trials.py diff before.json after.json --target miss

`save` grades the 420 development games, the 191 benchmark games (--benchmark) or a corpus folder
of game.json, evals.json and labels.json (--root). Benchmark rows only support totals: never list
or tune on them. `diff` applies the bar for a rule: a strict F1 gain for every target and no other
class more than 0.5 points down.
"""
import argparse
from collections import Counter, defaultdict
import gzip
import json
from pathlib import Path
import random
import tempfile

import benchmark
import compare_grading
import fit_bands

MAX_LOSS = 0.5
DRAWS = 1000


def frozen(splits):
    cases = []
    for split in splits:
        cases += json.loads(gzip.decompress((benchmark.SPEC / f"obf-{split}-games.json.gz").read_bytes()))["cases"]
    return cases


def grade(root=None, heldout=False, settings=()):
    with tempfile.TemporaryDirectory() as work:
        if root is None:
            root = Path(work)
            fit_bands.write_cases(root, frozen(["heldout"] if heldout else ["dev-subset", "dev-more"]))
        return list(compare_grading.predict(root, dict(settings)).values())


def f1(rows):
    """F1 in points per class, for the classes that occur."""
    hits, seen = Counter(), Counter()
    for expected, predicted in rows:
        seen[expected] += 1
        seen[predicted] += 1
        hits[expected] += expected == predicted
    return {name: 200 * hits[name] / seen[name] for name in seen}


def pair(before, after):
    """(game, ply, rating, expected, before, after) per move. Both sides must cover the same moves."""
    new = {(r["case"], r["ply"]): r for r in after}
    if len(new) != len(before) or len(new) != len(after):
        raise ValueError("different labelled plies")
    rows = []
    for r in before:
        other = new[r["case"], r["ply"]]
        if other["expected"] != r["expected"]:
            raise ValueError("label changed")
        rows.append((r["case"], r["ply"], r["rating"], r["expected"], r["predicted"], other["predicted"]))
    return rows


def gains(rows):
    old, new = f1([(r[3], r[4]) for r in rows]), f1([(r[3], r[5]) for r in rows])
    return {name: new.get(name, 0) - old.get(name, 0) for name in benchmark.CLASSES if name in old or name in new}


def verdict(change, targets):
    failed = [f"{t} {change.get(t, 0):+.3f}" for t in targets if change.get(t, 0) <= 0]
    failed += [f"{n} {v:+.3f}" for n, v in change.items() if n not in targets and v < -MAX_LOSS]
    return failed


def interval(rows, targets, draws=DRAWS):
    """95% interval of each target's gain when whole games are drawn again. Only the counts per game matter."""
    games = defaultdict(lambda: [0] * (4 * len(targets)))
    for case, _, _, expected, old, new in rows:
        for i, target in enumerate(targets):
            for j, got in enumerate((old, new)):
                cell = games[case]
                cell[4 * i + 2 * j] += 2 * (expected == got == target)
                cell[4 * i + 2 * j + 1] += (expected == target) + (got == target)
    counts, rng, seen = list(games.values()), random.Random(18), [[] for _ in targets]
    for _ in range(draws):
        total = [sum(column) for column in zip(*rng.choices(counts, k=len(counts)))]
        for i in range(len(targets)):
            a, b, c, d = total[4 * i:4 * i + 4]
            seen[i].append(100 * ((c / d if d else 0) - (a / b if b else 0)))
    return {t: (sorted(s)[int(.025 * draws)], sorted(s)[int(.975 * draws)]) for t, s in zip(targets, seen)}


def report(rows, targets, show=0):
    old, new = f1([(r[3], r[4]) for r in rows]), f1([(r[3], r[5]) for r in rows])
    change = gains(rows)
    hit = [sum(r[3] == r[i] for r in rows) for i in (4, 5)]
    print(f"{len({r[0] for r in rows})} games, {len(rows)} labels, exact {hit[0]} -> {hit[1]} ({hit[1] - hit[0]:+d})")
    for name, value in change.items():
        support = sum(r[3] == name for r in rows)
        called = [sum(r[i] == name for r in rows) for i in (4, 5)]
        hits = [sum(r[3] == r[i] == name for r in rows) for i in (4, 5)]
        print(f"  {name:11} {support:6} labels  hits/calls {hits[0]}/{called[0]} -> {hits[1]}/{called[1]}"
              f"  F1 {old.get(name, 0):.3f} -> {new.get(name, 0):.3f} ({value:+.3f})")
    moved = defaultdict(Counter)
    for r in rows:
        if r[4] != r[5]:
            moved[r[4], r[5]][r[3]] += 1
    for (a, b), refs in sorted(moved.items(), key=lambda item: -item[1].total()):
        print(f"  {a} -> {b}: {refs.total()} moves, {refs[a]} were right, {refs[b]} are right now, labels {dict(refs)}")
    cases = sorted({r[0] for r in rows})
    for label, part in (("even games", set(cases[::2])), ("odd games", set(cases[1::2]))):
        half = gains([r for r in rows if r[0] in part])
        print(f"  {label}: " + ", ".join(f"{t} {half.get(t, 0):+.3f}" for t in targets))
    low = [r for r in rows if r[2] is not None and r[2] < 1500]
    print(f"  movers below 1500: {len(low)} labels, exact {sum(r[3] == r[4] for r in low)} -> {sum(r[3] == r[5] for r in low)}")
    for target, (a, b) in interval(rows, targets).items():
        print(f"  {target} gain, 95% over games: {a:+.3f} to {b:+.3f}")
    failed = verdict(change, targets)
    print("  bar: " + ("FAILED on " + ", ".join(failed) if failed else "met"))
    for r in [r for r in rows if r[4] != r[5]][:show]:
        print("   ", *r)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    save = commands.add_parser("save")
    save.add_argument("out", type=Path)
    save.add_argument("--benchmark", action="store_true", help="the 191 games: regression totals only")
    save.add_argument("--root", type=Path, help="a corpus folder instead of the frozen games")
    save.add_argument("--set", action="append", default=[], metavar="KNOB=VALUE")
    diff = commands.add_parser("diff")
    diff.add_argument("before", type=Path)
    diff.add_argument("after", type=Path)
    diff.add_argument("--target", action="append", required=True, choices=benchmark.CLASSES)
    diff.add_argument("--show", type=int, default=0, help="list this many changed moves (never for the benchmark)")
    args = parser.parse_args()
    if args.command == "save":
        rows = grade(args.root, args.benchmark, (item.split("=", 1) for item in args.set))
        args.out.write_text(json.dumps(rows), encoding="utf-8")
        print(f"{sum(r['expected'] == r['predicted'] for r in rows)} of {len(rows)} match")
    else:
        rows = pair(*(json.loads(p.read_text(encoding="utf-8")) for p in (args.before, args.after)))
        if args.show and any(benchmark.heldout(r[0]) for r in rows):
            raise SystemExit("the benchmark is for totals only")
        report(rows, args.target, args.show)


if __name__ == "__main__":
    main()
