"""Add development games from open-brilly-finder with local evaluations (needs python-chess).

    python tools/openply-parity/tools/dev_games.py prepare --obf CHECKOUT --out DIR
    cargo run --release -p openply-parity -- import DIR/pgn --out DIR/corpus
    python tools/openply-parity/tools/dev_games.py eval --out DIR --engine STOCKFISH_18 --shard 0/4
    python tools/openply-parity/tools/dev_games.py freeze --out DIR

`prepare` draws a seeded sample of games that are neither held out nor in obf-dev-subset, `eval`
(one process per shard, resumable) searches every position with a fixed number of nodes, and
`freeze` writes spec/grading/obf-dev-more-games.json.gz. A fixed node count on one thread gives the
same lines on every machine.
"""
import argparse
import csv
import gzip
import io
import json
from pathlib import Path
import random
import subprocess

from obf_heldout import CHESSCOM_CLASS, KEEP, LABELS, LABELS_SHA, PGN, ROOT, fnv, games_in, sha256

SUBSET = ROOT / "spec/grading/obf-dev-subset-games.json.gz"
FIXTURE = ROOT / "spec/grading/obf-dev-more-games.json.gz"
SEED = 20261222
GAMES = 300
NODES = 250_000
# The Stockfish 18 release network, as in the other fixtures.
WEIGHTS = "a7345ce8c706c7e72ed5726d82065339"


def opening(moves):
    """Enough of a game to recognise it: the review export drops promotion suffixes."""
    return tuple(uci[:4] for uci in moves[:30])


def choose(rows, taken, count=GAMES, seed=SEED):
    """A seeded sample of game ids that are neither held out nor already used."""
    ids = sorted((g for g in rows if fnv(g) % 5 and opening([r["uci"] for r in rows[g]]) not in taken),
                 key=int)
    random.Random(seed).shuffle(ids)
    return ids[:count]


def prepare(obf, out):
    path = obf / LABELS
    if sha256(path) != LABELS_SHA:
        raise SystemExit(f"{path} does not match the pinned SHA-256")
    rows = {}
    for row in csv.DictReader(io.TextIOWrapper(gzip.open(path), encoding="utf-8")):
        rows.setdefault(row["game_id"], []).append(row)
    subset = json.loads(gzip.decompress(SUBSET.read_bytes()))["cases"]
    taken = {opening([m["uci"] for m in case["game"]["moves"]]) for case in subset}
    chosen = choose(rows, taken)
    found = {}
    for headers, moves in games_in((obf / PGN).read_text(encoding="utf-8")):
        game_id = headers.get("Link", "").rsplit("/", 1)[-1]
        if game_id in chosen:
            found.setdefault(game_id, (headers, moves))
    (out / "pgn").mkdir(parents=True)
    labels = {}
    for number, game_id in enumerate((g for g in chosen if g in found), 1):
        name = f"obf-dev-more-{number:03d}"
        headers, moves = found[game_id]
        kept = {"White": "white", "Black": "black", **{k: headers[k] for k in KEEP if k in headers}}
        text = "".join(f'[{k} "{v}"]\n' for k, v in kept.items()) + "\n" + moves + "\n"
        (out / "pgn" / f"{name}.pgn").write_text(text, encoding="utf-8", newline="\n")
        labels[name] = {r["ply"]: CHESSCOM_CLASS.get(r["chesscom_class"], r["chesscom_class"])
                        for r in rows[game_id]}
    (out / "labels.json").write_text(json.dumps(labels) + "\n", encoding="utf-8")
    print(f"{len(labels)} games -> {out}")


def parse_lines(output):
    """The last complete line of each MultiPV rank, without repeated first moves."""
    ranks = {}
    for text in output:
        words = text.split()
        if words[:1] != ["info"] or "multipv" not in words or "pv" not in words or "bound" in text:
            continue
        number = {k: int(words[words.index(k) + 1]) for k in ("depth", "nodes", "multipv")}
        at, pv = words.index("score"), words[words.index("pv") + 1:]
        ranks[number["multipv"]] = {
            "depth": number["depth"], "nodes": number["nodes"], "pv": pv, "uci": pv[0],
            "score": {"kind": words[at + 1], "value": int(words[at + 2])}}
    lines, seen = [], set()
    for rank in sorted(ranks):
        if ranks[rank]["uci"] not in seen:
            seen.add(ranks[rank]["uci"])
            lines.append(ranks[rank])
    return lines


