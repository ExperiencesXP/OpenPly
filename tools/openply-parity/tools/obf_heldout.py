"""Freeze the open-brilly-finder held-out games as a public benchmark fixture (Python 3.12).

Source: https://github.com/Dash1971/open-brilly-finder (AGPL-3.0), Chess.com Game Review labels
for 77,696 moves in 1,005 games. The held-out split is FNV-1a-64(game_id) % 5 == 0, the same games
that parity_sweep.rs, fit_parity_curve.py and tools/openply-ml keep out of every fit. All 191 of
them are used whole, with every labelled ply. Player names, game ids and links are removed.

    python tools/openply-parity/tools/obf_heldout.py prepare --obf CHECKOUT --out DIR
    cargo run --release -p openply-parity -- import DIR/pgn --out DIR/corpus
    cargo run --release -p openply-parity -- eval DIR/corpus --engine STOCKFISH --threads 1
    python tools/openply-parity/tools/obf_heldout.py freeze --work DIR

`prepare` writes one anonymised PGN per game and the label table, `freeze` joins the imported
games, the frozen engine lines and the labels into spec/grading/obf-heldout-games.json.gz.
"""
import argparse
import csv
import gzip
import hashlib
import io
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[3]
FIXTURE = ROOT / "spec/grading/obf-heldout-games.json.gz"
LABELS = "studies/brilliant-exchange-2026-11-22/data/chesscom-review-moves.csv.gz"
LABELS_SHA = "a8976aa660fe437ea7e47415bc94eaf17109865f755b3464d501ef5a805d33c0"
PGN = "studies/brilliant-selective-2026-11-06/data/seven-accounts-last-12-months-chesscom-brilliants.pgn"
KEEP = ["Event", "Site", "Date", "Result", "WhiteElo", "BlackElo", "TimeControl"]
# open-brilly-finder decodes Game Review's numeric classes in the UI's order (9 = miss,
# 10 = blunder), but Chess.com's labels show those two codes the other way round: its "miss" rows
# walk into mate from equal positions and its "blunder" rows give up forced mates (see
# spec/grading/README.md, "Miss and Blunder in open-brilly-finder"). labels.json keeps the
# upstream text; the fixture stores the class Chess.com showed.
CHESSCOM_CLASS = {"miss": "blunder", "blunder": "miss"}


def fnv(text):
    """The same 64-bit FNV-1a hash as parity_sweep.rs."""
    result = 0xCBF29CE484222325
    for byte in text.encode():
        result ^= byte
        result = (result * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return result


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def games_in(pgn_text):
    """Split a PGN file into (headers, movetext) pairs."""
    for chunk in re.split(r"\n(?=\[Event )", pgn_text.strip()):
        head, _, moves = chunk.partition("\n\n")
        headers = dict(re.findall(r'^\[(\w+) "(.*)"\]$', head, re.M))
        yield headers, moves.strip()


def prepare(obf, out):
    labels_path = obf / LABELS
    if sha256(labels_path) != LABELS_SHA:
        raise SystemExit(f"{labels_path} does not match the pinned SHA-256")
    rows = [r for r in csv.DictReader(io.TextIOWrapper(gzip.open(labels_path), encoding="utf-8"))
            if fnv(r["game_id"]) % 5 == 0]
    ids = sorted({r["game_id"] for r in rows}, key=int)
    names = {gid: f"obf-heldout-{i:03d}" for i, gid in enumerate(ids, 1)}
    found = {}
    for headers, moves in games_in((obf / PGN).read_text(encoding="utf-8")):
        gid = headers.get("Link", "").rsplit("/", 1)[-1]
        if gid in names and gid not in found:
            found[gid] = (headers, moves)
    if missing := set(names) - set(found):
        raise SystemExit(f"{len(missing)} held-out games have no PGN")
    pgn_dir = out / "pgn"
    pgn_dir.mkdir(parents=True, exist_ok=True)
    for gid, name in names.items():
        headers, moves = found[gid]
        kept = {"White": "white", "Black": "black",
                **{k: headers[k] for k in KEEP if k in headers}}
        term = headers.get("Termination", "")
        for side in ("White", "Black"):
            if headers.get(side):
                term = term.replace(headers[side], side.lower())
        if term:
            kept["Termination"] = term
        text = "".join(f'[{k} "{v}"]\n' for k, v in kept.items()) + "\n" + moves + "\n"
        (pgn_dir / f"{name}.pgn").write_text(text, encoding="utf-8", newline="\n")
    labels = [{"case": names[r["game_id"]], "ply": int(r["ply"]), "uci": r["uci"],
               "label": r["chesscom_class"]} for r in rows]
    labels.sort(key=lambda r: (r["case"], r["ply"]))
    (out / "labels.json").write_text(json.dumps(labels) + "\n", encoding="utf-8")
    print(f"{len(names)} games, {len(labels)} labels -> {out}")


def freeze(work):
    labels = json.loads((work / "labels.json").read_text(encoding="utf-8"))
    by_case = {}
    for row in labels:
        by_case.setdefault(row["case"], {})[row["ply"]] = row
    cases = []
    for name in sorted(by_case):
        corpus = work / "corpus" / name
        game = json.loads((corpus / "game.json").read_text(encoding="utf-8"))
        evals = json.loads((corpus / "evals.json").read_text(encoding="utf-8"))
        if len(evals["positions"]) != len(game["moves"]) + 1:
            raise SystemExit(f"{name}: evals do not cover the game")
        moves = {m["ply"]: m for m in game["moves"]}
        for ply, row in by_case[name].items():
            # The review export drops promotion suffixes.
            if moves[ply]["uci"][:4] != row["uci"][:4]:
                raise SystemExit(f"{name} ply {ply}: label is for {row['uci']}, game has {moves[ply]['uci']}")
        cases.append({"name": name, "game": game, "evals": evals,
                      "labels": {str(p): CHESSCOM_CLASS.get(r["label"], r["label"])
                                 for p, r in sorted(by_case[name].items())}})
    data = {
        "source": "open-brilly-finder (https://github.com/Dash1971/open-brilly-finder, AGPL-3.0) "
                  "Chess.com Game Review labels, chesscom-review-moves.csv.gz SHA-256 " + LABELS_SHA
                  + " (its miss and blunder codes exchanged, see obf_heldout.py)"
                  + ". All 191 held-out games (FNV-1a-64(game_id) % 5 == 0, never used to fit grading), "
                  "every labelled ply. The games come from Brilliant-gallery accounts, so every game "
                  "contains a Chess.com Brilliant and the sample is strong and fast: Brilliant and Great "
                  "are far more common here than in ordinary play.",
        "selection": "game ids, links and player names omitted; cases numbered in game id order",
        "cases": cases,
    }
    raw = json.dumps(data, separators=(",", ":"), sort_keys=True).encode()
    with open(FIXTURE, "wb") as f, gzip.GzipFile(fileobj=f, mode="wb", mtime=0, compresslevel=9) as gz:
        gz.write(raw)
    print(f"{len(cases)} games, {sum(len(c['labels']) for c in cases)} labels -> {FIXTURE}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("prepare")
    p.add_argument("--obf", type=Path, required=True, help="open-brilly-finder checkout")
    p.add_argument("--out", type=Path, required=True)
    f = sub.add_parser("freeze")
    f.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.obf, args.out)
    else:
        freeze(args.work)


if __name__ == "__main__":
    main()
