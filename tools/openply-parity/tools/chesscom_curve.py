"""Measure Chess.com's expected-points curve and its centipawns (needs numpy and scipy).

    python tools/openply-parity/tools/chesscom_curve.py --moves chesscom-review-moves.csv.gz

The open-brilly-finder table carries Chess.com's own evaluation of every reviewed move and of its
best move, next to the label. Two things follow without looking at a single OpenPly grade:

* **curve**: Chess.com publishes the bands (0.02 / 0.05 / 0.10 expected points) but not the curve.
  Every Excellent, Good, Inaccuracy and Mistake says between which bounds its curve must fall from
  one evaluation to the other. A linear program finds the rising, symmetric curve that breaks the
  fewest of those bounds. `check` measures it on the half of the games left out of the fit.
* **units**: the same positions evaluated by Stockfish 18 (the development fixtures) give the median
  Chess.com evaluation at each Stockfish evaluation.

The output is the two tables in crates/openply-analysis/src/chesscom.rs. Held-out games are skipped.
"""
import argparse
import csv
import gzip
import io
import json
from pathlib import Path
import zlib

from obf_heldout import CHESSCOM_CLASS, LABELS_SHA, ROOT, fnv, sha256

FIXTURES = [ROOT / "spec/grading/obf-dev-subset-games.json.gz",
            ROOT / "spec/grading/obf-dev-more-games.json.gz"]
CURVE_KNOTS = [0, 15, 30, 45, 60, 75, 90, 105, 120, 135, 150, 170, 190, 215, 240, 270, 300, 340,
               380, 430, 500, 600, 700, 850, 1000, 1200, 1500]
UNIT_KNOTS = [25, 50, 75, 100, 125, 150, 175, 200, 225, 250, 275, 300, 350, 400, 450, 500, 600,
              700, 800, 1000]
EDGES = [0.0, 0.02, 0.05, 0.10]
BANDS = {"excellent": 0, "good": 1, "inaccuracy": 2, "mistake": 3, "blunder": 3}
# Lost positions follow a material rule instead of the bands.
MIN_BEST_CP = -100


def read_moves(path):
    """Development rows by game: ply, move, class, evaluations from the mover's side."""
    if sha256(path) != LABELS_SHA:
        raise SystemExit(f"{path} does not match the pinned SHA-256")
    games = {}
    with gzip.open(path) as raw:
        for row in csv.DictReader(io.TextIOWrapper(raw, encoding="utf-8")):
            if fnv(row["game_id"]) % 5:
                games.setdefault(row["game_id"], []).append(parse_row(row))
    return games


def parse_row(row):
    ply = int(row["ply"])
    side = 1 if ply % 2 else -1
    best_played = row["played_is_best"] == "1"

    def cp(value, mate):
        return None if mate or not value else float(value) * side

    after = cp(row["eval_cp_white"], row["mate_white"])
    best = after if best_played else cp(row["best_eval_cp_white"], row["best_mate_white"])
    label = CHESSCOM_CLASS.get(row["chesscom_class"], row["chesscom_class"])
    return {"ply": ply, "uci": row["uci"], "class": label, "best": best, "after": after,
            "best_played": best_played}


def bounds(games):
    """(best, after, band, half) of every move whose label pins the curve."""
    for game_id, rows in games.items():
        half = zlib.crc32(game_id.encode()) % 2
        for row in rows:
            best, after = row["best"], row["after"]
            if (not row["best_played"] and row["class"] in BANDS and best is not None
                    and after is not None and MIN_BEST_CP < best < 1500 and after > -1500
                    and after < best):
                yield best, after, BANDS[row["class"]], half


def basis(np, sp, cp):
    """Rows that interpolate a symmetric curve (0 at 0) between its knots."""
    knots = np.array(CURVE_KNOTS, float)
    size = np.abs(cp)
    i = np.clip(np.searchsorted(knots, size, side="right") - 1, 0, len(knots) - 2)
    share = (size - knots[i]) / (knots[i + 1] - knots[i])
    n = np.arange(len(cp))
    return sp.csr_matrix((np.r_[np.sign(cp) * (1 - share), np.sign(cp) * share],
                          (np.r_[n, n], np.r_[i, i + 1])), (len(cp), len(knots)))


