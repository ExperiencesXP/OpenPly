"""Loader for the open-brilly-finder chess.com Game Review dataset (stdlib only).

Source: github.com/Dash1971/open-brilly-finder (AGPL-3.0). The file is NOT committed; it is read from
OBF_CSV or the default path below and pinned by SHA-256.

Every row is one move with chess.com's own evaluation after it (White POV) and of its preferred move.
`load()` converts to mover POV and links each move to its predecessor in the same game.
"""
import csv
import gzip
import hashlib
import math
import os

DEFAULT = os.path.join(
    os.environ.get("OPENPLY_DATA", os.path.join(os.path.expanduser("~"), ".cache", "openply", "data")),
    "open-brilly-finder",
    "moves-with-context.csv.gz",
)
SHA256 = "6edaf4f9034fd21824059c9873203e3ea8754b4866a784597689edfef8423c22"
# The unjoined labels file (same rows, 11 columns) has SHA-256
# a8976aa660fe437ea7e47415bc94eaf17109865f755b3464d501ef5a805d33c0.
PATH = os.environ.get("OBF_CSV", DEFAULT)


def verify():
    h = hashlib.sha256()
    with open(PATH, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest() == SHA256


class Move:
    __slots__ = ("game", "ply", "uci", "label", "depth", "is_best", "before", "after", "prev",
                 "best_uci", "mover", "elo", "san", "fen", "capture", "check", "time_class", "prev_class")

    def __repr__(self):
        return f"<{self.game}:{self.ply} {self.uci} {self.label} {self.before}->{self.after}>"


def _score(cp, mate, sign):
    """Mover-POV score as ('cp', value) or ('mate', n) with n>0 = mover mates."""
    if mate not in ("", None):
        m = int(mate)
        # mate 0 = the mover has just delivered checkmate (depth-1 rows): the mover mates.
        return ("mate", sign * m if m else 0)
    if cp in ("", None):
        return None
    return ("cp", sign * float(cp))


def load(limit=None):
    """List of Move in file order; `prev` links to the preceding ply of the same game (or None)."""
    moves = []
    last = {}
    with gzip.open(PATH, "rt", encoding="utf-8", newline="") as f:
        for i, r in enumerate(csv.DictReader(f)):
            if limit and i >= limit:
                break
            ply = int(r["ply"])
            sign = 1 if ply % 2 == 1 else -1
            m = Move()
            m.game = r["game_id"]
            m.ply = ply
            m.uci = r["uci"]
            m.label = r["chesscom_class"]
            m.depth = int(r["depth"] or 0)
            m.is_best = r["played_is_best"] == "1"
            m.mover = sign
            m.after = _score(r["eval_cp_white"], r["mate_white"], sign)
            if m.is_best:
                m.before = m.after
            else:
                m.before = _score(r["best_eval_cp_white"], r["best_mate_white"], sign)
            m.best_uci = r["best_uci"]
            m.elo = int(r["mover_elo"]) if r.get("mover_elo") else None
            m.san = r.get("san", "")
            m.fen = r.get("fen_before", "")
            m.capture = r.get("is_capture") == "1"
            m.check = r.get("is_check") == "1"
            m.time_class = r.get("time_class", "")
            m.prev_class = r.get("prev_class", "")
            prev = last.get(m.game)
            m.prev = prev if prev is not None and prev.ply == ply - 1 else None
            last[m.game] = m
            moves.append(m)
    return moves


def split(moves, held_out=0.2):
    """Deterministic split by game id: (train, test)."""
    def is_test(game):
        digest = hashlib.md5(game.encode()).digest()[0]
        return digest < int(256 * held_out)

    train = [m for m in moves if not is_test(m.game)]
    test = [m for m in moves if is_test(m.game)]
    return train, test


def logistic_curve(scale, clamp=0.0, mate_base=3000.0, mate_per_move=0.0):
    def cp_of(score):
        kind, v = score
        if kind == "mate":
            mag = max(0.0, mate_base - mate_per_move * abs(v))
            x = mag if v > 0 else -mag
        else:
            x = v
        if clamp:
            x = max(-clamp, min(clamp, x))
        return x

    def ep(score):
        return 1.0 / (1.0 + math.exp(-cp_of(score) / scale))

    return ep
