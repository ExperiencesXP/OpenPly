"""Features derived solely from a local MultiPV search and sequential review context.

All persisted scores are White POV. Multiplying by the mover's colour sign is therefore sufficient
for both before and after scores; adding another side-to-move flip would double-negate Black.
Mate distances already describe the searched position, unlike the original CSV's after-move mate
fields, so no synthetic extra ply is added to the before distance.
"""

from __future__ import annotations

import math
from collections.abc import Mapping
from typing import Any

from .features import PREVIOUS_CLASSES, TIME_CLASSES

_LOCAL_BASE_FEATURES = (
    "best_score_cp",
    "played_score_cp",
    "after_score_cp",
    "same_search_loss_cp",
    "after_loss_cp",
    "classification_loss_cp",
    "abs_best_score_cp",
    "abs_after_score_cp",
    "ep_best",
    "ep_played",
    "ep_after",
    "ep_same_search_loss",
    "ep_after_loss",
    "ep_classification_loss",
    "ep_core_classification_loss",
    "ep_tail_classification_loss",
    "second_score_cp",
    "best_second_gap_cp",
    "ep_second_best",
    "ep_best_second_gap",
    "best_mate",
    "played_mate",
    "after_mate",
    "second_mate",
    "best_is_mate",
    "played_is_mate",
    "after_is_mate",
    "second_is_mate",
    "played_multipv_rank",
    "played_in_multipv",
    "engine_choice",
    "same_search_best",
    "is_capture",
    "is_check",
)
_CATEGORICAL_FEATURES = (
    *(f"prev_{label}" for label in PREVIOUS_CLASSES),
    "prev_unknown",
    *(f"time_{label}" for label in TIME_CLASSES),
    "time_unknown",
)


def local_feature_names(*, include_rating: bool) -> tuple[str, ...]:
    """Return the stable local-model feature order."""

    rating = ("mover_elo",) if include_rating else ()
    return (*_LOCAL_BASE_FEATURES, *rating, *_CATEGORICAL_FEATURES)


def _mover_sign(record: Mapping[str, Any]) -> int:
    fields = str(record.get("fen_before") or "").split()
    if len(fields) < 2 or fields[1] not in {"w", "b"}:
        raise ValueError("fen_before must contain a side-to-move field")
    return 1 if fields[1] == "w" else -1


def _score(cp: int | None, mate: int | None, sign: int) -> tuple[float, float, float]:
    """Return mover-relative CP-equivalent, signed mate distance and a mate flag."""

    if mate is not None:
        oriented = sign * mate
        # Mate 0 means the mover has just delivered checkmate (a mover win), exactly as in the
        # chess.com feature set (features._score); a White-POV 0 carries no sign of its own.
        distance = 1 if mate == 0 else abs(oriented)
        signed_distance = distance if mate == 0 or oriented > 0 else -distance
        return (7000.0 if signed_distance > 0 else -7000.0), float(signed_distance), 1.0
    if cp is None:
        return math.nan, 0.0, 0.0
    return float(sign * cp), 0.0, 0.0


def _search_score(
    search: Mapping[str, Any], cp_key: str, mate_key: str, sign: int
) -> tuple[float, float, float]:
    return _score(search.get(cp_key), search.get(mate_key), sign)


def _logistic(value: float) -> float:
    if value >= 0.0:
        return 1.0 / (1.0 + math.exp(-value))
    exponential = math.exp(value)
    return exponential / (1.0 + exponential)


def _ep(score: float, scale: float) -> float:
    return _logistic(score / scale)


def _combined_ep(score: float) -> float:
    return 0.85 * _ep(score, 125.0) + 0.15 * _ep(score, 3300.0)


def _positive_loss(before: float, after: float) -> float:
    return max(0.0, before - after)


def _classification_loss(
    best: float, played: float, after: float, third: float
) -> float:
    """Port the public analysis adapter's same-search/last-line loss selection."""

    if not math.isnan(played):
        return _positive_loss(best, played)
    if math.isnan(best) or math.isnan(after):
        return math.nan
    after_search = _positive_loss(best, after)
    if math.isnan(third):
        return after_search
    return max(after_search, _positive_loss(best, third))


def local_same_search_best(record: Mapping[str, Any], *, policy: str = "same_search_score") -> bool:
    """Apply grading-6's exact-choice or identically scored same-search Best rule."""

    before = record["local_before"]
    exact = before.get("best_uci") == record["uci"]
    if policy == "exact":
        return bool(exact)
    if policy != "same_search_score":
        raise ValueError(f"unknown local Best policy: {policy}")
    if exact:
        return True
    played = before.get("played_move")
    return bool(
        played is not None
        and (played.get("cp_white") is not None or played.get("mate_white") is not None)
        and played.get("cp_white") == before.get("best_cp_white")
        and played.get("mate_white") == before.get("best_mate_white")
    )