class Engine:
    def __init__(self, path):
        self.process = subprocess.Popen([str(path)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        text=True, bufsize=1)
        self.ask("uci", "uciok")
        for option in ("Threads value 1", "Hash value 128", "MultiPV value 3"):
            self.send(f"setoption name {option}")

    def send(self, text):
        self.process.stdin.write(text + "\n")

    def ask(self, text, answer):
        self.send(text)
        output = []
        for line in self.process.stdout:
            output.append(line)
            if line.startswith(answer):
                return output
        raise SystemExit("the engine stopped")

    def search(self, fen):
        self.send(f"position fen {fen}")
        return parse_lines(self.ask(f"go nodes {NODES}", "bestmove"))


def evaluate(out, path, shard):
    import chess

    part, parts = map(int, shard.split("/"))
    engine = Engine(path)
    for folder in sorted((out / "corpus").iterdir())[part::parts]:
        if (folder / "evals.json").exists():
            continue
        game = json.loads((folder / "game.json").read_text(encoding="utf-8"))
        engine.send("ucinewgame")
        engine.ask("isready", "readyok")
        positions = []
        for fen in [game["initial_fen"], *(m["fen_after"] for m in game["moves"])]:
            lines = engine.search(fen) if any(chess.Board(fen).legal_moves) else []
            positions.append({"depth": lines[0]["depth"] if lines else 0, "fen": fen,
                              "lines": lines, "source": "desktop"})
        profile = {"backend": "desktop", "epCurveVersion": "1", "hashMb": 128, "id": "stockfish",
                   "protocolVersion": 1, "threads": 1, "version": "18", "weightsHash": WEIGHTS}
        partial = folder / "evals.partial"
        partial.write_text(json.dumps({"game_id": game["id"], "positions": positions,
                                       "profile": profile}), encoding="utf-8")
        partial.rename(folder / "evals.json")
        print(folder.name, flush=True)


def freeze(out, target=FIXTURE):
    labels = json.loads((out / "labels.json").read_text(encoding="utf-8"))
    cases = []
    for name in sorted(labels):
        folder = out / "corpus" / name
        cases.append({"name": name, "labels": labels[name],
                      **{part: json.loads((folder / f"{part}.json").read_text(encoding="utf-8"))
                         for part in ("game", "evals")}})
    data = {
        "source": "open-brilly-finder (https://github.com/Dash1971/open-brilly-finder, AGPL-3.0) "
                  "Chess.com Game Review labels, chesscom-review-moves.csv.gz SHA-256 " + LABELS_SHA
                  + " (its miss and blunder codes exchanged, see obf_heldout.py). "
                  f"{len(cases)} development games (FNV-1a-64(game_id) % 5 != 0, none of them in "
                  f"obf-dev-subset), a seeded sample (seed {SEED}), every labelled ply, evaluated by "
                  f"Stockfish 18 with {NODES} nodes per position and MultiPV 3.",
        "selection": "game ids, links and player names omitted",
        "cases": cases,
    }
    raw = json.dumps(data, separators=(",", ":"), sort_keys=True).encode()
    with open(target, "wb") as f, gzip.GzipFile(filename="", fileobj=f, mode="wb", mtime=0) as gz:
        gz.write(raw)
    print(f"{len(cases)} games, {sum(len(c['labels']) for c in cases)} labels -> {target}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["prepare", "eval", "freeze"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--obf", type=Path, help="prepare: open-brilly-finder checkout")
    parser.add_argument("--engine", type=Path, help="eval: Stockfish 18")
    parser.add_argument("--shard", default="0/1", help="eval: this process's part, like 0/4")
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.obf, args.out)
    elif args.command == "eval":
        evaluate(args.out, args.engine, args.shard)
    else:
        freeze(args.out)


if __name__ == "__main__":
    main()
