"""Join the published Game Review table to frozen development searches.

Read only pinned data blobs. Never extract the archive to disk or run upstream code.
The original 120 development games and all historical holdouts are excluded.
"""
import argparse
from collections import Counter, defaultdict
import csv
import gzip
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tarfile

import chess.pgn

import disjoint_replay as external
import fit_bands
import obf_heldout as source

BASE = "studies/brilliant-selective-2026-11-06/"


def blob(repo, path):
    return subprocess.check_output(["git", "-C", repo, "show", f"{external.REV}:{path}"])


def reviews(repo):
    raw = blob(repo, source.LABELS)
    if hashlib.sha256(raw).hexdigest() != source.LABELS_SHA:
        raise ValueError("unexpected Game Review data")
    games = defaultdict(dict)
    for row in csv.DictReader(io.StringIO(gzip.decompress(raw).decode())):
        plies = games[row["game_id"]]
        ply = int(row["ply"])
        if ply in plies:
            raise ValueError("duplicate game and ply")
        plies[ply] = row
    if len(games) != 1005 or sum(map(len, games.values())) != 77696:
        raise ValueError("incomplete Game Review data")
    return games


def coverage(games):
    rows = [r for g in games.values() for r in g.values()]
    # The preferred move is reported only when it differs from the move played.
    for r in rows:
        preferred = r["played_is_best"] == "0"
        if preferred != bool(r["best_uci"]) or preferred != bool(r["best_eval_cp_white"] or r["best_mate_white"]):
            raise ValueError("inconsistent preferred move")
    return dict(games=len(games), moves=len(rows),
                preferred_move=sum(bool(r["best_uci"]) for r in rows),
                brilliant_by_played_is_best=Counter(r["played_is_best"] for r in rows
                                                   if r["chesscom_class"] == "brilliant"))


def split_games(games):
    signatures = {tuple(g[p]["uci"][:4] for p in range(1, len(g) + 1)) for g in games.values()}
    if len(signatures) != len(games):
        raise ValueError("duplicate game sequence")
    ids = sorted((g for g in games if source.fnv(g) % 5), key=int)
    existing = json.loads(gzip.decompress(fit_bands.FIXTURE.read_bytes()))["cases"]
    prior = {ids[int(c["name"].rsplit("-", 1)[1]) - 1] for c in existing}
    if len(ids) != 814 or len(prior) != 120:
        raise ValueError("changed development split")
    for case in existing:
        rows = games[ids[int(case["name"].rsplit("-", 1)[1]) - 1]]
        if [m["uci"][:4] for m in case["game"]["moves"]] != [rows[p]["uci"] for p in sorted(rows)]:
            raise ValueError("development index does not match stored game")
    return {gid: (f"extra-{i:03d}", "check" if source.fnv("brilliant-v1:" + gid) % 2 else "dev")
            for i, gid in enumerate(ids, 1) if gid not in prior}


def evidence(repo, selected):
    files = json.loads(blob(repo, BASE + "SOURCE-MANIFEST.json"))["files"]
    archives = defaultdict(dict)
    for f in files:
        path = f["member"]
        if not path.startswith(("research/brilliant-forest-auto-2026-11-06/replay",
                                "research/brilliant-fresh-witty-2026-11-06/")):
            continue
        if Path(path).stem in selected:
            archives[f["archive"]][path] = f["published_sha256"]
    seen = set()
    for archive, members in sorted(archives.items()):
        with tarfile.open(fileobj=io.BytesIO(blob(repo, BASE + archive)), mode="r|gz") as tar:
            for info in tar:
                if info.name not in members:
                    continue
                if not info.isfile() or info.size > 4_000_000:
                    raise ValueError("unexpected archive member")
                raw = tar.extractfile(info).read()
                if hashlib.sha256(raw).hexdigest() != members.pop(info.name):
                    raise ValueError("unexpected search data")
                payload = json.loads(raw)
                gid = Path(info.name).stem
                if (gid in seen or str(payload["game_id"]) != gid or not payload["complete"]
                        or payload["profile"] != {"depth": 12, "movetime": 500}):
                    raise ValueError(f"duplicate or inconsistent search for {gid}")
                seen.add(gid)
                yield gid, payload["initial"]
        if members:
            raise ValueError("missing archive member")