def local_native_input(record: Mapping[str, Any]) -> dict[str, Any]:
    """Return the identity-free raw input consumed by native local inference."""

    before = record["local_before"]
    after = record["local_after"]
    played = before.get("played_move") or {}
    chesscom = record["chesscom"]
    return {
        "played_is_best": local_same_search_best(record),
        "engine_choice": before.get("best_uci") == record["uci"],
        "mover_is_white": _mover_sign(record) == 1,
        "best_eval_cp_white": before.get("best_cp_white"),
        "best_mate_white": before.get("best_mate_white"),
        "played_eval_cp_white": played.get("cp_white"),
        "played_mate_white": played.get("mate_white"),
        "second_eval_cp_white": before.get("second_cp_white"),
        "second_mate_white": before.get("second_mate_white"),
        "third_eval_cp_white": before.get("third_cp_white"),
        "third_mate_white": before.get("third_mate_white"),
        "after_eval_cp_white": after.get("best_cp_white"),
        "after_mate_white": after.get("best_mate_white"),
        "played_multipv_rank": played.get("multipv"),
        "mover_elo": record.get("mover_elo"),
        "is_capture": chesscom.get("is_capture") == "1",
        "is_check": chesscom.get("is_check") == "1",
        "previous_class": chesscom.get("prev_class") or None,
        "time_class": record.get("time_class") or None,
    }


def local_engineered_features(
    record: Mapping[str, Any], *, include_rating: bool = True
) -> dict[str, float]:
    """Convert one local JSONL record into the native local-model feature mapping."""

    sign = _mover_sign(record)
    before = record["local_before"]
    after = record["local_after"]
    played = before.get("played_move")
    best_cp, best_mate, best_is_mate = _search_score(
        before, "best_cp_white", "best_mate_white", sign
    )
    second_cp, second_mate, second_is_mate = _search_score(
        before, "second_cp_white", "second_mate_white", sign
    )
    third_cp, _, _ = _search_score(before, "third_cp_white", "third_mate_white", sign)
    after_cp, after_mate, after_is_mate = _search_score(
        after, "best_cp_white", "best_mate_white", sign
    )
    if played is None:
        played_cp, played_mate, played_is_mate = math.nan, 0.0, 0.0
        played_rank = math.nan
    else:
        played_cp, played_mate, played_is_mate = _search_score(
            played, "cp_white", "mate_white", sign
        )
        rank = played.get("multipv")
        played_rank = float(rank) if rank is not None else math.nan

    same_search_loss = best_cp - played_cp
    after_loss = best_cp - after_cp
    classification_loss = _classification_loss(best_cp, played_cp, after_cp, third_cp)
    ep_best = _combined_ep(best_cp)
    ep_played = _combined_ep(played_cp)
    ep_after = _combined_ep(after_cp)
    ep_second = _combined_ep(second_cp)
    ep_third = _combined_ep(third_cp)
    ep_same_loss = _positive_loss(ep_best, ep_played)
    ep_after_loss = _positive_loss(ep_best, ep_after)
    ep_classification_loss = _classification_loss(ep_best, ep_played, ep_after, ep_third)

    def component_loss(scale: float) -> float:
        return _classification_loss(
            _ep(best_cp, scale),
            _ep(played_cp, scale),
            _ep(after_cp, scale),
            _ep(third_cp, scale),
        )

    best = local_same_search_best(record)
    chesscom = record["chesscom"]
    features = {
        "best_score_cp": best_cp,
        "played_score_cp": played_cp,
        "after_score_cp": after_cp,
        "same_search_loss_cp": same_search_loss,
        "after_loss_cp": after_loss,
        "classification_loss_cp": classification_loss,
        "abs_best_score_cp": abs(best_cp),
        "abs_after_score_cp": abs(after_cp),
        "ep_best": ep_best,
        "ep_played": ep_played,
        "ep_after": ep_after,
        "ep_same_search_loss": ep_same_loss,
        "ep_after_loss": ep_after_loss,
        "ep_classification_loss": ep_classification_loss,
        "ep_core_classification_loss": component_loss(125.0),
        "ep_tail_classification_loss": component_loss(3300.0),
        "second_score_cp": second_cp,
        "best_second_gap_cp": best_cp - second_cp,
        "ep_second_best": ep_second,
        "ep_best_second_gap": _positive_loss(ep_best, ep_second),
        "best_mate": best_mate,
        "played_mate": played_mate,
        "after_mate": after_mate,
        "second_mate": second_mate,
        "best_is_mate": best_is_mate,
        "played_is_mate": played_is_mate,
        "after_is_mate": after_is_mate,
        "second_is_mate": second_is_mate,
        "played_multipv_rank": played_rank,
        "played_in_multipv": float(played is not None),
        "engine_choice": float(before.get("best_uci") == record["uci"]),
        "same_search_best": float(best),
        "is_capture": float(chesscom.get("is_capture") == "1"),
        "is_check": float(chesscom.get("is_check") == "1"),
    }
    if include_rating:
        rating = record.get("mover_elo")
        features["mover_elo"] = float(rating) if rating is not None else math.nan
    previous = str(chesscom.get("prev_class") or "").lower()
    for label in PREVIOUS_CLASSES:
        features[f"prev_{label}"] = float(previous == label)
    features["prev_unknown"] = float(previous not in PREVIOUS_CLASSES)
    time_class = str(record.get("time_class") or "").lower()
    for label in TIME_CLASSES:
        features[f"time_{label}"] = float(time_class == label)
    features["time_unknown"] = float(time_class not in TIME_CLASSES)
    return features
