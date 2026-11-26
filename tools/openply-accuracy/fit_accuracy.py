#!/usr/bin/env python3
"""Fit chess.com per-side accuracy from per-move labels, grouped by game."""

from __future__ import annotations

import argparse
import csv
import gzip
import hashlib
import json
import math
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from fetch import read_jsonl_gz, write_json

CLASSES = (
    "best", "excellent", "good", "inaccuracy", "mistake", "blunder",
    "miss", "book", "forced", "great", "brilliant",
)
SIDES = ("white", "black")


@dataclass(frozen=True)
class FeatureSpec:
    name: str = "custom"
    excluded_classes: frozenset[str] = frozenset()
    first_plies_excluded: int = 0
    repeated_blunders: bool = False
    mate_distance: bool = False

    @property
    def feature_names(self) -> list[str]:
        names = [label for label in CLASSES if label not in self.excluded_classes]
        if self.repeated_blunders:
            names.append("adjustment:repeated_blunders")
        if self.mate_distance:
            names.append("adjustment:mate_distance")
        return names


@dataclass
class FittedModel:
    spec: FeatureSpec
    coefficients: dict[str, float | None]

    @property
    def scores(self) -> dict[str, float | None]:
        return {label: self.coefficients.get(label) for label in CLASSES}

    @property
    def adjustments(self) -> dict[str, float | None]:
        return {name: value for name, value in self.coefficients.items() if name.startswith("adjustment:")}


def variants() -> list[FeatureSpec]:
    book_forced = frozenset({"book", "forced"})
    forced = frozenset({"forced"})
    return [
        FeatureSpec(name="all-classes"),
        FeatureSpec(name="exclude-forced", excluded_classes=forced),
        FeatureSpec(name="exclude-book-forced", excluded_classes=book_forced),
        FeatureSpec(name="exclude-book-forced-first-10", excluded_classes=book_forced, first_plies_excluded=10),
        FeatureSpec(name="exclude-book-forced-first-20", excluded_classes=book_forced, first_plies_excluded=20),
        FeatureSpec(name="exclude-forced-adjusted", excluded_classes=forced, repeated_blunders=True, mate_distance=True),
        FeatureSpec(name="exclude-book-forced-adjusted", excluded_classes=book_forced, repeated_blunders=True, mate_distance=True),
        FeatureSpec(name="exclude-book-forced-first-10-adjusted", excluded_classes=book_forced,
                    first_plies_excluded=10, repeated_blunders=True, mate_distance=True),
    ]


def optional_int(value: object) -> int | None:
    if value in (None, ""):
        return None
    return int(value)


def load_games(csv_path: Path, accuracy_path: Path) -> list[dict]:
    accuracy_rows = {row["game_id"]: row for row in read_jsonl_gz(accuracy_path) if row.get("accuracies")}
    games = {
        game_id: {"game_id": game_id, "accuracies": row["accuracies"],
                  "moves": {"white": [], "black": []}}
        for game_id, row in accuracy_rows.items()
    }
    with gzip.open(csv_path, "rt", encoding="utf-8", newline="") as source:
        for row in csv.DictReader(source):
            game = games.get(row["game_id"])
            if game is None:
                continue
            ply = int(row["ply"])
            move = {
                "ply": ply,
                "chesscom_class": row["chesscom_class"].lower(),
                "mate_white": optional_int(row.get("mate_white")),
                "best_mate_white": optional_int(row.get("best_mate_white")),
            }
            game["moves"]["white" if ply % 2 else "black"].append(move)
    return [game for game in games.values() if game["moves"]["white"] or game["moves"]["black"]]


def mate_distance_term(move: dict, side: str) -> float:
    played = move.get("mate_white")
    best = move.get("best_mate_white")
    if played is None or best is None:
        return 0.0
    if side == "black":
        played, best = -played, -best
    if played * best <= 0:
        return 0.0
    return min(10.0, float(abs(abs(played) - abs(best))))


def feature_vector(moves: list[dict], spec: FeatureSpec, side: str = "white") -> list[float] | None:
    included = [
        move for move in moves
        if move["chesscom_class"] in CLASSES
        and move["chesscom_class"] not in spec.excluded_classes
        and int(move["ply"]) > spec.first_plies_excluded
    ]
    if not included:
        return None
    denominator = float(len(included))
    counts = {label: 0 for label in CLASSES}
    for move in included:
        counts[move["chesscom_class"]] += 1
    values = [counts[label] / denominator for label in CLASSES if label not in spec.excluded_classes]
    if spec.repeated_blunders:
        values.append(max(0, counts["blunder"] - 1) / denominator)
    if spec.mate_distance:
        values.append(sum(mate_distance_term(move, side) for move in included) / denominator)
    return values