def position(board, snapshot):
    # The published scores use White's perspective. The grader wants side to move.
    current = snapshot["current"]
    lines = []
    for line in current["lines"]:
        pv = line["moves"]
        if not pv and board.is_game_over():
            continue
        check = board.copy(stack=False)
        for uci in pv:
            check.push_uci(uci)
        kind = "cp" if "cp" in line else "mate"
        score = dict(kind=kind, value=line[kind] if board.turn else -line[kind])
        lines.append(dict(uci=pv[0], score=score, pv=pv, depth=current["depth"]))
    return dict(fen=board.fen(), depth=current["depth"], lines=lines)


def cases(repo, games, split):
    selected = {gid: name for gid, (name, part) in split_games(games).items() if part == split}
    missing = selected.keys() & {"165975743666"}
    texts = {}
    for headers, moves in source.games_in(blob(repo, source.PGN).decode()):
        gid = headers.get("Link", "").rsplit("/", 1)[-1]
        if gid in selected:
            texts.setdefault(gid, (headers, moves))
    template = json.loads((fit_bands.ROOT / "spec/grading/short-game.json").read_bytes())["game"]
    # Replay only. Zero denotes unknown resource settings in these archived snapshots.
    profile = dict(id="stockfish", version="19-smallnet", weightsHash="unknown", backend="desktop",
                   threads=0, hashMb=0, epCurveVersion="1", protocolVersion=1)
    for gid, initial in evidence(repo, selected):
        name = selected.pop(gid)
        headers, text = texts[gid]
        pgn = chess.pgn.read_game(io.StringIO(text))
        if pgn.errors or len(initial) != len(games[gid]) + 1:
            raise ValueError(f"wrong game length for {name}")
        board = pgn.board()
        moves, positions, labels = [], [], {}
        for ply, move in enumerate(pgn.mainline_moves(), 1):
            row = games[gid][ply]
            if move.uci() != row["uci"] and not (move.promotion and move.uci()[:4] == row["uci"]):
                raise ValueError(f"wrong move for {name} ply {ply}")
            label = row["chesscom_class"]
            labels[ply] = source.CHESSCOM_CLASS.get(label, label)
            positions.append(position(board, initial[ply - 1]))
            san = board.san(move)
            board.push(move)
            moves.append(dict(ply=ply, uci=move.uci(), san=san, fen_after=board.fen()))
        if len(moves) != len(games[gid]):
            raise ValueError(f"incomplete PGN for {name}")
        positions.append(position(board, initial[-1]))
        players = {s: dict(name=s, rating=int(headers[s.title() + "Elo"])) for s in ("white", "black")}
        game = dict(template, id=name, initial_fen=positions[0]["fen"], platform="chesscom",
                    pgn="", result="*", termination=None, moves=moves, **players)
        evals = dict(game_id=name, profile=profile, positions=positions)
        yield dict(name=name, game=game, labels=labels, evals=evals)
    # One game has no complete initial search in this release.
    if selected.keys() != missing:
        raise ValueError("unexpected missing evaluations")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--obf", type=Path, required=True)
    parser.add_argument("--split", choices=("dev", "check"))
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    games = reviews(args.obf)
    print(json.dumps(coverage(games)), flush=True)
    if args.split:
        if not args.out:
            parser.error("--split requires --out")
        rows = list(cases(args.obf, games, args.split))
        print(args.split, len(rows), sum(len(c["labels"]) for c in rows), flush=True)
        args.out.write_bytes(gzip.compress(json.dumps(dict(split=args.split, cases=rows)).encode(), mtime=0))


if __name__ == "__main__":
    main()
