"""Separate Brilliant checks on frozen game replays. Default to development only."""
import argparse
from collections import Counter
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

import compare_grading as grading
import disjoint_replay
import fit_bands
import obf_heldout
import under1500 as data
import under1500_replay as low

BR = "brilliant"
SACRIFICE = ("direct_only", "two_units", "one_unit", "ignored_threat", "repeat",
             "direct_offset", "clearance", "first_clearance")
ALTERNATIVE = ("limit_500", "no_limit", "best_mate", "mate_pair")
CONTROL = "grading-14"


def failures(c):
    checks = {"sacrifice": c["sacrifice"], "alternative": not c["alternative_wins"],
              "quality": c["near_best"], "safety": c["safe"], "precedence": not c["precedence"]}
    return "+".join(k for k, ok in checks.items() if not ok)


def attribution(rows):
    missed, extra = Counter(), Counter()
    for r in rows.values():
        if r["expected"] == BR and r["predicted"] != BR:
            missed[failures(r["checks"])] += 1
        if r["predicted"] == BR and r["expected"] != BR:
            extra[r["expected"]] += 1
    return dict(missed=missed, extra=extra)


def offer_passes(c, rule):
    offer = c["offer"]
    if not offer:
        return False
    if rule == "direct_only":
        return c["sacrifice"] and offer["direct"]
    if rule == "two_units":
        return c["material"] >= 2
    if rule == "one_unit":
        return c["material"] >= 1
    # Change one guard on the raw legal offer. Preserve every other discount.
    if c["refuted"] or (offer["repeated"] and rule != "repeat"):
        return False
    if offer["preexisting"] and not c["first"] and rule != "ignored_threat":
        return False
    if offer["offset"]:
        if not offer["direct"] or rule not in ("direct_offset", "clearance", "first_clearance"):
            return False
        if rule != "direct_offset" and not offer["clearance"]:
            return False
        if rule == "first_clearance" and not c["first"]:
            return False
    return offer["net"] >= 2 or (offer["net"] == 1 and c["gain"] < 0)


def alternative_blocks(c, rule):
    other = c["alternative"]
    if other is None:
        return c["alternative_wins"]  # no second line, retain conservative fallback
    if rule == "no_limit":
        return False
    if rule == "limit_500":
        return other["value"] >= 500 if other["kind"] == "cp" else other["value"] > 0
    if c["mate"] and c["tied_best"]:
        if rule == "best_mate" or (rule == "mate_pair" and other["kind"] == "mate" and other["value"] > 0):
            return False
    return c["alternative_wins"]


def classify(c, sacrifice=None, alternative=None):
    if not c["near_best"] or not c["safe"] or c["precedence"]:
        return c["fallback"]
    accepted = c["sacrifice"] if sacrifice is None else offer_passes(c, sacrifice)
    blocked = c["alternative_wins"] if alternative is None else alternative_blocks(c, alternative)
    return BR if accepted and not blocked else c["fallback"]


def trace(root, grader):
    raw = subprocess.check_output([grader, "--root", root, "--brilliant-audit"])
    rows = {}
    for line in raw.splitlines():
        r = json.loads(line)
        key = r["case"], r["ply"]
        c = r["checks"]
        if c.get("rules_version", "openply-grading-14") != "openply-grading-14":
            raise ValueError("use --grader with the grading-14 parity_sweep from 9a884c7")
        if (key in rows or classify(c) != r["predicted"]
                or (r["predicted"] == BR) != (not failures(c))):
            raise ValueError(f"inconsistent grading trace at {key}")
        rows[key] = r
    if not rows:
        raise ValueError("empty grading trace")
    return rows


def replay(rows, offer=None, alt=None):
    trial = {k: dict(r, predicted=classify(r["checks"], offer, alt)) for k, r in rows.items()}
    result = grading.compare(rows, trial)
    result["changes"] = [dict(game=k[0], ply=k[1], expected=r["expected"], before=r["predicted"],
                             after=trial[k]["predicted"]) for k, r in rows.items()
                         if trial[k]["predicted"] != r["predicted"]]
    return result


def isolated(rows):
    return {**{name: replay(rows, offer=name) for name in SACRIFICE},
            **{name: replay(rows, alt=name) for name in ALTERNATIVE}}


