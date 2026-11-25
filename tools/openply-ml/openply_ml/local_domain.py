"""Read-only adaptation of local Stockfish evaluations to the exported feature contract."""

from __future__ import annotations

from collections.abc import Mapping
from typing import Any


def _cp(value: int | None, scale: float) -> str:
    return "" if value is None else str(round(value * scale))


def _mate(value: int | None) -> str:
    return "" if value is None else str(value)


def _local_is_best(record: Mapping[str, Any], policy: str) -> bool:
    before = record["local_before"]
    exact = before["best_uci"] == record["uci"]
    if policy == "exact":
        return exact
    if policy != "same_search_score":
        raise ValueError(f"unknown local Best policy: {policy}")
    if exact:
        return True
    played = before.get("played_move")
    return bool(
        played is not None
        and (played["cp_white"] is not None or played["mate_white"] is not None)
        and played["cp_white"] == before["best_cp_white"]
        and played["mate_white"] == before["best_mate_white"]
    )


def local_feature_row(
    record: Mapping[str, Any], *, cp_scale: float = 1.0, best_policy: str = "same_search_score"
) -> dict[str, str]:
    """Use local before/after scores and the selected deterministic-Best policy.

    ``same_search_score`` accepts the exact engine move or an identically scored multipv line;
    ``exact`` is an ablation using only UCI equality. The supplied scale is a diagnostic input,
    not a learned or validated constant. Mate distances are never scaled. Centipawns are rounded
    because the native ``Features`` API uses integer cp.
    """

    if cp_scale <= 0.0:
        raise ValueError("cp_scale must be positive")
    before = record["local_before"]
    after = record["local_after"]
    chesscom = record["chesscom"]
    return {
        "game_id": str(record["game_id"]),
        "chesscom_class": str(record["chesscom_class"]),
        "played_is_best": "1" if _local_is_best(record, best_policy) else "0",
        "eval_cp_white": _cp(after["best_cp_white"], cp_scale),
        "mate_white": _mate(after["best_mate_white"]),
        "best_eval_cp_white": _cp(before["best_cp_white"], cp_scale),
        "best_mate_white": _mate(before["best_mate_white"]),
        "mover_elo": str(record["mover_elo"]),
        "time_class": str(record["time_class"]),
        "fen_before": str(record["fen_before"]),
        "is_capture": str(chesscom["is_capture"]),
        "is_check": str(chesscom["is_check"]),
        "prev_class": str(chesscom["prev_class"]),
    }
