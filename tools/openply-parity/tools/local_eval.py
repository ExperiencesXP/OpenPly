#!/usr/bin/env python3
"""Resumable local Stockfish measurements for chess.com-labelled positions.

Only Python's standard library is used. Scores emitted by Stockfish are from the
side-to-move point of view; :func:`score_in_white_pov` is the single conversion
boundary used before scores are persisted or analysed.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Iterable


@dataclass(frozen=True)
class Score:
    """A UCI score in the point of view documented by its context."""

    cp: int | None = None
    mate: int | None = None

    def __post_init__(self) -> None:
        if (self.cp is None) == (self.mate is None):
            raise ValueError("exactly one of cp and mate is required")


@dataclass(frozen=True)
class InfoLine:
    """The fields needed from one Stockfish ``info`` response."""

    depth: int
    multipv: int
    score: Score
    uci: str
    pv: list[str]
    nodes: int | None
    time_ms: int | None
    bound: str | None


def _integer_after(tokens: list[str], name: str, default: int | None = None) -> int | None:
    try:
        return int(tokens[tokens.index(name) + 1])
    except (ValueError, IndexError):
        return default


def parse_info(line: str) -> InfoLine | None:
    """Parse a scored UCI info line, returning ``None`` for other engine output."""

    tokens = line.split()
    if len(tokens) < 2 or tokens[0] != "info" or "score" not in tokens or "pv" not in tokens:
        return None
    depth = _integer_after(tokens, "depth")
    if depth is None:
        return None
    try:
        score_index = tokens.index("score")
        score_kind = tokens[score_index + 1]
        score_value = int(tokens[score_index + 2])
        pv_index = tokens.index("pv")
        pv = list(tokens[pv_index + 1 :])
    except (ValueError, IndexError):
        return None
    if score_kind not in {"cp", "mate"} or not pv:
        return None
    score = Score(cp=score_value) if score_kind == "cp" else Score(mate=score_value)
    bound = next((token for token in ("lowerbound", "upperbound") if token in tokens), None)
    return InfoLine(
        depth=depth,
        multipv=_integer_after(tokens, "multipv", 1) or 1,
        score=score,
        uci=pv[0],
        pv=pv,
        nodes=_integer_after(tokens, "nodes"),
        time_ms=_integer_after(tokens, "time"),
        bound=bound,
    )


def latest_lines(infos: Iterable[InfoLine]) -> list[InfoLine]:
    """Keep the deepest (then most recent) scored PV for each MultiPV rank."""

    deepest: dict[int, InfoLine] = {}
    for info in infos:
        previous = deepest.get(info.multipv)
        if previous is None or info.depth >= previous.depth:
            deepest[info.multipv] = info
    return [deepest[rank] for rank in sorted(deepest)]


def score_in_white_pov(score: Score, fen: str) -> Score:
    """Convert a side-to-move UCI score to White POV using the FEN active colour."""

    fields = fen.split()
    if len(fields) < 2 or fields[1] not in {"w", "b"}:
        raise ValueError("FEN has no valid active-colour field")
    sign = 1 if fields[1] == "w" else -1
    if score.cp is not None:
        return Score(cp=sign * score.cp)
    if score.mate is None:  # Narrowed by Score's invariant; keeps type checkers explicit.
        raise AssertionError("score lost its mate value")
    return Score(mate=sign * score.mate)