def observations(games: list[dict], spec: FeatureSpec):
    x_rows, y_values, keys = [], [], []
    for game in games:
        for side in SIDES:
            accuracy = game["accuracies"].get(side)
            vector = feature_vector(game["moves"][side], spec, side)
            if accuracy is None or vector is None:
                continue
            x_rows.append(vector)
            y_values.append(float(accuracy))
            keys.append((game["game_id"], side))
    if not x_rows:
        raise ValueError(f"no fitted observations for {spec.name}")
    return np.asarray(x_rows, dtype=float), np.asarray(y_values, dtype=float), keys


def bounded_least_squares(x: np.ndarray, y: np.ndarray, feature_names: list[str]) -> np.ndarray:
    initial = np.linalg.lstsq(x, y, rcond=None)[0]
    coefficients = np.zeros(x.shape[1], dtype=float)
    for index, name in enumerate(feature_names):
        lower, upper = (-100.0, 100.0) if name.startswith("adjustment:") else (0.0, 100.0)
        coefficients[index] = np.clip(initial[index], lower, upper)
    # Exact convex objective; cyclic coordinate descent converges quickly for 11-13 columns.
    for _ in range(1000):
        largest_change = 0.0
        for index, name in enumerate(feature_names):
            column = x[:, index]
            denominator = float(column @ column)
            if denominator == 0:
                continue
            residual = y - x @ coefficients + column * coefficients[index]
            lower, upper = (-100.0, 100.0) if name.startswith("adjustment:") else (0.0, 100.0)
            updated = float(np.clip((column @ residual) / denominator, lower, upper))
            largest_change = max(largest_change, abs(updated - coefficients[index]))
            coefficients[index] = updated
        if largest_change < 1e-9:
            break
    return coefficients


def fit_model(games: list[dict], spec: FeatureSpec) -> FittedModel:
    x, y, _ = observations(games, spec)
    names = spec.feature_names
    values = bounded_least_squares(x, y, names)
    coefficients: dict[str, float | None] = {}
    for index, name in enumerate(names):
        coefficients[name] = float(values[index]) if float(np.count_nonzero(x[:, index])) else None
    return FittedModel(spec=spec, coefficients=coefficients)


def predict_side(moves: list[dict], model: FittedModel, spec: FeatureSpec | None = None,
                 side: str = "white") -> float:
    spec = spec or model.spec
    vector = feature_vector(moves, spec, side)
    if vector is None:
        return math.nan
    coefficients = [model.coefficients.get(name) or 0.0 for name in spec.feature_names]
    return float(np.clip(np.asarray(vector) @ np.asarray(coefficients), 0.0, 100.0))


def game_fold(game_id: str, folds: int) -> int:
    digest = hashlib.sha256(game_id.encode("ascii")).digest()
    return int.from_bytes(digest[:8], "big") % folds


def metrics(actual: list[float], predicted: list[float]) -> dict:
    errors = np.asarray(predicted) - np.asarray(actual)
    mae = float(np.mean(np.abs(errors)))
    rmse = float(np.sqrt(np.mean(errors ** 2)))
    actual_array = np.asarray(actual)
    denominator = float(np.sum((actual_array - np.mean(actual_array)) ** 2))
    r2 = 1.0 - float(np.sum(errors ** 2)) / denominator if denominator else math.nan
    return {"mae": mae, "rmse": rmse, "r2": r2}


def cross_validate(games: list[dict], spec: FeatureSpec, folds: int = 5) -> dict:
    actual, predicted = [], []
    fold_rows = []
    for fold in range(folds):
        training = [game for game in games if game_fold(game["game_id"], folds) != fold]
        held_out = [game for game in games if game_fold(game["game_id"], folds) == fold]
        if not training or not held_out:
            continue
        model = fit_model(training, spec)
        fold_actual, fold_predicted = [], []
        for game in held_out:
            for side in SIDES:
                value = game["accuracies"].get(side)
                prediction = predict_side(game["moves"][side], model, side=side)
                if value is None or math.isnan(prediction):
                    continue
                actual.append(float(value))
                predicted.append(prediction)
                fold_actual.append(float(value))
                fold_predicted.append(prediction)
        row = {"fold": fold, "training_games": len(training), "held_out_games": len(held_out),
               "sides": len(fold_actual)}
        row.update(metrics(fold_actual, fold_predicted))
        fold_rows.append(row)
    result = {"games": len(games), "sides": len(actual), "folds": fold_rows}
    result.update(metrics(actual, predicted))
    return result


def owner_game(labels_path: Path) -> dict:
    with labels_path.open(encoding="utf-8") as source:
        labels = json.load(source)
    game = {"game_id": labels.get("game_id", "owner"), "moves": {"white": [], "black": []}}
    for row in labels["moves"]:
        for side in SIDES:
            label = row.get(side)
            if label:
                ply = 2 * int(row["move"]) - (1 if side == "white" else 0)
                game["moves"][side].append({"ply": ply, "chesscom_class": label.lower(),
                                            "mate_white": None, "best_mate_white": None})
    return game


