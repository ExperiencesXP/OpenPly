"""Generate OpenPly's public calibration report from frozen evaluations (Python 3.12)."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[3]
SPEC = ROOT / "spec/grading"
BASELINE = SPEC / "parity-baseline.json"
CLASSES = "brilliant great best excellent good book inaccuracy mistake miss blunder forced".split()
GAME = "missed-brilliant-bxf7"


def replay():
    hashes = {}

    def read(name):
        data = (SPEC / name).read_bytes()
        hashes[name] = hashlib.sha256(data).hexdigest()
        return json.loads(data)

    cases = read("chesscom-reference-games.json")["cases"] + read("real-brilliant-cases.json")["cases"]
    facts = read("great-only-move-corpus.json")
    labels = read("chesscom-parity-kjsdiweh.json")["moves"]
    refs = read("chesscom-reference-labels.json")["cases"]
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--locked", "-p", "openply-parity", "--example", "benchmark"],
        cwd=ROOT, input=json.dumps({"cases": cases, **facts}), text=True,
        stdout=subprocess.PIPE, check=True,
    )
    graded = json.loads(result.stdout)
    predictions = graded["predictions"]
    index = {(p["case"], p["ply"]): p for p in predictions}
    if len(index) != len(predictions):
        raise ValueError("Duplicate case/ply")
    for case in cases:
        for move in case["game"]["moves"]:
            if index[case["name"], move["ply"]]["san"] != move["san"]:
                raise ValueError("Game and analysis are out of sync")

    def label(key, expected, source):
        row = index[key]
        if "expected" in row or expected not in CLASSES:
            raise ValueError(f"Duplicate or invalid label at {key}")
        row.update(expected=expected, source=source)

    for move in labels:
        for side, offset in [("white", 1), ("black", 0)]:
            if move[side] is not None:
                label((GAME, 2 * move["move"] - offset), move[side], "chesscom")
    for ref in refs:
        key = ref["name"], ref["ply"]
        if index[key]["san"] != ref["played_san"]:
            raise ValueError(f"Wrong reference move at {key}")
        source = ref.get("label_source", "chesscom")
        if expected := ref[source].get("played_label"):
            label(key, expected, source)
    for row in facts["rows"]:
        label((row["name"], None), row["chesscom_class"], "chesscom")

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()

    return {
        "commit": git("rev-parse", "HEAD"),
        "grading_inputs_modified": bool(git("status", "--porcelain", "--", "crates/openply-analysis",
                                            "crates/openply-core", "Cargo.lock", *[f"spec/grading/{n}" for n in hashes])),
        "rules_version": graded["rules_version"],
        "sha256": hashes,
        "engines": {c["name"]: c["evals"]["profile"] for c in cases},
        "classifier_source": facts["source"],
        "graded": len(predictions),
        "positions": [p for p in predictions if "expected" in p],
    }


def metrics(rows):
    matrix = {c: dict.fromkeys(CLASSES, 0) for c in CLASSES}
    for row in rows:
        matrix[row["expected"]][row["predicted"]] += 1
    total = len(rows)
    scores = {}
    for c in CLASSES:
        hit = matrix[c][c]
        expected = sum(matrix[c].values())
        called = sum(row[c] for row in matrix.values())
        scores[c] = {
            "support": expected, "called": called,
            "precision": hit / called if called else None,
            "recall": hit / expected if expected else None,
            "f1": 2 * hit / (called + expected) if called + expected else None,
            "overcalls_per_1000": 1000 * (called - hit) / total if total else None,
        }
    return {"matched": sum(matrix[c][c] for c in CLASSES), "total": total,
            "classes": scores, "confusion": matrix}


def report():
    data = replay()
    rows = [r for r in data["positions"] if r["source"] == "chesscom"]
    data["combined"] = metrics(rows)
    data["game_replay"] = metrics([r for r in rows if r["ply"] is not None])
    data["classifier_only"] = metrics([r for r in rows if r["ply"] is None])
    return data


def markdown(data):
    def table(headers, rows):
        def line(cells):
            return "| " + " | ".join(str(x) for x in cells) + " |"
        return "\n".join([line(headers), line(["---"] * len(headers)), *map(line, rows)])

    def ratio(value):
        return "—" if value is None else f"{100 * value:.1f}%"

    def count(key):
        return f'{data[key]["matched"]}/{data[key]["total"]}'

    scores = data["combined"]
    sections = [
        "# OpenPly move classification · Chess.com parity",
        f"**{count('combined')} labels matched** on a selected calibration sample. "
        f"Game replay contributed {count('game_replay')} matches and the Great/Best classifier test "
        f"contributed {count('classifier_only')}. The latter deliberately oversamples rare moves. "
        "These figures describe this sample only.",
        "## Per-class results",
        "Over-calls count false positives per 1,000 labelled moves. A dash means the denominator is zero. "
        "Forced replies stay in the totals.",
        table(["Class", "Reference", "Called", "Precision", "Recall", "F1", "Over-calls / 1,000"],
              ([c.title(), m["support"], m["called"], ratio(m["precision"]), ratio(m["recall"]),
                ratio(m["f1"]), f'{m["overcalls_per_1000"]:.2f}'] for c, m in scores["classes"].items())),
        "## Confusion matrix",
        "Rows give Chess.com labels. Columns give OpenPly predictions.",
        table(["Reference", *map(str.title, CLASSES)],
              ([c.title(), *row.values()] for c, row in scores["confusion"].items())),
        "## Reproduction",
        f'Run `python tools/openply-parity/tools/benchmark.py --check` from the repository root. '
        f'Grading commit `{data["commit"]}` (local grading input changes: '
        f'{"yes" if data["grading_inputs_modified"] else "no"}), rules `{data["rules_version"]}`. '
        "Default options, stored ratings and frozen engine lines. No engine search or ML.",
        *[f"- **{case}** · `{json.dumps(profile, sort_keys=True)}`" for case, profile in data["engines"].items()],
        data["classifier_source"] + " This fixture omits FENs, engine version and weights.",
        table(["Fixture in spec/grading", "SHA-256"], ([k, f"`{v}`"] for k, v in data["sha256"].items())),
        "## Position audit",
        f'{data["graded"]} moves graded. Only external labels for played moves enter the tables. '
        "Chessigma labels appear for context and are excluded from all scores. "
        "Differences appear first in each group. Depth and FEN refer to the position before the move.",
    ]
    for case in [*data["engines"], None]:
        rows = [r for r in data["positions"] if (r["case"] if r["ply"] else None) == case]
        if not rows:
            continue
        sections.append("### " + (case or "Great/Best classifier inputs"))
        rows.sort(key=lambda r: r["predicted"] == r["expected"])
        sections.append(table(["Ply" if case else "Case", "Source", "Expected", "OpenPly", "Diff"]
                              + (["Depth", "FEN"] if case else []),
                              ([f'{r["ply"]} · {r["san"]}' if case else r["case"], r["source"],
                                r["expected"], r["predicted"], "**≠**" if r["predicted"] != r["expected"] else "="]
                               + ([r["depth"], f'`{r["fen"]}`'] if case else []) for r in rows)))
    return "\n\n".join(sections) + "\n"


def baseline(data):
    return {f'{p["source"]}/{p["case"]}/{p["ply"] or "-"}': [p["expected"], p["predicted"]]
            for p in data["positions"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "target/parity")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--update-baseline", action="store_true")
    args = parser.parse_args()
    data = report()
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "report.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8", newline="\n")
    (args.out / "report.md").write_text(markdown(data), encoding="utf-8", newline="\n")
    current = baseline(data)
    if args.update_baseline:
        BASELINE.write_text(json.dumps(current, indent=2) + "\n", encoding="utf-8", newline="\n")
    if args.check:
        previous = json.loads(BASELINE.read_bytes())
        if previous != current:
            for key in sorted(previous.keys() | current.keys()):
                if previous.get(key) != current.get(key):
                    print(key, previous.get(key), "->", current.get(key))
            raise SystemExit("Parity changed. Inspect report.md before --update-baseline.")


if __name__ == "__main__":
    main()
