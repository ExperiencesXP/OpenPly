"""Paired grading replays with parity_sweep. No search, sampling or fitting.

Build with cargo build --release --locked -p openply-analysis --example parity_sweep.
Run the five ablations, then combinations, only on the fixed development games.
--final DIR compares just the current defaults and grading-14 on a parity corpus.

The trials set the logistic knobs of the grading-14 and grading-15 curve (scale_cp), which
openply-grading-16 replaced: rerun them from the grading-15 commits.
"""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
from statistics import mean
import subprocess
import tempfile

import benchmark
import fit_bands

BASELINE = dict(best_raw_tolerance_cp=-1, scale_cp=125, excellent_max_ep=.02,
                good_max_ep=.05, mistake_max_ep=.20)
DRAFT = dict(best_raw_tolerance_cp=8, scale_cp=110, excellent_max_ep=.03,
             good_max_ep=.06, mistake_max_ep=.32)
GATES = (("blunder", "recall"), ("miss", "recall"), ("inaccuracy", "f1"))


def predict(root, settings):
    cmd = [str(fit_bands.SWEEP), "--root", str(root), "--predictions"]
    for knob, value in settings.items():
        cmd.extend(["--set", f"{knob}={value}"])
    rows = {}
    for line in subprocess.check_output(cmd, text=True).splitlines():
        row = json.loads(line)
        key = row["case"], row["ply"]
        if key in rows:
            raise ValueError(f"duplicate ply {key}")
        rows[key] = row
    if not rows:
        raise ValueError("no predictions")
    return rows


def compare(before, after):
    """Match on game and ply. Include right-to-wrong and wrong-to-wrong transitions."""
    if before.keys() != after.keys():
        raise ValueError("different labelled plies")
    changes = defaultdict(Counter)
    for key, old in before.items():
        new = after[key]
        if (old["expected"], old["rating"]) != (new["expected"], new["rating"]):
            raise ValueError(f"label or rating changed at {key}")
        a, b = old["predicted"], new["predicted"]
        if a != b:
            changes[f"{a}->{b}"][old["expected"]] += 1
    base = benchmark.metrics(before.values())
    result = benchmark.metrics(after.values())
    gates = {}
    for label, measure in GATES:
        a, b = [m["classes"][label][measure] for m in (base, result)]
        supported = base["classes"][label]["support"] > 0
        gates[f"{label}_{measure}"] = b >= a if supported else None
    f1 = [c["f1"] for c in result["classes"].values() if c["f1"] is not None]
    return {
        "games": len({case for case, _ in before}), **result, "gates": gates,
        "macro_f1": mean(f1) if f1 else None,
        "transitions": {k: {"total": sum(v.values()), "by_reference": v}
                        for k, v in sorted(changes.items())},
    }


def samples(before, after):
    def below(rows, limit):
        return {k: r for k, r in rows.items() if r["rating"] is not None and r["rating"] < limit}

    return {"all": compare(before, after),
            **{f"below_{limit}": compare(below(before, limit), below(after, limit))
               for limit in (2300, 1500)}}


def settings_by_trial(*, final=False):
    trials = {"grading-14": BASELINE}
    if not final:
        for name, value in DRAFT.items():
            trials[name] = {**BASELINE, name: value}
        trials["curve_and_tolerance"] = {**BASELINE, "scale_cp": 110, "best_raw_tolerance_cp": 8}
        trials["full_refit"] = DRAFT
    trials["defaults"] = {}
    return trials


def replay(root, *, final=False):
    baseline = predict(root, BASELINE)
    results = {}
    for name, settings in settings_by_trial(final=final).items():
        rows = baseline if name == "grading-14" else predict(root, settings)
        results[name] = {"settings": settings, **samples(baseline, rows)}
        report = results[name]["all"]
        print(name, report["matched"], "/", report["total"], report["gates"], flush=True)
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--final", type=Path, metavar="DIR", help="baseline vs defaults only")
    args = parser.parse_args()
    if args.final:
        results = replay(args.final, final=True)
        source = {"fixture": args.final.name}
    else:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fit_bands.unpack(root)
            results = replay(root)
        source = {"fixture": fit_bands.FIXTURE.name,
                  "sha256": hashlib.sha256(fit_bands.FIXTURE.read_bytes()).hexdigest()}
    data = {**source,
            "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=fit_bands.ROOT,
                                              text=True).strip(),
            "trials": results}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
