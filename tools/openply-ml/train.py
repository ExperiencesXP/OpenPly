#!/usr/bin/env python3
"""Train and evaluate OpenPly's chess.com plain-label candidates.

Example (from the repository root):
  python -I tools/openply-ml/train.py --csv <moves-with-context.csv.gz> --output-dir <cache/ml>
"""

from __future__ import annotations

import argparse
import csv
import gzip
import hashlib
import json
import os
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
import sklearn
from sklearn.ensemble import HistGradientBoostingClassifier
from sklearn.impute import SimpleImputer
from sklearn.linear_model import LogisticRegression
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

sys.path.insert(0, str(Path(__file__).resolve().parent))

from openply_ml.data import portable_path, split_rows  # noqa: E402
from openply_ml.export import export_histogram_model, write_model_json  # noqa: E402
from openply_ml.features import PLAIN_CLASSES, feature_names, is_deterministic_best  # noqa: E402
from openply_ml.metrics import classification_metrics  # noqa: E402
from openply_ml.training import (  # noqa: E402
    cluster_bootstrap,
    fit_with_class_weight,
    matrix_for,
    predict_with_best,
    resolve_class_weight,
)

EXPECTED_SHA256 = "6edaf4f9034fd21824059c9873203e3ea8754b4866a784597689edfef8423c22"
EXPECTED_ROWS = 77_696
EXPECTED_PLAIN_ROWS = 64_492
SEED = 20_261_125
CANDIDATES = (
    "linear_rating",
    "linear_no_rating",
    "hgb_rating",
    "hgb_no_rating",
    "hgb_miss_balanced_rating",
    "hgb_miss_balanced_no_rating",
    "hgb_soft_balanced_rating",
    "hgb_soft_balanced_no_rating",
    "hgb_balanced_rating",
    "hgb_balanced_no_rating",
)
GRADING6 = {
    "train_agreement": 0.890,
    "held_out_agreement": 0.894,
    "held_out_recall": {
        "best": 1.000,
        "excellent": 0.987,
        "good": 0.891,
        "inaccuracy": 0.829,
        "miss": 0.725,
        "mistake": 0.494,
        "blunder": 0.294,
    },
}


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--csv",
        type=Path,
        default=os.environ.get("OPENPLY_OBF_CSV")
        or os.path.join(
            os.environ.get("OPENPLY_DATA", os.path.join(os.path.expanduser("~"), ".cache", "openply", "data")),
            "open-brilly-finder",
            "moves-with-context.csv.gz",
        ),
    )
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--candidates", nargs="+", choices=CANDIDATES, default=CANDIDATES)
    parser.add_argument("--bootstrap", type=int, default=250)
    parser.add_argument("--max-iter", type=int, default=120)
    args = parser.parse_args()
    if args.csv is None:
        parser.error("--csv or OPENPLY_OBF_CSV is required")
    return args


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_rows(path: Path) -> list[dict[str, str]]:
    actual_sha = sha256(path)
    if actual_sha != EXPECTED_SHA256:
        raise ValueError(f"dataset SHA-256 mismatch: {actual_sha}")
    with gzip.open(path, "rt", encoding="utf-8", newline="") as source:
        rows = list(csv.DictReader(source))
    plain = [row for row in rows if row["chesscom_class"] in PLAIN_CLASSES]
    if len(rows) != EXPECTED_ROWS or len(plain) != EXPECTED_PLAIN_ROWS:
        raise ValueError(f"unexpected dataset dimensions: {len(rows)} total, {len(plain)} plain")
    if len({row["game_id"] for row in rows}) != 1_005:
        raise ValueError("unexpected game count")
    return rows


def weight_mode(name: str) -> str:
    if "miss_balanced" in name:
        return "miss_balanced"
    if "soft_balanced" in name:
        return "soft_balanced"
    if "balanced" in name:
        return "balanced"
    return "none"


def build_model(name: str, max_iter: int, target: np.ndarray) -> Any:
    class_weight = resolve_class_weight(weight_mode(name), target)
    estimator_class_weight = class_weight if isinstance(class_weight, str) else None
    if name.startswith("linear"):
        return make_pipeline(
            SimpleImputer(strategy="median", add_indicator=True),
            StandardScaler(),
            LogisticRegression(
                C=1.0,
                class_weight=estimator_class_weight,
                max_iter=1_000,
                random_state=SEED,
            ),
        )
    return HistGradientBoostingClassifier(
        learning_rate=0.08,
        max_iter=max_iter,
        max_leaf_nodes=15,
        min_samples_leaf=25,
        l2_regularization=1.0,
        class_weight=estimator_class_weight,
        early_stopping=False,
        random_state=SEED,
    )


def parameters(name: str, max_iter: int) -> dict[str, Any]:
    if name.startswith("linear"):
        return {
            "type": "multinomial_logistic_regression",
            "C": 1.0,
            "max_iter": 1_000,
            "imputation": "median plus missing indicators",
            "scaling": "standard",
            "class_weight": weight_mode(name),
        }
    return {
        "type": "hist_gradient_boosting",
        "learning_rate": 0.08,
        "max_iter": max_iter,
        "max_leaf_nodes": 15,
        "min_samples_leaf": 25,
        "l2_regularization": 1.0,
        "max_bins": 255,
        "early_stopping": False,
        "class_weight": weight_mode(name),
    }


def comparison(metrics: dict[str, Any]) -> dict[str, Any]:
    return {
        "agreement_points": 100.0 * (metrics["agreement"] - GRADING6["held_out_agreement"]),
        "recall_points": {
            label: 100.0 * (metrics["per_class"][label]["recall"] - baseline)
            for label, baseline in GRADING6["held_out_recall"].items()
        },
        "beats_by_at_least_one_point": metrics["agreement"] >= 0.904,
    }


