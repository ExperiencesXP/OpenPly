"""Import the reviews found after grading-16 was frozen (../colab/later-reviews.csv).

Writes one corpus directory per group. Evaluate it with local_eval.py or any Stockfish 18 run,
then score it with `parity_sweep --root`. SecondBoard's review also shows Chess.com's loss per
move; `--curve` fits the rating slope to those losses without an engine.
"""

import argparse
import csv
import json
import math
from pathlib import Path
import re
from io import StringIO

import chess.pgn

import fit_bands
import under1500 as data

MANIFEST = Path(__file__).resolve().parents[1] / "colab/later-reviews.csv"
CHESSCOM = {"greatFind": "great"}
BANDS = {"excellent": 0, "good": 1, "inaccuracy": 2, "mistake": 3, "miss": 3, "blunder": 3}


def pgn_text(source, raw):
    """The PGN of a source file: itself, a field of a capture, or a fenced block of a note."""
    if source.endswith(".json"):
        return json.loads(raw)["pgn"]
    if source.endswith(".md"):
        lines = "\n".join(line.strip() for line in raw.splitlines())
        return re.search(r"```pgn\n(.*?)```", lines, re.S)[1]
    return raw


def parse(group, source, raw):
    game = chess.pgn.read_game(StringIO(pgn_text(source, raw)))
    if not game or game.errors or game.board().fen() != chess.STARTING_FEN:
        raise ValueError(f"illegal game in {source}")
    nodes = list(game.mainline())
    moves = [n.move.uci() for n in nodes]
    if source.endswith(".json"):
        rows = json.loads(raw)["positions"][1:]
        if [r["playedMoveLan"] for r in rows] != moves:
            raise ValueError(f"misaligned review in {source}")
        labels = {r["ply"]: CHESSCOM.get(r["classificationName"], r["classificationName"]) for r in rows}
    else:
        labels = data.marked_moves(nodes)
    if not labels:
        raise ValueError(f"no labels in {source}")
    clean = chess.pgn.Game()
    clean.headers.update(Site="Chess.com", White="White", Black="Black")
    for key in ("WhiteElo", "BlackElo", "TimeControl", "Result"):
        if key in game.headers:
            clean.headers[key] = game.headers[key]
    clean.add_line(game.mainline_moves())
    link = re.search(r"/live/(\d+)", game.headers.get("Link", ""))
    ratings = tuple(int(game.headers[s + "Elo"]) for s in ("White", "Black"))
    return data.Review(group, "later", link[1] if link else "", ratings, moves, str(clean), labels)


def load(cache):
    cache.mkdir(parents=True, exist_ok=True)
    with MANIFEST.open(encoding="utf-8") as file:
        rows = list(csv.DictReader(file))
    reviews = [parse(r["group"], r["source"], data.fetch(cache, r["source"], r["sha256"])) for r in rows]
    if len({r.name for r in reviews}) != len(reviews):
        raise ValueError("duplicate game")
    return rows, reviews


def write(reviews, out):
    games = data.import_games(reviews)
    for r in reviews:
        case = out / r.panel / r.name[:12]
        case.mkdir(parents=True, exist_ok=True)
        (case / "game.json").write_text(json.dumps(games[r.name]))
        moves = {}
        for ply, label in sorted(r.labels.items()):
            number = (ply + 1) // 2
            row = moves.setdefault(number, {"move": number, "white": None, "black": None})
            row["white" if ply % 2 else "black"] = label
        (case / "labels.json").write_text(json.dumps({"source": "chesscom", "moves": list(moves.values())}))


def losses(capture):
    """(label, best, after) of each ordinary move with a loss, in the mover's centipawns."""
    score, out = 100 * capture["book"]["score"], []
    for row in capture["positions"][1:]:
        side = 1 if row["color"] == "white" else -1
        after = score - side * 100 * (row["difference"] or 0)
        pair = (side * score, side * after)
        if row["classificationName"] in BANDS and row["difference"] and max(map(abs, pair)) < 1500:
            out.append((row["classificationName"], *pair))
        score = after
    return out


def table(source, name):
    body = source.split(f"const {name}:")[1].split("];")[0]
    return [(float(x), float(y)) for x, y in re.findall(r"\(([\d.]+), ([\d.]+)\),", body)]


def interpolate(knots, x):
    for (x0, y0), (x1, y1) in zip(knots, knots[1:]):
        if x <= x1:
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    return knots[-1][1]


def slope_fit(capture, slopes):
    """Bands reproduced per slope. This review's scores are on Stockfish's scale already."""
    source = (fit_bands.ROOT / "crates/openply-analysis/src/chesscom.rs").read_text(encoding="utf-8")
    units, curve = table(source, "UNITS"), table(source, "CURVE")

    def points(cp, factor):
        gain = interpolate(curve, interpolate(units, abs(cp) / factor))
        return math.copysign(gain, cp)

    rating = sum(int(x) for x in re.findall(r'Elo "(\d+)"', capture["pgn"])) / 2
    moves, result = losses(capture), {}
    for slope in slopes:
        factor = math.exp(slope * max(0, 2300 - rating) / 100)
        hits = 0
        for label, best, after in moves:
            loss = points(best, factor) - points(after, factor)
            hits += sum(loss > limit + 1e-9 for limit in (.02, .05, .10)) == BANDS[label]
        result[slope] = hits
    return len(moves), result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--curve", action="store_true")
    args = parser.parse_args()
    rows, reviews = load(args.cache)
    for group in dict.fromkeys(r["group"] for r in rows):
        part = [r for r in reviews if r.panel == group]
        print(group, len(part), "games", sum(len(r.moves) for r in part), "plies",
              sum(len(r.labels) for r in part), "labels")
    if args.out:
        write(reviews, args.out)
    if args.curve:
        row = next(r for r in rows if r["source"].endswith(".json"))
        capture = json.loads(data.fetch(args.cache, row["source"], row["sha256"]))
        count, hits = slope_fit(capture, [x / 200 for x in range(0, 17)])
        print("slope: bands reproduced of", count, hits)


if __name__ == "__main__":
    main()
