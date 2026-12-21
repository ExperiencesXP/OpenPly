"""Freeze under-1500 SF18 evidence and replay only the development reviews."""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime, timezone
import json
from pathlib import Path
import platform
import subprocess
import tarfile
import tempfile
import zipfile

import chess

import compare_grading as grading
import fit_bands
import under1500 as data

BUILD = "stockfish-ubuntu-x86-64-avx2"
URL = f"https://github.com/official-stockfish/Stockfish/releases/download/sf_18/{BUILD}.tar"
ARCHIVE_SHA = "536c0c2c0cf06450df0bfb5e876ef0d3119950703a8f143627f990c7b5417964"
BINARY_SHA = "6b087694916228c905a5e14db74cca8c7e5643602226af1fa5d42353c455b9f9"
PROFILE = dict(id="stockfish", version="18", threads=1, hashMb=512)
DEPTH = 18
MULTIPV = 3
WORKERS = 2
OUTPUT = "openply-under1500-v1.zip"


def stockfish(cache):
    if "avx2" not in Path("/proc/cpuinfo").read_text().split():
        raise RuntimeError("Select an x86-64 Colab CPU runtime with AVX2")
    binary = cache / BUILD
    if not binary.exists():
        archive = cache / f"{BUILD}.tar"
        subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", archive, URL], check=True)
        if data.sha(archive.read_bytes()) != ARCHIVE_SHA:
            raise ValueError("Stockfish archive hash mismatch")
        with tarfile.open(archive) as tar:
            binary.write_bytes(tar.extractfile(f"stockfish/{BUILD}").read())
    if data.sha(binary.read_bytes()) != BINARY_SHA:
        raise ValueError("Stockfish binary hash mismatch")
    binary.chmod(0o755)
    return binary.resolve()


def verify(game, evals):
    if evals["game_id"] != game["id"] or not PROFILE.items() <= evals["profile"].items():
        raise ValueError("game ID or engine profile mismatch")
    fens = [game["initial_fen"]] + [m["fen_after"] for m in game["moves"]]
    for fen, pos in zip(fens, evals["positions"], strict=True):
        if fen != pos["fen"]:
            raise ValueError("misaligned position")
        legal = chess.Board(fen).legal_moves.count()
        # The app derives forced replies from the child. Terminal boards have no PV.
        if len(pos["lines"]) != min(MULTIPV, legal) or (legal and pos["depth"] < DEPTH):
            raise ValueError(f"incomplete engine evidence at {fen}")


def evaluate(engine, game, checkpoint):
    if checkpoint.exists():
        saved = json.loads(checkpoint.read_bytes())
        evals = saved["evals"]
        if data.sha(encode(evals)) != saved["sha256"]:
            raise ValueError(f"damaged checkpoint {checkpoint}")
        verify(game, evals)
        return evals
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work) / "game"
        folder.mkdir()
        (folder / "game.json").write_bytes(encode(game))
        # eval only enumerates directories with labels.json. Never pass it references.
        (folder / "labels.json").write_bytes(encode(dict(source="chesscom", moves=[])))
        subprocess.run([data.PARITY, "eval", work, "--engine", engine, "--depth", str(DEPTH),
                        "--multipv", str(MULTIPV), "--threads", str(PROFILE["threads"])],
                       check=True, stdout=subprocess.DEVNULL)
        evals = json.loads((folder / "evals.json").read_bytes())
    verify(game, evals)
    tmp = checkpoint.with_suffix(".tmp")
    tmp.write_bytes(encode(dict(sha256=data.sha(encode(evals)), evals=evals)))
    tmp.replace(checkpoint)
    return evals


