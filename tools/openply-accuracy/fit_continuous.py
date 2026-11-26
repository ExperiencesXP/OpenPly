#!/usr/bin/env python3
"""Continuous per-move chess.com accuracy calibration (standard library only)."""

from __future__ import annotations

import math
import csv
import gzip
import json
import random
import statistics
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

Score = tuple[str, float]


def parse_score(cp: str | int | float | None, mate: str | int | float | None) -> Score | None:
    """Parse a White-POV CSV score; mate is represented at the ±1000 cp ceiling."""
    if mate not in (None, ""):
        return ("mate", float(mate))
    if cp in (None, ""):
        return None
    return ("cp", float(cp))


def clamped_cp(score: Score) -> float:
    kind, value = score
    if kind == "mate":
        return math.copysign(1000.0, value)
    return max(-1000.0, min(1000.0, value))


def win_probability(cp: float) -> float:
    cp = max(-1000.0, min(1000.0, cp))
    return 1.0 / (1.0 + math.exp(-0.00368208 * cp))


def move_accuracy(before: Score, after: Score, side: str) -> float:
    """Lichess per-move accuracy from White-POV before/played scores."""
    if side not in {"white", "black"}:
        raise ValueError(f"unknown side {side!r}")
    sign = 1.0 if side == "white" else -1.0
    loss = max(
        0.0,
        win_probability(sign * clamped_cp(before))
        - win_probability(sign * clamped_cp(after)),
    )
    return 103.1668 * math.exp(-4.354 * loss) - 3.1669


def side_accuracy(moves: list[dict]) -> float | None:
    """Arithmetic mean over non-forced moves, or None when no moves qualify."""
    values = [
        move_accuracy(move["before"], move["after"], move["side"])
        for move in moves
        if move.get("chesscom_class", "").lower() != "forced"
        and move.get("before") is not None
        and move.get("after") is not None
    ]
    return statistics.fmean(values) if values else None


def load_observations(csv_path: Path, accuracy_path: Path) -> list[Observation]:
    """Join chess.com's own move evaluations to public per-game accuracies."""
    accuracy_rows = {}
    with gzip.open(accuracy_path, "rt", encoding="utf-8") as source:
        for line in source:
            if line.strip():
                record = json.loads(line)
                if record.get("accuracies"):
                    accuracy_rows[str(record["game_id"])] = record

    moves: dict[tuple[str, str], list[dict]] = defaultdict(list)
    with gzip.open(csv_path, "rt", encoding="utf-8", newline="") as source:
        for row in csv.DictReader(source):
            game_id = row["game_id"]
            if game_id not in accuracy_rows or row["chesscom_class"].lower() == "forced":
                continue
            side = "white" if int(row["ply"]) % 2 else "black"
            after = parse_score(row.get("eval_cp_white"), row.get("mate_white"))
            before = after if row.get("played_is_best") == "1" else parse_score(
                row.get("best_eval_cp_white"), row.get("best_mate_white")
            )
            if before is None or after is None:
                continue
            moves[(game_id, side)].append({
                "before": before,
                "after": after,
                "side": side,
                "chesscom_class": row["chesscom_class"],
            })

    observations = []
    for (game_id, side), side_moves in moves.items():
        mean_move_accuracy = side_accuracy(side_moves)
        record = accuracy_rows[game_id]
        actual = record["accuracies"].get(side)
        if mean_move_accuracy is None or actual is None:
            continue
        observations.append(Observation(
            game_id=game_id,
            side=side,
            rating=int(record[side]["rating"]),
            time_class=record["time_class"],
            mean_move_accuracy=mean_move_accuracy,
            actual=float(actual),
        ))
    return observations


@dataclass(frozen=True)
class Observation:
    game_id: str
    side: str
    rating: int
    time_class: str
    mean_move_accuracy: float
    actual: float


@dataclass(frozen=True)
class AffineModel:
    intercept: float
    slope: float
    rating_per_100: float = 0.0
    rating_center: float = 2800.0

    def predict(self, observation: Observation) -> float:
        return (
            self.intercept
            + self.slope * observation.mean_move_accuracy
            + self.rating_per_100 * (observation.rating - self.rating_center) / 100.0
        )


