"""Fit a small monotone classification EP curve on chess.com's own labels.

Stdlib only. The input table is read-only and pinned by ``obf_data.SHA256``. Games are split
exactly like ``examples/parity_sweep.rs``: FNV-1a(game_id) % 5 == 0 is the untouched held-out
20 percent. Candidate curves are fitted and selected on the training games only; each variant's
held-out score is printed only after that variant's training-only selection.

Run from the repository root:

    python crates/openply-analysis/tools/fit_parity_curve.py

Source: github.com/Dash1971/open-brilly-finder (AGPL-3.0). The fitted curve is for
classification only; display EP and accuracy remain on Lichess's curve.
"""

from __future__ import annotations

import bisect
import collections
import math
import os
import sys
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import obf_data as data  # noqa: E402

Score = tuple[str, int]
EpFunction = Callable[[Score, int | None], float]

TABLE_CLASSES = frozenset(
    {"best", "excellent", "good", "inaccuracy", "mistake", "blunder", "miss"}
)
MATE_CP = 7000.0
RATING_REF = 2300.0
RATING_SCALE_PER_100 = 0.07
EDGE_EPS = 1e-9

# Candidate layouts are fixed before looking at held-out games. All are symmetric, contain the
# mate landing point, and have at most ten non-negative knots (19 including negative knots).
CANDIDATE_KNOTS = (
    (0.0, 75.0, 200.0, 500.0, 1200.0, 3000.0, MATE_CP),
    (0.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0, MATE_CP),
    (0.0, 25.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0, MATE_CP),
)


@dataclass(frozen=True)
class Row:
    """The subset of one labelled move that the table classifier can observe."""

    game_hash: int
    label: str
    before: Score
    after: Score
    engine_best: bool
    rating: int | None


@dataclass(frozen=True)
class Tally:
    """Agreement and per-label counts for one game partition."""

    agree: int
    total: int
    hits: collections.Counter[str]
    labels: collections.Counter[str]
    confusion: collections.Counter[tuple[str, str]]

    @property
    def rate(self) -> float:
        """Agreement in percent."""
        return 100.0 * self.agree / self.total


class MonotoneCurve:
    """Symmetric piecewise-linear EP, clamped to the outer knots."""

    def __init__(self, knots: Sequence[float], values: Sequence[float]) -> None:
        if len(knots) != len(values) or len(knots) < 2:
            raise ValueError("knots and values need the same length of at least two")
        if knots[0] != 0.0 or values[0] != 0.5:
            raise ValueError("the curve must start at (0, 0.5)")
        if any(b <= a for a, b in zip(knots, knots[1:])):
            raise ValueError("centipawn knots must be strictly increasing")
        if any(b < a for a, b in zip(values, values[1:])):
            raise ValueError("EP values must be monotone")
        if values[-1] > 1.0:
            raise ValueError("EP cannot exceed one")
        self.knots = tuple(knots)
        self.values = tuple(values)

    def at(self, cp: float) -> float:
        """Evaluate at a centipawn score, using EP(-cp) = 1 - EP(cp)."""
        if cp < 0.0:
            return 1.0 - self.at(-cp)
        if cp >= self.knots[-1]:
            return self.values[-1]
        right = bisect.bisect_right(self.knots, cp)
        left = right - 1
        width = self.knots[right] - self.knots[left]
        fraction = (cp - self.knots[left]) / width
        return self.values[left] + fraction * (self.values[right] - self.values[left])

    def expected_points(self, score: Score, rating: int | None) -> float:
        """Map a mover-POV engine score to classification EP."""
        kind, value = score
        cp = math.copysign(MATE_CP, value) if kind == "mate" else float(value)
        return self.at(cp / rating_factor(rating))