def encode(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def split_cases(reviews, games, evidence):
    cases = {"dev": [], "test": []}
    for r in reviews:
        case = dict(name=r.name, game=games[r.name], evals=evidence[r.name], panel=r.panel)
        if r.split == "dev":
            case["labels"] = r.labels
        cases[r.split].append(case)
    return cases


def marked_only(report):
    """No precision, F1 or gates on a selectively annotated subset."""
    return dict(games=report["games"], marked=report["total"], transitions=report["transitions"],
                classes={c: dict(marked=s["support"], matched=report["confusion"][c][c])
                         for c, s in report["classes"].items() if s["support"]})


def score_development(cases):
    return score_panels(cases, grading.settings_by_trial())


def score_panels(cases, trials, *, trace=False):
    """Use the same paired scoring for returned evidence and the original Colab run."""
    if next(iter(trials)) != "grading-14" or trials["grading-14"] != grading.BASELINE:
        raise ValueError("first setting must be grading-14")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        fit_bands.write_cases(root, cases)
        expected = {(c["name"], int(ply)): label for c in cases for ply, label in c["labels"].items()}
        complete = {c["name"] for c in cases if c.get("panel", "complete") == "complete"}
        results = {}
        for trial, settings in trials.items():
            rows = grading.predict(root, settings)
            if {k: v["expected"] for k, v in rows.items()} != expected:
                raise ValueError("missing or changed reference plies")
            full = {k: row for k, row in rows.items() if k[0] in complete}
            partial = {k: row for k, row in rows.items() if k[0] not in complete}
            if trial == "grading-14":
                base, marks = full, partial
            report = grading.compare(base, full)
            results[trial] = dict(settings=settings, complete=report)
            if marks:
                results[trial]["partial"] = marked_only(grading.compare(marks, partial))
            if trace:
                results[trial]["changed_plies"] = [
                    dict(case=key[0], ply=key[1], reference=row["expected"],
                         panel="complete" if key in full else "partial",
                         before=old[key]["predicted"], after=row["predicted"])
                    for old, new in ((base, full), (marks, partial))
                    for key, row in new.items() if old[key]["predicted"] != row["predicted"]
                ]
            print(trial, report["matched"], "/", report["total"], report["gates"], flush=True)
        return results


def export(path, cases, metadata):
    files = {"dev-evals.json": encode({"cases": cases["dev"]}),
             "test-evals.json": encode({"cases": cases["test"]}),
             "development.json": encode(score_development(cases["dev"]))}
    metadata["sha256"] = {name: data.sha(content) for name, content in files.items()}
    files["metadata.json"] = encode(metadata)
    tmp = path.with_suffix(".tmp")
    with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, content in files.items():
            archive.writestr(name, content)
    tmp.replace(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, required=True, help="Local downloads outside the repo")
    parser.add_argument("--work", type=Path, required=True, help="Resumable checkpoints and result")
    args = parser.parse_args()
    if chess.__version__ != "1.11.2":
        raise RuntimeError("Install chess==1.11.2")
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=fit_bands.ROOT, text=True).strip()
    run = dict(commit=commit, manifest_sha256=data.sha(data.MANIFEST.read_bytes()), seed=data.SEED,
               engine=dict(url=URL, archive_sha256=ARCHIVE_SHA, binary_sha256=BINARY_SHA,
                           depth=DEPTH, multipv=MULTIPV, **PROFILE))
    print("Verifying sources and importing games", flush=True)
    reviews = data.load(args.cache)
    games = data.import_games(reviews)
    engine = stockfish(args.cache)
    checkpoints = args.work / data.sha(encode(run))
    checkpoints.mkdir(parents=True, exist_ok=True)
    evidence = {}
    with ThreadPoolExecutor(max_workers=WORKERS) as pool:
        jobs = {pool.submit(evaluate, engine, games[r.name], checkpoints / f"{r.name}.json"): r
                for r in reviews}
        for job in as_completed(jobs):
            review = jobs[job]
            evidence[review.name] = job.result()
            print(f"{len(evidence)}/{len(games)} verified ({review.split}, {review.panel})", flush=True)
    cases = split_cases(reviews, games, evidence)
    output = args.work / OUTPUT
    export(output, cases, dict(**run, finished_utc=datetime.now(timezone.utc).isoformat(),
                              python=platform.python_version(), chess=chess.__version__,
                              rustc=subprocess.check_output(["rustc", "-V"], text=True).strip(),
                              workers=WORKERS, splits={s: [c["name"] for c in group]
                                                      for s, group in cases.items()}))
    print("Ready to return", output)


if __name__ == "__main__":
    main()