def fit_affine(observations: list[Observation], rating_term: bool = False) -> AffineModel:
    """Ordinary least squares calibration, optionally with a centered rating term."""
    if len(observations) < 2:
        raise ValueError("at least two side observations are required")
    mean_x = statistics.fmean(row.mean_move_accuracy for row in observations)
    mean_y = statistics.fmean(row.actual for row in observations)
    denominator = sum((row.mean_move_accuracy - mean_x) ** 2 for row in observations)
    if denominator == 0:
        raise ValueError("mean move accuracy has no variance")
    if not rating_term:
        slope = sum(
            (row.mean_move_accuracy - mean_x) * (row.actual - mean_y)
            for row in observations
        ) / denominator
        return AffineModel(intercept=mean_y - slope * mean_x, slope=slope)

    mean_rating = statistics.fmean((row.rating - 2800.0) / 100.0 for row in observations)
    covariance_xx = denominator
    covariance_xr = 0.0
    covariance_rr = 0.0
    covariance_xy = 0.0
    covariance_ry = 0.0
    for row in observations:
        x_delta = row.mean_move_accuracy - mean_x
        rating_delta = (row.rating - 2800.0) / 100.0 - mean_rating
        y_delta = row.actual - mean_y
        covariance_xr += x_delta * rating_delta
        covariance_rr += rating_delta * rating_delta
        covariance_xy += x_delta * y_delta
        covariance_ry += rating_delta * y_delta
    determinant = covariance_xx * covariance_rr - covariance_xr * covariance_xr
    if determinant <= 1e-12:
        raise ValueError("accuracy and rating design matrix is singular")
    slope = (covariance_xy * covariance_rr - covariance_ry * covariance_xr) / determinant
    rating_per_100 = (covariance_ry * covariance_xx - covariance_xy * covariance_xr) / determinant
    intercept = mean_y - slope * mean_x - rating_per_100 * mean_rating
    return AffineModel(intercept=intercept, slope=slope, rating_per_100=rating_per_100)


def game_fold(game_id: str, folds: int) -> int:
    import hashlib

    digest = hashlib.sha256(game_id.encode("ascii")).digest()
    return int.from_bytes(digest[:8], "big") % folds


def residual_tables(observations: list[Observation], model: AffineModel) -> dict:
    """Actual-minus-predicted residuals by the parent's Phase-1 strata."""
    rating_groups: dict[str, list[float]] = defaultdict(list)
    time_groups: dict[str, list[float]] = defaultdict(list)
    residuals = []
    for row in observations:
        residual = row.actual - model.predict(row)
        residuals.append(residual)
        band = "<2600" if row.rating < 2600 else "2600-2899" if row.rating < 2900 else "2900+"
        rating_groups[band].append(residual)
        time_groups[row.time_class].append(residual)

    def summarize(groups: dict[str, list[float]]) -> dict:
        return {
            name: {
                "n": len(values),
                "mean_residual": statistics.fmean(values),
                "mae": statistics.fmean(abs(value) for value in values),
            }
            for name, values in sorted(groups.items())
        }

    mean_rating = statistics.fmean(row.rating for row in observations)
    mean_residual = statistics.fmean(residuals)
    rating_variance = sum((row.rating - mean_rating) ** 2 for row in observations)
    residual_variance = sum((value - mean_residual) ** 2 for value in residuals)
    correlation = None
    if rating_variance and residual_variance:
        correlation = sum(
            (row.rating - mean_rating) * (residual - mean_residual)
            for row, residual in zip(observations, residuals)
        ) / math.sqrt(rating_variance * residual_variance)
    return {
        "residual_definition": "actual chess.com accuracy minus fitted prediction",
        "rating_bands": summarize(rating_groups),
        "time_classes": summarize(time_groups),
        "rating_residual_correlation": correlation,
    }


def percentile(values: list[float], probability: float) -> float:
    """Linearly interpolated percentile, with probability in the 0..1 range."""
    ordered = sorted(values)
    if not ordered:
        raise ValueError("percentile of an empty sample")
    position = (len(ordered) - 1) * probability
    lower = int(position)
    upper = min(lower + 1, len(ordered) - 1)
    fraction = position - lower
    return ordered[lower] * (1.0 - fraction) + ordered[upper] * fraction


def bootstrap_rating_effect(
    observations: list[Observation], samples: int = 500, seed: int = 20261126
) -> dict:
    """Whole-game cluster bootstrap of the rating coefficient in accuracy points / 100 Elo."""
    if samples <= 0:
        return {}
    games: dict[str, list[Observation]] = defaultdict(list)
    for row in observations:
        games[row.game_id].append(row)
    game_ids = sorted(games)
    rng = random.Random(seed)
    draws = []
    for _ in range(samples):
        sampled_ids = [game_ids[rng.randrange(len(game_ids))] for _ in game_ids]
        sample = [row for game_id in sampled_ids for row in games[game_id]]
        try:
            fitted = fit_affine(sample, rating_term=True)
        except ValueError:
            continue
        draws.append(fitted.rating_per_100)
    if not draws:
        raise ValueError("all bootstrap rating fits were singular")
    estimate = fit_affine(observations, rating_term=True).rating_per_100
    return {
        "effect": "chess.com accuracy points per 100 mover Elo, holding mean move accuracy fixed",
        "estimate": estimate,
        "lower95": percentile(draws, 0.025),
        "upper95": percentile(draws, 0.975),
        "bootstrap_samples": len(draws),
        "requested_samples": samples,
        "seed": seed,
        "resampling": "whole games with replacement; both sides stay together",
    }