def frozen(rows):
    """Freeze the mating-line exception alone, with all grading-14 offer filters."""
    return {"mate_pair": replay(rows, alt="mate_pair")}


def study(root, experiments, grader, verify=False):
    rows = trace(root, grader)
    if verify:
        actual = grading.predict(root, {})
        if rows.keys() != actual.keys():
            raise ValueError("candidate and baseline labels differ")
        for key, r in rows.items():
            expected = classify(r["checks"], alternative="mate_pair")
            if (actual[key]["predicted"] != expected or actual[key]["expected"] != r["expected"]
                    or actual[key]["rating"] != r["rating"]):
                raise ValueError(f"compiled candidate differs from the frozen replay at {key}")
    return dict(attribution=attribution(rows),
                disagreements=[r for r in rows.values() if (r["expected"] == BR) != (r["predicted"] == BR)],
                results={CONTROL: replay(rows), **experiments(rows)})


def read(path):
    return json.loads(gzip.decompress(path.read_bytes()))


def panels(args):
    if args.historical or args.final:
        yield "historical", read(obf_heldout.FIXTURE)["cases"]
        if args.historical:
            return
    else:
        yield "development", read(fit_bands.FIXTURE)["cases"]
    if args.extra:
        extra = read(args.extra)
        expected = ("check", 354) if args.final else ("dev", 339)
        if (extra["split"], len(extra["cases"])) != expected:
            raise ValueError("wrong split or number of games")
        yield "check" if args.final else "extended", extra["cases"]
    if args.colab:
        if not args.cache:
            raise ValueError("provide --cache for pinned under-1500 inputs")
        metadata, z, _ = low.read_archive(args.colab)
        reviews = data.load(args.cache)
        low.validate_cases(metadata, z, reviews, data.import_games(reviews))
        cases = low.test_cases(z["test"], reviews) if args.final else z["dev"]
        yield "under1500", [c for c in cases if c["panel"] == "complete"]
    if args.final and args.obf:
        yield "external", list(disjoint_replay.cases(args.obf))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--grader", type=Path, default=fit_bands.SWEEP,
                        help="grading-14 parity_sweep built at 9a884c7")
    parser.add_argument("--verify", action="store_true",
                        help="also check every frozen prediction against the current release example")
    parser.add_argument("--extra", type=Path)
    parser.add_argument("--colab", type=Path)
    parser.add_argument("--cache", type=Path)
    parser.add_argument("--obf", type=Path, help="also check published Stockfish 18 tactical windows")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--historical", action="store_true", help="audit grading-14 only")
    mode.add_argument("--final", action="store_true", help="score only the frozen pair on reserved games")
    args = parser.parse_args()
    if args.obf and not args.final:
        parser.error("--obf requires --final")
    experiments = frozen if args.final else isolated
    results = {}
    for panel, cases in panels(args):
        with tempfile.TemporaryDirectory() as work:
            fit_bands.write_cases(Path(work), cases)
            results[panel] = study(Path(work), (lambda rows: {}) if args.historical else experiments,
                                   args.grader, args.verify)
            if panel == "external":
                for result in results[panel]["results"].values():
                    result["windows"] = result["games"]
                    result["games"] = len({c["name"].split("-")[1] for c in cases})
        print(panel, results[panel]["attribution"], flush=True)
    if args.final:
        results["calibration"] = study(fit_bands.ROOT / "spec/parity", frozen, args.grader, args.verify)
    sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=fit_bands.ROOT, text=True).strip()
    primary = obf_heldout.FIXTURE if args.historical or args.final else fit_bands.FIXTURE
    inputs = [primary] if args.historical else [primary, args.extra, args.colab]
    hashes = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in [args.grader, *inputs] if p}
    if args.verify:
        hashes["verified_candidate"] = hashlib.sha256(fit_bands.SWEEP.read_bytes()).hexdigest()
    metadata = dict(commit=sha, inputs=hashes, external=disjoint_replay.REV if args.obf else None)
    args.out.write_text(json.dumps(dict(**metadata, panels=results), indent=2) + "\n")


if __name__ == "__main__":
    main()