def main() -> None:
    args = parse_args()
    started = time.monotonic()
    all_rows = load_rows(args.csv)
    plain_rows = [row for row in all_rows if row["chesscom_class"] in PLAIN_CLASSES]
    train_rows, held_out_rows = split_rows(plain_rows)
    train_non_best = [row for row in train_rows if not is_deterministic_best(row)]
    expected_train = [row["chesscom_class"] for row in train_rows]
    expected_held_out = [row["chesscom_class"] for row in held_out_rows]
    args.output_dir.mkdir(parents=True, exist_ok=True)
    summary: dict[str, Any] = {
        "experiment": "openply-parity-ml-v1",
        "dataset": {
            "source": "https://github.com/Dash1971/open-brilly-finder",
            "licence": "AGPL-3.0",
            "sha256": EXPECTED_SHA256,
            "rows": len(all_rows),
            "games": len({row["game_id"] for row in all_rows}),
            "plain_rows": len(plain_rows),
            "train_rows": len(train_rows),
            "held_out_rows": len(held_out_rows),
            "train_games": len({row["game_id"] for row in train_rows}),
            "held_out_games": len({row["game_id"] for row in held_out_rows}),
        },
        "split": "FNV-1a-64(game_id) % 5 == 0 is held out; identical to grading-6",
        "training_seed": SEED,
        "depth_used": False,
        "numpy_version": np.__version__,
        "sklearn_version": sklearn.__version__,
        "grading6": GRADING6,
        "candidates": {},
    }
    summary_path = args.output_dir / "experiment.json"

    for name in args.candidates:
        candidate_started = time.monotonic()
        include_rating = not name.endswith("no_rating")
        names = feature_names(include_rating=include_rating)
        matrix = matrix_for(train_non_best, include_rating=include_rating)
        target = np.asarray([row["chesscom_class"] for row in train_non_best])
        model = build_model(name, args.max_iter, target)
        resolved_class_weight = fit_with_class_weight(
            model, matrix, target, weight_mode(name)
        )
        predicted_train = predict_with_best(model, train_rows, include_rating=include_rating)
        predicted_held_out = predict_with_best(model, held_out_rows, include_rating=include_rating)
        train_metrics = classification_metrics(expected_train, predicted_train, PLAIN_CLASSES)
        held_out_metrics = classification_metrics(
            expected_held_out, predicted_held_out, PLAIN_CLASSES
        )
        uncertainty = None
        if args.bootstrap:
            uncertainty = cluster_bootstrap(
                held_out_rows,
                expected_held_out,
                predicted_held_out,
                repetitions=args.bootstrap,
                seed=SEED,
            )
        result: dict[str, Any] = {
            "include_rating": include_rating,
            "feature_names": list(names),
            "parameters": parameters(name, args.max_iter),
            "resolved_class_weight": resolved_class_weight,
            "train_metrics": train_metrics,
            "held_out_metrics": held_out_metrics,
            "held_out_game_bootstrap": uncertainty,
            "baseline_comparison": comparison(held_out_metrics),
            "training_seconds": time.monotonic() - candidate_started,
        }
        if name.startswith("hgb"):
            provenance = {
                "experiment": "openply-parity-ml-v1",
                "candidate": name,
                "data_sha256": EXPECTED_SHA256,
                "data_source": "https://github.com/Dash1971/open-brilly-finder",
                "data_licence": "AGPL-3.0",
                "training_seed": SEED,
                "split": "FNV-1a-64(game_id) % 5 == 0",
                "include_rating": include_rating,
                "depth_used": False,
                "feature_order": list(names),
                "parameters": parameters(name, args.max_iter),
                "resolved_class_weight": result["resolved_class_weight"],
                "metrics": {
                    "train": train_metrics,
                    "held_out": held_out_metrics,
                    "held_out_game_bootstrap": uncertainty,
                    "grading6_comparison": comparison(held_out_metrics),
                },
                "numpy_version": np.__version__,
                "sklearn_version": sklearn.__version__,
            }
            exported = export_histogram_model(model, names, provenance)
            model_path = args.output_dir / f"{name}.json"
            result["model_bytes"] = write_model_json(exported, model_path)
            result["model_path"] = portable_path(model_path)
        summary["candidates"][name] = result
        summary_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
        recalls = result["baseline_comparison"]["recall_points"]
        print(
            f"{name}: train={train_metrics['agreement']:.4%} "
            f"held-out={held_out_metrics['agreement']:.4%} "
            f"balanced={held_out_metrics['balanced_recall']:.4%} "
            f"M/B/Miss deltas={recalls['mistake']:+.1f}/{recalls['blunder']:+.1f}/"
            f"{recalls['miss']:+.1f}pp bytes={result.get('model_bytes')}",
            flush=True,
        )

    exportable = [
        (name, result)
        for name, result in summary["candidates"].items()
        if name.startswith("hgb")
    ]
    if exportable:
        best_name, _ = max(
            exportable,
            key=lambda item: (
                item[1]["held_out_metrics"]["agreement"],
                item[1]["held_out_metrics"]["balanced_recall"],
            ),
        )
        summary["best_exportable_by_held_out_agreement"] = best_name
    summary["total_seconds"] = time.monotonic() - started
    summary_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(f"summary: {summary_path} ({summary['total_seconds']:.1f}s)", flush=True)


if __name__ == "__main__":
    main()