def fit_curve(np, sp, linprog, drop, band, margin=0.0015):
    """Least total violation of the published bounds, as a linear program."""
    n, k = drop.shape
    low = np.array(EDGES)[band] + margin * (band > 0)
    high = np.where(band == 3, 9.0, np.r_[EDGES[1:], 9.0][band])
    slack = sp.eye(n)
    rising = sp.hstack([sp.diags([1.0, -1.0], [0, 1], (k - 1, k)), sp.csr_matrix((k - 1, n))])
    a = sp.vstack([sp.hstack([-drop, -slack]), sp.hstack([drop, -slack]), rising])
    b = np.r_[-low, high, np.zeros(k - 1)]
    result = linprog(np.r_[np.zeros(k), np.ones(n)], A_ub=a, b_ub=b, method="highs",
                     bounds=[(0, 0)] + [(0, 0.5)] * (k - 1) + [(0, None)] * n)
    if not result.success:
        raise SystemExit(result.message)
    return result.x[:k]


def agreement(np, loss, band):
    return float(np.mean(np.digitize(loss, EDGES[1:], right=True) == band))


def curve(games):
    import numpy as np
    import scipy.sparse as sp
    from scipy.optimize import linprog

    best, after, band, half = map(np.array, zip(*bounds(games)))
    drop = basis(np, sp, best) - basis(np, sp, after)
    checks = []
    for part in (0, 1):
        fitted = fit_curve(np, sp, linprog, drop[half == part], band[half == part])
        checks.append(agreement(np, drop[half != part] @ fitted, band[half != part]))
    print(f"curve: {len(band)} moves; bands reproduced in the other half of the games: "
          + ", ".join(f"{100 * c:.1f}%" for c in checks))
    values = fit_curve(np, sp, linprog, drop, band)
    return [(knot, round(float(v), 3)) for knot, v in zip(CURVE_KNOTS, values)]


def pairs(games, cases):
    """(Stockfish, Chess.com) evaluations of the positions after each reviewed move, same side."""
    by_moves = {}
    for rows in games.values():
        by_moves.setdefault(tuple(r["uci"][:4] for r in rows[:30]), rows)
    for case in cases:
        moves = [m["uci"][:4] for m in case["game"]["moves"]]
        rows = next((r for key, r in by_moves.items() if tuple(moves[:len(key)]) == key), None)
        if rows is None:
            raise SystemExit(f"{case['name']}: no reviewed game has these moves")
        positions = case["evals"]["positions"]
        for row in rows:
            lines = positions[row["ply"]]["lines"] if row["ply"] < len(positions) else []
            if row["after"] is not None and lines and lines[0]["score"]["kind"] == "cp":
                yield -lines[0]["score"]["value"], row["after"]


def units(rows):
    """Median Chess.com evaluation near each Stockfish evaluation, both sides folded together."""
    import statistics

    folded = [(abs(ours), theirs if ours > 0 else -theirs) for ours, theirs in rows if ours]
    table = [(0, 0)]
    for knot in UNIT_KNOTS:
        reach = max(6, knot * 0.08)
        near = [theirs for ours, theirs in folded if abs(ours - knot) < reach]
        table.append((knot, round(statistics.median(near))))
    print(f"units: {len(folded)} positions")
    return table


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--moves", type=Path, required=True, help="chesscom-review-moves.csv.gz")
    args = parser.parse_args()
    games = read_moves(args.moves)
    cases = [c for f in FIXTURES for c in json.loads(gzip.decompress(f.read_bytes()))["cases"]]
    for name, table in (("CURVE", curve(games)), ("UNITS", units(pairs(games, cases)))):
        print(f"{name}: " + ", ".join(f"({x}, {y})" for x, y in table))


if __name__ == "__main__":
    main()
