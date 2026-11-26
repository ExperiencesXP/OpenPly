#!/usr/bin/env python3
"""Analyze a completed low-rated corpus with the fixed continuous accuracy model."""

from __future__ import annotations

import json
import random
import statistics
from collections import defaultdict
from pathlib import Path

from fit_continuous import AffineModel, Observation, Score, percentile, side_accuracy
from sample_low_rated import rating_band


def negate(score: Score) -> Score:
    kind, value = score
    return (kind, -value)


def engine_score(line: dict) -> Score:
    score = line["score"]
    return (score["kind"], float(score["value"]))


def played_score_after(after: dict, move: dict, side: str) -> Score:
    """Played evaluation in White POV, including a terminal mate or draw."""
    if after["lines"]:
        opponent_score = engine_score(after["lines"][0])
        return negate(opponent_score) if side == "white" else opponent_score
    if "#" in move.get("san", ""):
        return ("mate", 1.0 if side == "white" else -1.0)
    return ("cp", 0.0)


def observations_from_game(game: dict, accuracies: dict, evals: dict) -> list[Observation]:
    """Convert one GameEvals file to per-side continuous-model observations."""
    positions = evals.get("positions", [])
    moves = game.get("moves", [])
    if len(positions) != len(moves) + 1:
        raise ValueError(f"{game.get('id')}: expected moves + 1 positions")
    local_moves = []
    for index, move in enumerate(moves, 1):
        before_position = positions[index - 1]
        after_position = positions[index]
        fen_parts = before_position["fen"].split()
        if len(fen_parts) < 2 or fen_parts[1] not in {"w", "b"}:
            raise ValueError(f"{game.get('id')}: invalid FEN at ply {index}")
        side = "white" if fen_parts[1] == "w" else "black"
        if not before_position["lines"]:
            raise ValueError(f"{game.get('id')}: no engine line before ply {index}")
        forced = len(before_position["lines"]) == 1
        best_line = before_position["lines"][0]
        after = played_score_after(after_position, move, side)
        if move["uci"] == best_line["uci"]:
            before = after
        else:
            best = engine_score(best_line)
            before = best if side == "white" else negate(best)
        local_moves.append({
            "before": before,
            "after": after,
            "side": side,
            "chesscom_class": "forced" if forced else "local",
        })

    game_id = str(game.get("external_id") or game.get("id"))
    observations = []
    for side in ("white", "black"):
        mean_move_accuracy = side_accuracy([move for move in local_moves if move["side"] == side])
        actual = accuracies.get(side)
        if mean_move_accuracy is None or actual is None:
            continue
        observations.append(Observation(
            game_id=game_id,
            side=side,
            rating=int(game[side]["rating"]),
            time_class=game.get("time_control", {}).get("speed") or "unknown",
            mean_move_accuracy=mean_move_accuracy,
            actual=float(actual),
        ))
    return observations


def baseline_model(model_report: dict) -> AffineModel:
    values = model_report["baseline"]["model"]
    return AffineModel(
        intercept=float(values["intercept"]),
        slope=float(values["slope"]),
        rating_per_100=float(values.get("rating_per_100", 0.0)),
        rating_center=float(values.get("rating_center", 2800.0)),
    )


def residual_summary(
    observations: list[Observation], model: AffineModel, rng: random.Random, samples: int
) -> dict:
    by_game: dict[str, list[float]] = defaultdict(list)
    for row in observations:
        by_game[row.game_id].append(row.actual - model.predict(row))
    game_ids = sorted(by_game)
    residuals = [value for values in by_game.values() for value in values]
    draws = []
    for _ in range(samples):
        sampled = [game_ids[rng.randrange(len(game_ids))] for _ in game_ids]
        draws.append(statistics.fmean(
            value for game_id in sampled for value in by_game[game_id]
        ))
    return {
        "n_sides": len(residuals),
        "n_games": len(game_ids),
        "mean_residual": statistics.fmean(residuals),
        "mae": statistics.fmean(abs(value) for value in residuals),
        "mean_residual_ci95": [percentile(draws, 0.025), percentile(draws, 0.975)] if draws else None,
        "bootstrap_samples": len(draws),
    }


