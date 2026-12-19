"""Build a GameEvals fixture for one archive game with local Stockfish.

Every case in spec/grading/chesscom-reference-games.json carries its own stored evaluations, so a
new reference game has to be analysed exactly once, reproducibly. This script reads the game from a
*scratch copy* of an OpenPly archive (never the live one) and writes the `evals` object in the shape
that fixture uses (Stockfish, MultiPV 3, two threads, the depth given).

Usage: python docs/tools/build_reference_evals.py <sqlite-copy> <game-id> <out.json> [depth]

Then paste the file's content as the case's `evals`, rename the players and clear `pgn`/`tags` so
the fixture stays anonymous, and add the label case with its `label_source`.
"""
import json
import os
import re
import sqlite3
import subprocess
import sys

# Path to a local Stockfish binary: set OPENPLY_TEST_STOCKFISH (or put `stockfish` on PATH).
SF = os.environ.get("OPENPLY_TEST_STOCKFISH", "stockfish")
MULTIPV = 3
THREADS = 2
HASH_MB = 256

db, game_id, out, *rest = sys.argv[1:]
DEPTH = int(rest[0]) if rest else 20

conn = sqlite3.connect(db)
row = conn.execute("select game_json from games where id=?", (game_id,)).fetchone()
game = json.loads(row[0])

start_fen = game["initial_fen"] or "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
fens = [start_fen] + [m["fen_after"] for m in game["moves"]]

proc = subprocess.Popen(
    [SF], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1
)


def send(line):
    proc.stdin.write(line + "\n")
    proc.stdin.flush()


def wait(prefix):
    lines = []
    while True:
        line = proc.stdout.readline().strip()
        if not line:
            continue
        lines.append(line)
        if line.startswith(prefix):
            return lines


send("uci")
wait("uciok")
send("setoption name Threads value %d" % THREADS)
send("setoption name Hash value %d" % HASH_MB)
send("setoption name MultiPV value %d" % MULTIPV)
send("isready")
wait("readyok")

positions = []
for i, fen in enumerate(fens):
    send("position fen %s" % fen)
    send("go depth %d" % DEPTH)
    lines = wait("bestmove")
    best = {}
    depth = 0
    nodes = 0
    for line in lines:
        if not line.startswith("info ") or " pv " not in line:
            continue
        m = re.search(r"\bmultipv (\d+)", line)
        multipv = int(m.group(1)) if m else 1
        if multipv > MULTIPV:
            continue
        d = re.search(r"\bdepth (\d+)", line)
        n = re.search(r"\bnodes (\d+)", line)
        score = re.search(r"\bscore (cp|mate) (-?\d+)", line)
        if not score:
            continue
        pv = line.split(" pv ", 1)[1].split()
        depth = max(depth, int(d.group(1)) if d else 0)
        if n:
            nodes = max(nodes, int(n.group(1)))
        if score.group(1) == "cp":
            value = {"kind": "cp", "value": int(score.group(2))}
        else:
            value = {"kind": "mate", "value": int(score.group(2))}
        best[multipv] = {
            "uci": pv[0],
            "score": value,
            "pv": pv,
            "depth": int(d.group(1)) if d else 0,
            "nodes": int(n.group(1)) if n else None,
        }
    ordered = [best[k] for k in sorted(best)]
    if not ordered:
        raise SystemExit("no eval for position %d" % i)
    positions.append({"fen": fen, "depth": depth, "lines": ordered})
    print("pos %d/%d depth %d best %s" % (i, len(fens) - 1, depth, ordered[0]["uci"]), flush=True)

send("quit")

evals = {
    "game_id": game["id"],
    "profile": {
        "id": "stockfish",
        "version": "19",
        "weightsHash": "7cb8b1aa3503053484c9cc933a9df546",
        "backend": "desktop",
        "threads": THREADS,
        "hashMb": HASH_MB,
        "epCurveVersion": "1",
        "protocolVersion": 1,
    },
    "positions": positions,
}
with open(out, "w", encoding="utf-8") as fh:
    json.dump(evals, fh, indent=1)
    fh.write("\n")
print("wrote", out, len(positions), "positions")