def fnv(text: str) -> int:
    """The same 64-bit FNV-1a hash as parity_sweep.rs."""
    result = 0xCBF29CE484222325
    for byte in text.encode():
        result ^= byte
        result = (result * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return result


def rating_factor(rating: int | None) -> float:
    """The grading-6 rating term, kept as a separate unfitted knob."""
    if rating is None:
        return 1.0
    shift = max(0.0, RATING_REF - rating) / 100.0
    return math.exp(RATING_SCALE_PER_100 * shift)


def logistic(value: float) -> float:
    """Numerically stable logistic."""
    if value >= 0.0:
        return 1.0 / (1.0 + math.exp(-value))
    exponential = math.exp(value)
    return exponential / (1.0 + exponential)


def grading6_at(cp: float) -> float:
    """The shipped two-logistic curve for an already rating-adjusted cp value."""
    return 0.85 * logistic(cp / 125.0) + 0.15 * logistic(cp / 3300.0)


def grading6_ep(score: Score, rating: int | None) -> float:
    """The grading-6 classification curve, including its rating term."""
    kind, value = score
    cp = math.copysign(MATE_CP, value) if kind == "mate" else float(value)
    return grading6_at(cp / rating_factor(rating))


def _rust_score(score: tuple[str, float], before: bool) -> Score:
    """Apply parity_sweep's integer cp and one-ply before-mate conversions."""
    kind, raw = score
    if kind == "cp":
        return (kind, int(raw))
    value = int(raw)
    if value == 0:
        return (kind, 1)
    if before:
        value += 1 if value > 0 else -1
    return (kind, value)


def load_rows() -> list[Row]:
    """Load and filter the pinned table without modifying it."""
    if not data.verify():
        raise RuntimeError(f"SHA-256 of {data.PATH} does not match the pinned table")
    rows = []
    for move in data.load():
        if move.label not in TABLE_CLASSES:
            continue
        rows.append(
            Row(
                game_hash=fnv(move.game),
                label=move.label,
                before=_rust_score(move.before, before=True),
                after=_rust_score(move.after, before=False),
                engine_best=move.is_best,
                rating=move.elo,
            )
        )
    if len(rows) != 64_492:
        raise RuntimeError(f"expected 64,492 table-class rows, got {len(rows)}")
    return rows


def split_rows(rows: Iterable[Row]) -> tuple[list[Row], list[Row]]:
    """Reproduce parity_sweep's deterministic 80/20 split by game id."""
    train = []
    test = []
    for row in rows:
        (test if row.game_hash % 5 == 0 else train).append(row)
    return train, test


def _mate_change(before: Score, after: Score) -> tuple[str, int]:
    """Return (kind, distance/by) for the classifier's mate transitions."""
    before_kind, before_value = before
    after_kind, after_value = after
    if (
        after_kind == "mate"
        and after_value <= 0
        and not (before_kind == "mate" and before_value <= 0)
    ):
        return ("created", abs(after_value))
    if before_kind == "mate" and before_value > 0 and after_kind == "cp":
        return ("lost", 0)
    if (
        before_kind == "mate"
        and after_kind == "mate"
        and before_value > 0
        and after_value > before_value
    ):
        return ("delayed", abs(after_value - before_value))
    if (
        before_kind == "mate"
        and after_kind == "mate"
        and before_value <= 0
        and after_value <= 0
        and abs(after_value) < abs(before_value)
    ):
        return ("shortened", abs(after_value))
    return ("none", 0)


def classify(row: Row, ep: EpFunction) -> str:
    """Reproduce classify_with for the facts available in the label table."""
    if row.engine_best:
        return "best"
    ep_before = ep(row.before, row.rating)
    ep_after = ep(row.after, row.rating)
    loss = max(0.0, ep_before - ep_after)
    mate, distance = _mate_change(row.before, row.after)
    if mate == "created":
        if row.before[0] != "cp":
            return "blunder"
        if row.before[1] >= -300:
            return "miss"
        if distance <= 3:
            return "mistake"
        if row.before[1] < -1000:
            return "good"
        return "inaccuracy"
    if mate != "lost" and loss >= 0.20 - EDGE_EPS and ep_after <= 0.30 + EDGE_EPS:
        return "miss"
    if mate == "delayed":
        return "excellent"
    if mate == "shortened":
        before_value = row.before[1]
        after_value = row.after[1]
        if distance <= 1 and abs(after_value - before_value) >= 2:
            return "inaccuracy"
        return "excellent"
    if loss <= 0.02 + EDGE_EPS:
        return "excellent"
    if loss <= 0.05 + EDGE_EPS:
        return "good"
    if loss <= 0.10 + EDGE_EPS:
        return "inaccuracy"
    if loss <= 0.20 + EDGE_EPS:
        return "mistake"
    return "blunder"


def evaluate(rows: Iterable[Row], ep: EpFunction) -> Tally:
    """Grade rows and collect agreement, recall and confusion."""
    hits: collections.Counter[str] = collections.Counter()
    labels: collections.Counter[str] = collections.Counter()
    confusion: collections.Counter[tuple[str, str]] = collections.Counter()
    agree = 0
    total = 0
    for row in rows:
        got = classify(row, ep)
        total += 1
        labels[row.label] += 1
        confusion[(row.label, got)] += 1
        if got == row.label:
            agree += 1
            hits[row.label] += 1
    return Tally(agree, total, hits, labels, confusion)


def verify_baseline(train: list[Row], test: list[Row]) -> tuple[Tally, Tally]:
    """Pin the Python experiment to the independently observed Rust baseline."""
    baseline = (evaluate(train, grading6_ep), evaluate(test, grading6_ep))
    expected_hits = (
        {
            "best": 23_931,
            "blunder": 602,
            "excellent": 10_904,
            "good": 4_209,
            "inaccuracy": 3_267,
            "miss": 977,
            "mistake": 2_508,
        },
        {
            "best": 5_718,
            "blunder": 128,
            "excellent": 2_636,
            "good": 1_021,
            "inaccuracy": 759,
            "miss": 211,
            "mistake": 591,
        },
    )
    for name, tally, expected in zip(("train", "held-out"), baseline, expected_hits):
        actual = {label: tally.hits[label] for label in expected}
        if actual != expected:
            raise RuntimeError(f"{name} baseline mismatch: expected {expected}, got {actual}")
    return baseline


def fit_curve(
    rows: list[Row],
    knots: Sequence[float],
    *,
    passes_per_step: int = 4,
    fit_below: float = math.inf,
) -> tuple[MonotoneCurve, Tally]:
    """Coordinate-ascent a small monotone table, using training rows only.

    Knots at or above ``fit_below`` keep their grading-6 values. The constrained variant uses
    ``fit_below=400`` to preserve the decided-position tail and every explicit mate landing zone.
    """
    values = [grading6_at(knot) for knot in knots]
    curve = MonotoneCurve(knots, values)
    best = evaluate(rows, curve.expected_points).agree
    for step in (0.04, 0.02, 0.01, 0.005, 0.002, 0.001):
        for _ in range(passes_per_step):
            improved = False
            for index in range(1, len(knots)):
                if knots[index] >= fit_below:
                    continue
                lower = values[index - 1]
                upper = values[index + 1] if index + 1 < len(values) else 1.0
                original = values[index]
                local_best = original
                for candidate in (original - step, original + step):
                    candidate = min(upper, max(lower, candidate))
                    if candidate == original:
                        continue
                    values[index] = candidate
                    trial = MonotoneCurve(knots, values)
                    score = evaluate(rows, trial.expected_points).agree
                    if score > best:
                        best = score
                        local_best = candidate
                        improved = True
                values[index] = local_best
                if local_best != original:
                    # A rejected later candidate may have left a non-best value in place.
                    best = evaluate(rows, MonotoneCurve(knots, values).expected_points).agree
            if not improved:
                break
    result = MonotoneCurve(knots, values)
    return result, evaluate(rows, result.expected_points)


def print_tally(name: str, tally: Tally) -> None:
    """Print headline agreement and per-class recall."""
    print(f"{name}: {tally.agree}/{tally.total} = {tally.rate:.2f}%")
    for label in sorted(tally.labels):
        hit = tally.hits[label]
        total = tally.labels[label]
        print(f"  {label:<10} {hit:>6}/{total:<6} {100.0 * hit / total:5.1f}%")


def main() -> None:
    """Fit on training games, select on training agreement, then score held-out games."""
    rows = load_rows()
    train, test = split_rows(rows)
    baseline_train, baseline_test = verify_baseline(train, test)
    print(f"rows {len(rows)}; train {len(train)}; held-out {len(test)}; split FNV-1a % 5 == 0")
    print_tally("grading-6 train", baseline_train)
    print_tally("grading-6 held-out", baseline_test)

    candidates = []
    for knots in CANDIDATE_KNOTS:
        curve, tally = fit_curve(train, knots)
        candidates.append((tally.agree, curve, tally))
        print(
            f"candidate knots={knots}: train {tally.rate:.2f}%; "
            f"values={tuple(round(value, 9) for value in curve.values)}"
        )
    _, selected, selected_train = max(candidates, key=lambda item: item[0])
    selected_test = evaluate(test, selected.expected_points)
    print("\nselected on training games only")
    print("knots =", ", ".join(f"{value:g}" for value in selected.knots))
    print("values =", ", ".join(f"{value:.9f}" for value in selected.values))
    print_tally("monotone train", selected_train)
    print_tally("monotone held-out", selected_test)
    print(f"held-out delta: {selected_test.rate - baseline_test.rate:+.2f} percentage points")

    print("\nconstrained variant: knots below 400 cp fitted; decided-position tail preserved")
    constrained = []
    for knots in CANDIDATE_KNOTS:
        curve, tally = fit_curve(train, knots, fit_below=400.0)
        constrained.append((tally.agree, curve, tally))
        print(
            f"candidate knots={knots}: train {tally.rate:.2f}%; "
            f"values={tuple(round(value, 9) for value in curve.values)}"
        )
    _, selected, selected_train = max(constrained, key=lambda item: item[0])
    selected_test = evaluate(test, selected.expected_points)
    print("\nconstrained curve selected on training games only")
    print("knots =", ", ".join(f"{value:g}" for value in selected.knots))
    print("values =", ", ".join(f"{value:.9f}" for value in selected.values))
    print_tally("constrained train", selected_train)
    print_tally("constrained held-out", selected_test)
    print(f"held-out delta: {selected_test.rate - baseline_test.rate:+.2f} percentage points")


if __name__ == "__main__":
    main()
