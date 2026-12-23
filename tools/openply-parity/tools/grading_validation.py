"""Reproduce the external panels in docs/grading-17-trials.md from local data.

Prepare once, evaluate with local Stockfish and score the same saved evaluations for
all candidates. Nothing is downloaded. Keep source files and work directories out of Git.
"""
import argparse
from collections import defaultdict
import csv
import gzip
from io import StringIO
import json
from pathlib import Path

import chess.pgn

import dev_games
import grading_trials
import under1500
from under1500_run import BINARY_SHA

PINS = {
    "chesscom-review-moves.csv.gz": dev_games.LABELS_SHA,
    "games.jsonl.gz": "48816451275fd8964316d8f693e95d1b71d7f1a45ffc3c6ff106dbb886a90a18",
    "game-1-chigorin-steinitz-1892.json": "cca8fb6a07b2d6e05237741e28076aa23417b14c4afb23e7755af4a5d33b151d",
    "game-2-saintamant-staunton-1843.json": "3bf9f41e0983e6889d279c37d048786cd1e21f0e082c412fba6a16e2be3bf0f4",
    "dawgledore-2026-12-21.json": "eb46bb64ee58a59b9e25258c41b55bdc86b34d94691973203e0a0222877a8d47",
    "dawgledore-2026-12-22.json": "11b11991d3b4e9a85af897bf93eb35db9967f003c1bed20c7e8c7844be9f819d",
    "sample-moves.csv.gz": "8d25f0b325fbff88f14911d8681d6ae14522220d6b095d64ad73980b58407c91",
    "sample-games.pgn.gz": "558e34f8f27606261619e173d8d01db055176fab695dfc90ea43dd90cdc5ed22",
}


def previous(source):
    games = defaultdict(list)
    with gzip.open(source / "chesscom-review-moves.csv.gz", "rt") as file:
        for row in csv.DictReader(file):
            games[row["game_id"]].append(row["uci"])
    with gzip.open(source / "games.jsonl.gz") as file:
        for line in file:
            row = json.loads(line)
            if row["game_id"] not in games:
                game = chess.pgn.read_game(StringIO(row["pgn"]))
                games[row["game_id"]] = [m.uci() for m in game.mainline_moves()]
    return set(games), {dev_games.opening(moves) for moves in games.values()}


def panels(source):
    for name in PINS:
        if not name.endswith(".json"):
            continue
        ref = json.loads((source / name).read_bytes())
        game = chess.pgn.read_game(StringIO(ref["pgn"]))
        if "annotations" in ref:
            labels = {}
            for node, entry in zip(game.mainline(), ref["annotations"], strict=True):
                if node.san() != entry["san"] or node.ply() != entry["ply"]:
                    raise ValueError("misaligned transcript")
                labels[node.ply()] = under1500.CATEGORIES[entry["category"]]
            yield "complete", game, labels, []
        else:
            yield "low", game, {int(k): v for k, v in ref["labels"].items()}, ref["covers"]

    rows = defaultdict(list)
    with gzip.open(source / "sample-moves.csv.gz", "rt") as file:
        for row in csv.DictReader(file):
            if row["review_source"] in ("sequence", "zero"):
                rows[row["game_id"]].append(row)
    with gzip.open(source / "sample-games.pgn.gz", "rt") as stream:
        while game := chess.pgn.read_game(stream):
            game_id = game.headers["Link"].split("/")[-1]
            if game_id not in rows:
                continue
            labels = {}
            for node, row in zip(game.mainline(), rows.pop(game_id), strict=True):
                if node.ply() != int(row["ply"]) or node.move.uci() != row["uci"]:
                    raise ValueError("misaligned badge")
                if int(row["review_brilliant"]):
                    labels[node.ply()] = "brilliant"
            yield "binary", game, labels, ["brilliant"]
    if rows:
        raise ValueError("missing reviewed games")


