"""Measure Great/Best changes in both directions on complete frozen games."""
import argparse
import csv
import gzip
import io
import json
import subprocess

from benchmark import ROOT, SPEC, metrics


def summarize(rows, rule):
    scores = metrics([{"expected": r["reference"], "predicted": r[rule]} for r in rows])
    matrix = scores["confusion"]
    changed = [r for r in rows if r["baseline"] != r[rule]]
    return {
        "plies": len(rows),
        "matched": scores["matched"],
        "great_as_best": matrix["great"]["best"],
        "best_as_great": matrix["best"]["great"],
        "great_f1": scores["classes"]["great"]["f1"],
        "best_f1": scores["classes"]["best"]["f1"],
        "fixed": sum(r["reference"] == r[rule] for r in changed),
        "broken": sum(r["reference"] == r["baseline"] for r in changed),
        "changed": len(changed),
    }


def replay(cases):
    output = subprocess.check_output(
        ["cargo", "run", "--quiet", "--locked", "-p", "openply-parity",
         "--example", "great_best"], cwd=ROOT, input=json.dumps(cases), text=True)
    rows = list(csv.DictReader(io.StringIO(output)))
    if len(rows) != sum(len(c["labels"]) for c in cases):
        raise ValueError("Incomplete replay")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--heldout", action="store_true")
    parser.add_argument("--changes", help="Write plies changed by any rule to a CSV file")
    args = parser.parse_args()
    splits = ["heldout"] if args.heldout else ["dev-subset", "dev-more"]
    results = {}
    all_rows = []
    for split in splits:
        with gzip.open(SPEC / f"obf-{split}-games.json.gz") as source:
            cases = json.load(source)["cases"]
        rows = replay(cases)
        all_rows.extend(rows)
        results[split] = rows
    if not args.heldout:
        results["development"] = all_rows
    if args.changes:
        with open(args.changes, "w", newline="", encoding="utf-8") as out:
            writer = csv.DictWriter(out, fieldnames=list(all_rows[0]))
            writer.writeheader()
            writer.writerows(r for r in all_rows if r["baseline"] != r["save"]
                             or r["baseline"] != r["conversion"]
                             or r["baseline"] != r["refined"])
    print(json.dumps({split: {rule: summarize(rows, rule)
                              for rule in ("baseline", "save", "conversion", "both", "evasion", "refined")}
                      for split, rows in results.items()}, indent=2))


if __name__ == "__main__":
    main()
