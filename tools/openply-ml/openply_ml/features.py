"""Numeric features available when OpenPly reviews a mainline move.

No row/game identity, ply number, move text, position encoding, search depth or label is used.
``ply`` is not read: the side to move comes from the FEN. ``prev_class`` is included because a
mainline reviewer has already classified the preceding move. Missing numbers are represented by
NaN for HistGradientBoosting's native missing-value branches.
"""

from __future__ import annotations

import math
from collections.abc import Mapping

PLAIN_CLASSES = (
    "best",
    "excellent",
    "good",
    "inaccuracy",
    "mistake",
    "blunder",
    "miss",
)
MODEL_CLASSES = PLAIN_CLASSES[1:]
PREVIOUS_CLASSES = (
    *PLAIN_CLASSES,
    "great",
    "brilliant",
    "book",
    "forced",
)
TIME_CLASSES = ("bullet", "blitz", "rapid")

_BASE_FEATURES = (
    "before_score_cp",
    "after_score_cp",
    "score_loss_cp",
    "abs_before_score_cp",
    "abs_after_score_cp",
    "ep_before",
    "ep_after",
    "ep_loss",
    "ep_core_loss",
    "ep_tail_loss",
    "before_mate",
    "after_mate",
    "before_is_mate",
    "after_is_mate",
    "is_capture",
    "is_check",
)
_CATEGORICAL_FEATURES = (
    *(f"prev_{label}" for label in PREVIOUS_CLASSES),
    "prev_unknown",
    *(f"time_{label}" for label in TIME_CLASSES),
    "time_unknown",
)


def feature_names(*, include_rating: bool) -> tuple[str, ...]:
    """Return the exported feature order."""

    rating = ("mover_elo",) if include_rating else ()
    return (*_BASE_FEATURES, *rating, *_CATEGORICAL_FEATURES)


def is_deterministic_best(row: Mapping[str, str | None]) -> bool:
    """Best is a rule, not a learned target: chess.com's engine flag is exact here."""

    return row.get("played_is_best") == "1"


def _optional_int(value: str | None) -> int | None:
    if value is None or value == "":
        return None
    try:
        return int(value)
    except ValueError:
        return None


def _logistic(value: float) -> float:
    if value >= 0:
        return 1.0 / (1.0 + math.exp(-value))
    exponential = math.exp(value)
    return exponential / (1.0 + exponential)


def _expected_points(score_cp: float, scale: float) -> float:
    return _logistic(score_cp / scale)


def _combined_expected_points(score_cp: float) -> float:
    return 0.85 * _expected_points(score_cp, 125.0) + 0.15 * _expected_points(
        score_cp, 3300.0
    )


def _mover_sign(row: Mapping[str, str | None]) -> int:
    fen = row.get("fen_before") or ""
    fields = fen.split()
    if len(fields) < 2 or fields[1] not in {"w", "b"}:
        raise ValueError("fen_before must contain a side-to-move field")
    return 1 if fields[1] == "w" else -1


def _score(
    cp_value: str | None,
    mate_value: str | None,
    *,
    mover_sign: int,
    before: bool,
) -> tuple[float, float, float]:
    """Return (7000-cp-equivalent, signed mate distance, is-mate)."""

    mate = _optional_int(mate_value)
    if mate is not None:
        signed = mover_sign * mate
        distance = 1 if mate == 0 else abs(signed) + int(before)
        signed_distance = distance if mate == 0 or signed > 0 else -distance
        score_cp = 7000.0 if signed_distance > 0 else -7000.0
        return score_cp, float(signed_distance), 1.0
    cp = _optional_int(cp_value)
    if cp is None:
        return math.nan, 0.0, 0.0
    return float(mover_sign * cp), 0.0, 0.0


def engineered_features(
    row: Mapping[str, str | None], *, include_rating: bool = True
) -> dict[str, float]:
    """Convert one CSV-shaped row to the stable native model feature mapping."""

    mover_sign = _mover_sign(row)
    before_source = row if is_deterministic_best(row) else {
        "eval_cp_white": row.get("best_eval_cp_white"),
        "mate_white": row.get("best_mate_white"),
    }
    before_cp, before_mate, before_is_mate = _score(
        before_source.get("eval_cp_white"),
        before_source.get("mate_white"),
        mover_sign=mover_sign,
        before=True,
    )
    after_cp, after_mate, after_is_mate = _score(
        row.get("eval_cp_white"),
        row.get("mate_white"),
        mover_sign=mover_sign,
        before=False,
    )

    if math.isnan(before_cp) or math.isnan(after_cp):
        score_loss = ep_before = ep_after = ep_loss = math.nan
        ep_core_loss = ep_tail_loss = math.nan
        abs_before = abs_after = math.nan
    else:
        score_loss = before_cp - after_cp
        abs_before = abs(before_cp)
        abs_after = abs(after_cp)
        ep_before = _combined_expected_points(before_cp)
        ep_after = _combined_expected_points(after_cp)
        ep_loss = ep_before - ep_after
        ep_core_loss = _expected_points(before_cp, 125.0) - _expected_points(after_cp, 125.0)
        ep_tail_loss = _expected_points(before_cp, 3300.0) - _expected_points(after_cp, 3300.0)

    features = {
        "before_score_cp": before_cp,
        "after_score_cp": after_cp,
        "score_loss_cp": score_loss,
        "abs_before_score_cp": abs_before,
        "abs_after_score_cp": abs_after,
        "ep_before": ep_before,
        "ep_after": ep_after,
        "ep_loss": ep_loss,
        "ep_core_loss": ep_core_loss,
        "ep_tail_loss": ep_tail_loss,
        "before_mate": before_mate,
        "after_mate": after_mate,
        "before_is_mate": before_is_mate,
        "after_is_mate": after_is_mate,
        "is_capture": float(row.get("is_capture") == "1"),
        "is_check": float(row.get("is_check") == "1"),
    }
    if include_rating:
        rating = _optional_int(row.get("mover_elo"))
        features["mover_elo"] = float(rating) if rating is not None else math.nan

    previous = (row.get("prev_class") or "").lower()
    for label in PREVIOUS_CLASSES:
        features[f"prev_{label}"] = float(previous == label)
    features["prev_unknown"] = float(previous not in PREVIOUS_CLASSES)

    time_class = (row.get("time_class") or "").lower()
    for label in TIME_CLASSES:
        features[f"time_{label}"] = float(time_class == label)
    features["time_unknown"] = float(time_class not in TIME_CLASSES)

    return features