def prepare(source, work):
    for name, digest in PINS.items():
        if dev_games.sha256(source / name) != digest:
            raise ValueError(f"wrong input: {name}")
    seen_ids, seen_moves = previous(source)
    batch, coverage = [], {}
    for panel, game, labels, covers in panels(source):
        moves = list(game.mainline_moves())
        ucis = [m.uci() for m in moves]
        opening = dev_games.opening(ucis)
        gid = game.headers.get("Link", "").split("/")[-1]
        if game.errors or game.board().fen() != chess.STARTING_FEN or opening in seen_moves or gid in seen_ids:
            raise ValueError("invalid or overlapping game")
        seen_moves.add(opening)
        if gid:
            seen_ids.add(gid)
        clean = chess.pgn.Game()
        clean.headers.update(White="White", Black="Black", Site="Chess.com", Result=game.headers["Result"])
        ratings = []
        for key in ("WhiteElo", "BlackElo"):
            rating = game.headers.get(key, "?")
            if rating.isdigit():
                clean.headers[key] = rating
            ratings.append(int(rating) if rating.isdigit() else None)
        clean.add_line(moves)
        review = under1500.Review(panel, "fresh", gid, tuple(ratings), ucis, str(clean), labels)
        batch.append(review)
        coverage[review.name] = covers
    games = under1500.import_games(batch)
    for review in batch:
        folder = work / review.panel / "corpus" / review.name
        folder.mkdir(parents=True)
        (folder / "game.json").write_text(json.dumps(games[review.name]))
        ref = dict(labels=review.labels, covers=coverage[review.name])
        (folder / "reference.json").write_text(json.dumps(ref))


def collateral(rows):
    """Bound F1 loss when only Brilliant references are available."""
    removed = defaultdict(int)
    for row in rows:
        if row["baseline"] == row["threat"]:
            continue
        if row["threat"] != "brilliant":
            raise ValueError("the bound only applies to new Brilliant calls")
        # A recorded Brilliant cannot have been a correct Excellent.
        removed[row["baseline"]] += int(row["expected"] != "brilliant")
    bounds = {}
    for label, possible in removed.items():
        calls = sum(r["baseline"] == label for r in rows)
        # The new denominator shrinks. Keep the old one and use calls
        # as its lower bound for a conservative estimate.
        bounds[label] = dict(calls=calls, possible_hits_lost=possible, max_f1_drop=2 * possible / calls)
    return bounds


def score(work, panel):
    cases, coverage = [], {}
    for folder in sorted((work / panel / "corpus").iterdir()):
        ref = json.loads((folder / "reference.json").read_bytes())
        game = json.loads((folder / "game.json").read_bytes())
        evals = json.loads((folder / "evals.json").read_bytes())
        fens = [game["initial_fen"]] + [m["fen_after"] for m in game["moves"]]
        if evals["game_id"] != game["id"] or [p["fen"] for p in evals["positions"]] != fens:
            raise ValueError("misaligned evaluations")
        coverage[folder.name] = ref["covers"]
        labels = {str(m["ply"]): ref["labels"].get(str(m["ply"]), "unknown") for m in game["moves"]}
        cases.append(dict(name=folder.name, game=game, evals=evals, labels=labels))
    if len(cases) != (150 if panel == "binary" else 2):
        raise ValueError("incomplete panel")
    rows = grading_trials.replay(cases)
    if panel == "complete":
        return grading_trials.compare(rows)
    # Count positives and negatives only where the source covers that class.
    results = {}
    for rule, targets in grading_trials.TRIALS.items():
        for target in targets:
            eligible = [r for r in rows if target in coverage[r["game"]]]
            if eligible:
                results[target] = {
                    "plies": len(eligible), "support": sum(r["expected"] == target for r in eligible),
                    "hits_calls": {
                        key: [sum(r["expected"] == r[key] == target for r in eligible),
                              sum(r[key] == target for r in eligible)] for key in ("baseline", rule)
                    },
                }
    if panel == "binary":
        results["collateral"] = collateral(rows)
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--prepare", type=Path, help="directory with pinned local inputs")
    action.add_argument("--engine", type=Path, help="freeze lines with the pinned Stockfish 18 AVX2")
    parser.add_argument("--shard", default="0/1", help="zero-based part/count for evaluation")
    args = parser.parse_args()
    if args.prepare:
        prepare(args.prepare, args.work)
    elif args.engine:
        if dev_games.sha256(args.engine) != BINARY_SHA:
            raise ValueError("unexpected Stockfish build")
        for panel in ("complete", "low", "binary"):
            dev_games.NODES = 20_000 if panel == "binary" else 100_000
            dev_games.evaluate(args.work / panel, args.engine.resolve(), args.shard)
    else:
        for panel in ("complete", "low", "binary"):
            print(panel, json.dumps(score(args.work, panel), indent=2))