def summarize_residuals(
    observations: list[Observation], model: AffineModel, samples: int, seed: int
) -> dict:
    rng = random.Random(seed)
    rating_groups: dict[str, list[Observation]] = defaultdict(list)
    time_groups: dict[str, list[Observation]] = defaultdict(list)
    for row in observations:
        rating_groups[rating_band(row.rating) or "outside-100-2299"].append(row)
        time_groups[row.time_class].append(row)
    return {
        "residual_definition": "actual chess.com accuracy minus fixed Phase-1 baseline prediction",
        "bootstrap": "whole games with replacement within each stratum; percentile 95% interval",
        "overall": residual_summary(observations, model, rng, samples),
        "rating_bands": {
            name: residual_summary(rows, model, rng, samples)
            for name, rows in sorted(rating_groups.items())
        },
        "time_classes": {
            name: residual_summary(rows, model, rng, samples)
            for name, rows in sorted(time_groups.items())
        },
    }


def read_json(path: Path) -> dict:
    with path.open(encoding="utf-8") as source:
        return json.load(source)


def analyze_corpus(
    corpus: Path,
    model_report: dict,
    bootstrap_samples: int = 500,
    seed: int = 20261126,
    allow_partial: bool = False,
) -> dict:
    """Analyze local evals; partial corpora require an explicit smoke-test opt-in."""
    game_dirs = sorted(
        path for path in corpus.iterdir()
        if path.is_dir() and (path / "game.json").is_file() and (path / "accuracy.json").is_file()
    )
    if not game_dirs:
        raise ValueError(f"no corpus games found under {corpus}")
    missing = [path.name for path in game_dirs if not (path / "evals.json").is_file()]
    if missing and not allow_partial:
        raise ValueError(
            f"{len(missing)} corpus games missing evals.json; finish evaluation before analysis "
            "or use --allow-partial for a smoke test"
        )
    model = baseline_model(model_report)
    observations = []
    for directory in game_dirs:
        if directory.name in missing:
            continue
        observations.extend(observations_from_game(
            read_json(directory / "game.json"),
            read_json(directory / "accuracy.json"),
            read_json(directory / "evals.json"),
        ))
    if not observations:
        raise ValueError("no evaluated side observations")
    per_side = []
    for row in sorted(observations, key=lambda value: (value.game_id, value.side)):
        predicted = model.predict(row)
        per_side.append({
            "game_id": row.game_id,
            "side": row.side,
            "rating": row.rating,
            "time_class": row.time_class,
            "mean_move_accuracy": row.mean_move_accuracy,
            "predicted_accuracy": predicted,
            "actual_accuracy": row.actual,
            "residual": row.actual - predicted,
        })
    return {
        "corpus_games": len(game_dirs),
        "evaluated_games": len(game_dirs) - len(missing),
        "sides": len(observations),
        "partial": bool(missing),
        "missing_evals": missing,
        "baseline_model": model_report["baseline"]["model"],
        "local_eval_method": "depth-18 MultiPV-3 GameEvals; one pre-move engine line means forced; terminal SAN # maps to mate; played eval reused for engine-best moves",
        "per_side": per_side,
        "residuals": summarize_residuals(observations, model, bootstrap_samples, seed),
        "caveat": "Local Stockfish and chess.com evaluations differ; residuals test the shared EP approximation and are not proof of the label curve's rating dependence.",
    }


def main() -> None:
    import argparse

    from fetch import write_json

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--model-report", type=Path, required=True, help="continuous-report.json")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--bootstrap", type=int, default=500)
    parser.add_argument("--seed", type=int, default=20261126)
    parser.add_argument("--allow-partial", action="store_true", help="smoke test only; not a corpus result")
    args = parser.parse_args()
    report = analyze_corpus(
        args.corpus,
        read_json(args.model_report),
        bootstrap_samples=args.bootstrap,
        seed=args.seed,
        allow_partial=args.allow_partial,
    )
    write_json(args.output, report)
    print(json.dumps({key: value for key, value in report.items() if key != "per_side"}, indent=2), flush=True)


if __name__ == "__main__":
    main()
