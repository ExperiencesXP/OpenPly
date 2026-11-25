#!/usr/bin/env python3
"""Resumable local Stockfish measurements for chess.com-labelled positions.

Only Python's standard library is used. Scores emitted by Stockfish are from the
side-to-move point of view; :func:`score_in_white_pov` is the single conversion
boundary used before scores are persisted or analysed.
"""

from __future__ import annotations

from collections import Counter, deque
from dataclasses import dataclass
import hashlib
from typing import Iterable


LABEL_QUOTAS = {
    "great": 96,
    "brilliant": 60,
    "best": 120,
    "excellent": 55,
    "good": 45,
    "inaccuracy": 35,
    "mistake": 45,
    "blunder": 35,
    "miss": 35,
    "book": 35,
    "forced": 39,
}
SAMPLE_TARGET = 600
SELECTION_RULE = (
    "Seed 20261125 by default. Include every row with mover_elo < 1500. Fill Great to 96 "
    "and Brilliant to 60 by seeded round-robin across time_class x rating_bucket x "
    "tactical/quiet strata. Greedily match every selected Great to a distinct, not already "
    "selected Best control by minimum absolute chess.com mover-eval difference (mate mapped "
    "to +/-7000 cp for matching only), hardest-to-match Great first and seeded hash tie-breaks. "
    "Fill Best to 120 and each remaining label to its fixed quota with the same stratified "
    "round-robin, then top up to 600 across label x time x rating x tactical strata if needed. "
    "Emit in seeded hash order so an interrupted run remains representative. Selection is deterministic "
    "for identical input rows and seed; labels are deliberately not sampled in corpus "
    "proportion, and Great/Brilliant positions are enriched."
)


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


def row_key(row: dict[str, str]) -> tuple[str, str]:
    return row["game_id"], row["ply"]


def rating_bucket(row: dict[str, str]) -> str:
    rating = int(row["mover_elo"])
    if rating < 1500:
        return "<1500"
    if rating < 1800:
        return "1500-1799"
    if rating < 2100:
        return "1800-2099"
    if rating < 2400:
        return "2100-2399"
    if rating < 2700:
        return "2400-2699"
    return "2700+"


def is_tactical(row: dict[str, str]) -> bool:
    return row.get("is_capture") == "1" or row.get("is_check") == "1"


def stable_order_key(seed: int, namespace: str, row: dict[str, str]) -> str:
    game_id, ply = row_key(row)
    return hashlib.sha256(f"{seed}:{namespace}:{game_id}:{ply}".encode()).hexdigest()


def mover_eval_cp(row: dict[str, str]) -> int:
    """Return chess.com's played-move eval in mover POV, mapping mate for matching only."""

    sign = 1 if row["fen_before"].split()[1] == "w" else -1
    if row.get("eval_cp_white"):
        return sign * int(row["eval_cp_white"])
    if row.get("mate_white"):
        mate_white = int(row["mate_white"])
        return sign * (7000 if mate_white > 0 else -7000)
    raise ValueError(f"row {row_key(row)} has neither chess.com cp nor mate eval")


def _selection_stratum(row: dict[str, str], include_label: bool = False) -> tuple[str, ...]:
    fields = (row["time_class"], rating_bucket(row), "tactical" if is_tactical(row) else "quiet")
    return (row["chesscom_class"], *fields) if include_label else fields


def _fill_stratified(
    selected: dict[tuple[str, str], dict[str, str]],
    candidates: list[dict[str, str]],
    target: int,
    seed: int,
    namespace: str,
    role: str,
    label: str | None = None,
    include_label_in_strata: bool = False,
) -> None:
    needed = target - len(selected) if label is None else target - sum(
        row["chesscom_class"] == label for row in selected.values()
    )
    if needed <= 0:
        return
    groups: dict[tuple[str, ...], deque[dict[str, str]]] = {}
    for row in candidates:
        key = row_key(row)
        if key in selected or (label is not None and row["chesscom_class"] != label):
            continue
        groups.setdefault(_selection_stratum(row, include_label_in_strata), deque()).append(row)
    for stratum, group in groups.items():
        groups[stratum] = deque(sorted(group, key=lambda row: stable_order_key(seed, namespace, row)))
    while needed and any(groups.values()):
        for stratum in sorted(groups):
            group = groups[stratum]
            if not group:
                continue
            source = group.popleft()
            selected_row = dict(source)
            selected_row["_sample_role"] = role
            selected[row_key(source)] = selected_row
            needed -= 1
            if needed == 0:
                return


def select_sample(rows: list[dict[str, str]], seed: int = 20261125) -> list[dict[str, str]]:
    """Select the deterministic, enriched 600-row sample described by SELECTION_RULE."""

    if len({row_key(row) for row in rows}) != len(rows):
        raise ValueError("game_id+ply must be unique in the source corpus")
    selected: dict[tuple[str, str], dict[str, str]] = {}
    for source in rows:
        if int(source["mover_elo"]) < 1500:
            row = dict(source)
            row["_sample_role"] = "low_rating"
            selected[row_key(source)] = row

    _fill_stratified(
        selected, rows, LABEL_QUOTAS["great"], seed, "great", "great_stratified", "great"
    )
    _fill_stratified(
        selected,
        rows,
        LABEL_QUOTAS["brilliant"],
        seed,
        "brilliant",
        "brilliant_stratified",
        "brilliant",
    )

    control_candidates = [
        (row, mover_eval_cp(row), stable_order_key(seed, "match-control", row))
        for row in rows
        if row["chesscom_class"] == "best" and row_key(row) not in selected
    ]
    great_rows = sorted(
        (row for row in selected.values() if row["chesscom_class"] == "great"),
        key=lambda row: (
            -min(abs(candidate[1] - mover_eval_cp(row)) for candidate in control_candidates),
            stable_order_key(seed, "match-great", row),
        ),
    )
    available_controls = control_candidates.copy()
    for great in great_rows:
        if not available_controls:
            raise ValueError("not enough distinct Best rows for Great controls")
        great_eval = mover_eval_cp(great)
        control, _, _ = min(
            available_controls, key=lambda candidate: (abs(candidate[1] - great_eval), candidate[2])
        )
        selected_control = dict(control)
        selected_control["_sample_role"] = "great_control"
        selected_control["_matched_great_key"] = ":".join(row_key(great))
        selected[row_key(control)] = selected_control
        available_controls = [item for item in available_controls if row_key(item[0]) != row_key(control)]

    for label, target in LABEL_QUOTAS.items():
        if label in {"great", "brilliant"}:
            continue
        _fill_stratified(selected, rows, target, seed, f"fill-{label}", f"{label}_stratified", label)
    _fill_stratified(
        selected,
        rows,
        min(SAMPLE_TARGET, len(rows)),
        seed,
        "top-up",
        "top_up",
        include_label_in_strata=True,
    )
    return sorted(selected.values(), key=lambda row: stable_order_key(seed, "output", row))


def selection_counts(rows: list[dict[str, str]]) -> dict[str, dict[str, int]]:
    """Small, serialisable selection audit for the run summary."""

    return {
        "labels": dict(sorted(Counter(row["chesscom_class"] for row in rows).items())),
        "time_classes": dict(sorted(Counter(row["time_class"] for row in rows).items())),
        "rating_buckets": dict(sorted(Counter(rating_bucket(row) for row in rows).items())),
        "tactical": dict(
            sorted(Counter("tactical" if is_tactical(row) else "quiet" for row in rows).items())
        ),
        "roles": dict(sorted(Counter(row["_sample_role"] for row in rows).items())),
    }