def cross_validate(observations: list[Observation], folds: int = 5, rating_term: bool = False) -> dict:
    """Pooled held-out metrics; both sides of a game always share a fold."""
    actual: list[float] = []
    predicted: list[float] = []
    fold_rows = []
    for fold in range(folds):
        training = [row for row in observations if game_fold(row.game_id, folds) != fold]
        held_out = [row for row in observations if game_fold(row.game_id, folds) == fold]
        if not training or not held_out:
            continue
        model = fit_affine(training, rating_term=rating_term)
        fold_actual = [row.actual for row in held_out]
        fold_predicted = [model.predict(row) for row in held_out]
        actual.extend(fold_actual)
        predicted.extend(fold_predicted)
        fold_rows.append({
            "fold": fold,
            "training_games": len({row.game_id for row in training}),
            "held_out_games": len({row.game_id for row in held_out}),
            "sides": len(held_out),
            "mae": statistics.fmean(
                abs(prediction - truth)
                for prediction, truth in zip(fold_predicted, fold_actual)
            ),
        })
    if not actual:
        raise ValueError("cross-validation produced no held-out observations")
    errors = [prediction - truth for prediction, truth in zip(predicted, actual)]
    return {
        "games": len({row.game_id for row in observations}),
        "sides": len(actual),
        "folds": fold_rows,
        "mae": statistics.fmean(abs(error) for error in errors),
        "rmse": math.sqrt(statistics.fmean(error * error for error in errors)),
    }


def model_json(model: AffineModel) -> dict:
    return {
        "intercept": model.intercept,
        "slope": model.slope,
        "rating_per_100": model.rating_per_100,
        "rating_center": model.rating_center,
    }


def in_sample_mae(observations: list[Observation], model: AffineModel) -> float:
    return statistics.fmean(abs(row.actual - model.predict(row)) for row in observations)


def build_report(observations: list[Observation], bootstrap_samples: int = 500) -> dict:
    """Fit baseline and rating-term models and return a serialisable research report."""
    baseline = fit_affine(observations)
    baseline_cv = cross_validate(observations)
    rating_model = fit_affine(observations, rating_term=True)
    rating_cv = cross_validate(observations, rating_term=True)
    return {
        "method": {
            "per_move": "loss=max(0,W(best)-W(played)); W=Lichess win probability; cp clamped +/-1000; mate=+/-1000; mover POV",
            "move_accuracy": "103.1668*exp(-4.354*loss)-3.1669; loss in 0..1",
            "side_accuracy": "arithmetic mean; forced moves skipped; played eval used as before eval for engine-best moves",
            "cross_validation": "five deterministic SHA-256 game folds; both sides stay together",
            "rating_variant": "OLS intercept + move-accuracy slope + accuracy-points-per-100-Elo term centered at 2800",
        },
        "games": len({row.game_id for row in observations}),
        "sides": len(observations),
        "baseline": {
            "model": model_json(baseline),
            "in_sample_mae": in_sample_mae(observations, baseline),
            "cv_mae": baseline_cv["mae"],
            "cv_rmse": baseline_cv["rmse"],
            "folds": baseline_cv["folds"],
        },
        "rating_variant": {
            "model": model_json(rating_model),
            "in_sample_mae": in_sample_mae(observations, rating_model),
            "cv_mae": rating_cv["mae"],
            "cv_rmse": rating_cv["rmse"],
            "folds": rating_cv["folds"],
            "rating_effect": bootstrap_rating_effect(observations, samples=bootstrap_samples),
        },
        "residuals": residual_tables(observations, baseline),
        "caveat": "Accuracy follows a Lichess-like curve; this rating dependence is evidence about the shared EP model, not proof of the label curve's rating dependence. Validate against the owner's labelled games.",
    }


def main() -> None:
    import argparse

    from fetch import write_json

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", type=Path, required=True, help="moves-with-context.csv.gz")
    parser.add_argument("--accuracies", type=Path, required=True, help="phase1-accuracies.jsonl.gz")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--bootstrap", type=int, default=500)
    args = parser.parse_args()
    observations = load_observations(args.csv, args.accuracies)
    report = build_report(observations, bootstrap_samples=args.bootstrap)
    write_json(args.output, report)
    print(json.dumps({
        "games": report["games"],
        "sides": report["sides"],
        "baseline": report["baseline"],
        "rating_variant": report["rating_variant"],
        "residuals": report["residuals"],
    }, indent=2), flush=True)


if __name__ == "__main__":
    main()
