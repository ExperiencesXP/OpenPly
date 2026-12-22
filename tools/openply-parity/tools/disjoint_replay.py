"""One final paired check on public, frozen SF18 position sequences from different games.

Requires python-chess and a local Dash1971/open-brilly-finder checkout containing REV.
Only read data blobs at REV. Never execute upstream code or start an engine.

The trials set the logistic knobs of the grading-14 and grading-15 curve (scale_cp), which
openply-grading-16 replaced: rerun them from the grading-15 commits.
"""
import argparse
from collections import defaultdict
import csv
import gzip
import hashlib
from io import StringIO
from itertools import groupby
import json
from pathlib import Path
import subprocess
import tempfile

import chess.pgn

import compare_grading as comparison
import fit_bands
import obf_heldout

REV = "2b9ce539d27187beb23a8a7f785713da0e1e903f"
DATA = "studies/brilliant-training-2026-11-03/data"
ENGINE = "ae4c93fa9676ca7750d0714342fd8a5b1d018000fc6e0f6cedf112067b5ef374"


def source(repo):
    def git(*args):
        return subprocess.check_output(["git", "-C", str(repo), *args])

    def read(path):
        return gzip.decompress(git("show", f"{REV}:{path}")).decode()

    labels = git("show", f"{REV}:{obf_heldout.LABELS}")
    if hashlib.sha256(labels).hexdigest() != obf_heldout.LABELS_SHA:
        raise ValueError("unexpected exclusion set")
    exclude = {r["game_id"] for r in csv.DictReader(StringIO(gzip.decompress(labels).decode()))}
    games = {g["game_id"]: g for g in map(json.loads, read(f"{DATA}/games.jsonl.gz").splitlines())
             if g["game_id"] not in exclude}
    targets, snapshots = defaultdict(dict), defaultdict(dict)
    paths = git("ls-tree", "-r", "--name-only", REV, "--", f"{DATA}/engine-evidence")
    for path in paths.decode().splitlines():
        if not path.endswith("/analysis.json.gz"):
            continue
        batch = json.loads(read(path))
        if (batch["status"], batch["engine_sha256"], batch["nodes_per_position"],
                batch["threads"], batch["hash_mb"]) != ("complete", ENGINE, 300000, 1, 64):
            raise ValueError(f"unexpected engine or settings in {path}")
        for t in batch["targets"]:
            gid, ply = t["game_id"], t["ply"]
            if gid not in games:
                continue
            if ply in targets[gid]:
                raise ValueError("duplicate game and ply")
            targets[gid][ply] = t
            for index in range(ply - 2, ply + 1):
                snap = batch["snapshots"][f"{gid}:{index}"]
                if snap["pgn_sha256"] != games[gid]["pgn_sha256"]:
                    raise ValueError("mismatched PGN")
                snapshots[gid][index] = snap
    if len(exclude) != 1005 or len(games) != 339 or targets.keys() != games.keys():
        raise ValueError("incomplete or overlapping game sets")
    for i, gid in enumerate(sorted(games)):
        yield i, games[gid]["pgn"], targets[gid], snapshots[gid]


def position(snap, board):
    # The upstream sf18-collect.py records White POV. OpenPly expects side to move.
    if chess.Board(snap["fen"]).fen() != board.fen():
        raise ValueError("position does not match replay")
    current = snap["current"]
    lines = []
    for line in current["lines"]:
        pv = line["moves"]
        if not pv and snap["terminal"]:
            continue  # grade_game obtains terminal scores from the board
        board.parse_uci(pv[0])
        kind = "cp" if "cp" in line else "mate"
        score = {"kind": kind, "value": line[kind] if board.turn else -line[kind]}
        lines.append(dict(uci=pv[0], score=score, pv=pv, depth=current["depth"]))
    return dict(fen=board.fen(), depth=current["depth"], lines=lines)


def cases(repo):
    # Keep neutral clock/metadata fields from the miniature. Replace all grading inputs.
    template = json.loads((fit_bands.ROOT / "spec/grading/short-game.json").read_bytes())["game"]
    profile = dict(id="stockfish", version="18", weightsHash="unknown", backend="desktop",
                   threads=1, hashMb=64, epCurveVersion="1", protocolVersion=1)
    for game_id, text, targets, snapshots in source(repo):
        pgn = chess.pgn.read_game(StringIO(text))
        if pgn.errors:
            raise ValueError("invalid PGN")
        boards = [pgn.board()]
        moves = []
        for mv in pgn.mainline_moves():
            before = boards[-1]
            board = before.copy(stack=False)
            board.push(mv)
            boards.append(board)
            moves.append(dict(uci=mv.uci(), san=before.san(mv), fen_after=board.fen()))
        players = {s: dict(name=s, rating=int(pgn.headers[s.title() + "Elo"]))
                   for s in ("white", "black")}
        # Never invent a missing evaluation. Replay each maximal contiguous interval,
        # including at least the preceding move to supply Miss and recapture context.
        for _, group in groupby(enumerate(sorted(snapshots)), lambda item: item[1] - item[0]):
            indices = [index for _, index in group]
            start, end = indices[0], indices[-1]
            name = f"window-{game_id:03d}-{start}"
            game = dict(template, id=name, platform="chesscom", pgn="", result="*", termination=None,
                        initial_fen=boards[start].fen(), **players,
                        moves=[dict(m, ply=i) for i, m in enumerate(moves[start:end], 1)])
            evals = dict(game_id=name, profile=profile,
                         positions=[position(snapshots[i], boards[i]) for i in indices])
            labels = {}
            for ply in indices:
                if ply in targets:
                    t = targets[ply]
                    side = "white" if boards[ply - 1].turn else "black"
                    if (ply - start < 2 or moves[ply - 1]["uci"] != t["uci"]
                            or players[side]["rating"] != t["actual_mover_rating"]):
                        raise ValueError(f"wrong move, history or rating in {name}")
                    # Explicit NAGs / visible labels. The separate numeric CSV swap does not apply.
                    labels[ply - start] = t["label"]
            yield dict(name=name, game=game, evals=evals, labels=labels)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--obf", required=True, type=Path)
    parser.add_argument("--out", type=Path, help="omit to validate inputs without scoring")
    args = parser.parse_args()
    windows = list(cases(args.obf))
    count = sum(len(w["labels"]) for w in windows)
    if count != 2553:
        raise ValueError("incomplete labelled sample")
    print(f"339 games, {len(windows)} windows, {count} labels")
    if not args.out:
        return

    def predict(settings):
        # Map window-local indices back to game plies for correct game counts.
        result = {}
        for (window, ply), row in comparison.predict(root, settings).items():
            _, game, start = window.split("-")
            result[game, int(start) + ply] = row
        if len(result) != count:
            raise ValueError("duplicate or missing prediction")
        return result

    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        fit_bands.write_cases(root, windows)
        baseline = predict(comparison.BASELINE)
        candidate = predict({})
    report = {"obf_commit": REV, "engine_sha256": ENGINE, "nodes": 300000, "multipv": 2,
              "threads": 1, "hash_mb": 64, "windows": len(windows),
              "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=fit_bands.ROOT,
                                                text=True).strip(),
              "trials": {"grading-14": comparison.samples(baseline, baseline),
                         "defaults": comparison.samples(baseline, candidate)}}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