def cluster_bootstrap(games: list[dict], spec: FeatureSpec, samples: int) -> dict:
    if samples <= 0:
        return {}
    rng = np.random.default_rng(20261126)
    draws: dict[str, list[float]] = {name: [] for name in spec.feature_names}
    for _ in range(samples):
        indices = rng.integers(0, len(games), size=len(games))
        model = fit_model([games[int(index)] for index in indices], spec)
        for name in spec.feature_names:
            value = model.coefficients.get(name)
            if value is not None:
                draws[name].append(value)
    return {
        name: {"lower95": float(np.percentile(values, 2.5)),
               "upper95": float(np.percentile(values, 97.5)), "bootstrap_samples": len(values)}
        for name, values in draws.items() if values
    }


def run(csv_path: Path, accuracy_path: Path, owner_labels: Path, output: Path,
        coverage_path: Path | None = None, bootstrap: int = 200, gate_mae: float = 2.0) -> dict:
    games = load_games(csv_path, accuracy_path)
    evaluations = []
    for spec in variants():
        result = cross_validate(games, spec)
        result["model"] = spec.name
        evaluations.append(result)
        print(f"{spec.name}: MAE {result['mae']:.4f}, RMSE {result['rmse']:.4f}, R2 {result['r2']:.4f}", flush=True)
    best_result = min(evaluations, key=lambda row: (row["mae"], row["rmse"], row["model"]))
    best_spec = next(spec for spec in variants() if spec.name == best_result["model"])
    fitted = fit_model(games, best_spec)
    intervals = cluster_bootstrap(games, best_spec, bootstrap)
    owner = owner_game(owner_labels)
    owner_prediction = {side: predict_side(owner["moves"][side], fitted, side=side) for side in SIDES}
    owner_actual = {"white": 87.47, "black": 75.17}
    owner_report = {
        "game_id": owner["game_id"], "predicted": owner_prediction, "actual": owner_actual,
        "absolute_error": {side: abs(owner_prediction[side] - owner_actual[side]) for side in SIDES},
    }
    report = {
        "method": {
            "target": "per-side chess.com accuracy",
            "features": "within-side per-class move proportions; optional repeated-blunder and mate-distance terms",
            "fit": "bounded least squares: class scores 0..100, adjustment coefficients -100..100, no intercept",
            "cross_validation": "five folds by SHA-256(game_id); both sides of a game always stay together",
            "model_selection": "minimum pooled held-out MAE; RMSE then name as tie breakers",
            "uncertainty": f"{bootstrap} whole-game cluster bootstrap resamples; percentile 95% intervals",
            "mate_distance": "mean capped absolute mate-length difference when played and preferred mates have the same mover-POV sign",
            "repeated_blunders": "max(0, blunder_count - 1) / included_move_count",
        },
        "games": len(games),
        "sides": sum(1 for game in games for side in SIDES if game["accuracies"].get(side) is not None),
        "variants": evaluations,
        "model": best_spec.name,
        "feature_spec": {
            "name": best_spec.name, "excluded_classes": sorted(best_spec.excluded_classes),
            "first_plies_excluded": best_spec.first_plies_excluded,
            "repeated_blunders": best_spec.repeated_blunders, "mate_distance": best_spec.mate_distance,
        },
        "cv_mae": best_result["mae"], "cv_rmse": best_result["rmse"], "r2": best_result["r2"],
        "per_class_scores": {
            name: {"estimate": value, "interval95": intervals.get(name),
                   "excluded": name in best_spec.excluded_classes}
            for name, value in fitted.scores.items()
        },
        "adjustments": {
            name: {"estimate": value, "interval95": intervals.get(name)}
            for name, value in fitted.adjustments.items()
        },
        "owner_game_prediction": owner_report,
        "gate_threshold_mae": gate_mae,
        "gate_pass": best_result["mae"] <= gate_mae,
    }
    if coverage_path and coverage_path.is_file():
        with coverage_path.open(encoding="utf-8") as source:
            report["coverage"] = json.load(source)
    write_json(output, report)
    print(json.dumps({"model": report["model"], "cv_mae": report["cv_mae"],
                      "cv_rmse": report["cv_rmse"], "r2": report["r2"],
                      "owner_game_prediction": owner_report, "gate_pass": report["gate_pass"]}, indent=2), flush=True)
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", type=Path, required=True)
    parser.add_argument("--accuracies", type=Path, required=True)
    parser.add_argument("--owner-labels", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--coverage", type=Path)
    parser.add_argument("--bootstrap", type=int, default=200)
    parser.add_argument("--gate-mae", type=float, default=2.0)
    args = parser.parse_args()
    run(args.csv, args.accuracies, args.owner_labels, args.output, args.coverage, args.bootstrap, args.gate_mae)


if __name__ == "__main__":
    main()
