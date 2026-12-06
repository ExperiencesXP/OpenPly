#!/usr/bin/env python3
"""Train and validate plain-class candidates on local Stockfish JSONL evaluations."""

from __future__ import annotations

import argparse
import json
import sys
import time
from collections import Counter
from dataclasses import dataclass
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

from openply_ml.data import portable_path  # noqa: E402
from openply_ml.export import (  # noqa: E402
    export_histogram_model,
    export_logistic_model,
    predict_exported,
    write_model_json,
)
from openply_ml.features import PLAIN_CLASSES  # noqa: E402
from openply_ml.local_data import load_local_data, sha256, split_local_rows  # noqa: E402
from openply_ml.local_domain import local_feature_row  # noqa: E402
from openply_ml.local_features import local_feature_names, local_same_search_best  # noqa: E402
from openply_ml.local_metrics import (  # noqa: E402
    paired_cluster_bootstrap,
    rake_weights,
    weighted_classification_metrics,
)
from openply_ml.local_training import fit_local_model, local_matrix, predict_local_with_best  # noqa: E402
from openply_ml.metrics import classification_metrics  # noqa: E402
from openply_ml.training import cluster_bootstrap, matrix_for  # noqa: E402

SEED = 20_261_126
EXPERIMENT = "openply-local-plain-ml-v1"
SPLIT = "FNV-1a-64(game_id) % 5 == 0 is held out; identical to grading-6"


@dataclass(frozen=True)
class Candidate:
    name: str
    kind: str
    include_rating: bool
    raked: bool
    weight_mode: str


CANDIDATES = (
    Candidate("linear_raw", "linear", True, False, "none"),
    Candidate("linear_raked", "linear", True, True, "none"),
    Candidate("linear_raked_soft", "linear", True, True, "soft_balanced"),
    Candidate("linear_raked_balanced", "linear", True, True, "balanced"),
    Candidate("hgb_raw", "hgb", True, False, "none"),
    Candidate("hgb_raked", "hgb", True, True, "none"),
    Candidate("hgb_raked_soft", "hgb", True, True, "soft_balanced"),
    Candidate("hgb_raked_miss", "hgb", True, True, "miss_balanced"),
    Candidate("hgb_raked_balanced", "hgb", True, True, "balanced"),
    Candidate("hgb_no_rating_raked", "hgb", False, True, "none"),
    Candidate("hgb_no_rating_raked_soft", "hgb", False, True, "soft_balanced"),
)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--sample", type=Path)
    parser.add_argument("--corpus-summary", type=Path, required=True)
    parser.add_argument("--grading6-predictions", type=Path, required=True)
    parser.add_argument("--previous-model", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--metrics-output", type=Path, required=True)
    parser.add_argument("--export-model", type=Path, required=True)
    parser.add_argument("--candidates", nargs="+", choices=[c.name for c in CANDIDATES])
    parser.add_argument("--bootstrap", type=int, default=1000)
    parser.add_argument("--max-iter", type=int, default=120)
    return parser.parse_args()


def build_model(candidate: Candidate, max_iter: int) -> Any:
    if candidate.kind == "linear":
        return make_pipeline(
            SimpleImputer(strategy="median", add_indicator=True),
            StandardScaler(),
            LogisticRegression(C=1.0, max_iter=1000, random_state=SEED),
        )
    return HistGradientBoostingClassifier(
        learning_rate=0.08,
        max_iter=max_iter,
        max_leaf_nodes=15,
        min_samples_leaf=25,
        l2_regularization=1.0,
        early_stopping=False,
        random_state=SEED,
    )


def parameters(candidate: Candidate, max_iter: int) -> dict[str, Any]:
    shared = {
        "class_weight": candidate.weight_mode,
        "raked_sample_weights": candidate.raked,
    }
    if candidate.kind == "linear":
        return shared | {
            "type": "multinomial_logistic_regression",
            "C": 1.0,
            "max_iter": 1000,
            "imputation": "median plus missing indicators",
            "scaling": "standard",
        }
    return shared | {
        "type": "hist_gradient_boosting",
        "learning_rate": 0.08,
        "max_iter": max_iter,
        "max_leaf_nodes": 15,
        "min_samples_leaf": 25,
        "l2_regularization": 1.0,
        "max_bins": 255,
        "early_stopping": False,
    }


def without_weights(raking: dict[str, Any]) -> dict[str, Any]:
    return {key: value for key, value in raking.items() if key != "weights"}


def target_marginals(summary_path: Path) -> dict[str, dict[str, int]]:
    source = json.loads(summary_path.read_text(encoding="utf-8"))
    if source.get("status") != "complete" or source.get("rows_completed") != 6000:
        raise ValueError("local corpus summary is not the completed 6,000-row profile")
    target = source["raking"]["full_corpus_counts"]
    return {
        "labels": {label: target["labels"][label] for label in PLAIN_CLASSES},
        "time_classes": target["time_classes"],
        "rating_buckets": target["rating_buckets"],
        "tactical": target["tactical"],
    }


def grading6_predictions(
    path: Path, plain_records: list[dict[str, Any]]
) -> tuple[list[str], dict[str, Any]]:
    report = json.loads(path.read_text(encoding="utf-8"))
    if report.get("schema") != "openply-local-grading6-predictions-v1":
        raise ValueError("unexpected grading-6 prediction schema")
    if report.get("rules_version") != "openply-grading-6":
        raise ValueError("baseline was not produced by grading-6")
    rows = report["predictions"]
    if report.get("rows") != len(plain_records) or len(rows) != len(plain_records):
        raise ValueError("grading-6 predictions do not cover every plain row")
    predictions = []
    for record, prediction in zip(plain_records, rows, strict=True):
        if prediction["expected"] != record["chesscom_class"]:
            raise ValueError("grading-6 prediction order/labels do not match local records")
        predictions.append(prediction["prediction"])
    return predictions, {
        "sha256": sha256(path),
        "rules_version": report["rules_version"],
        "raw_out_of_scope": report["raw_out_of_scope"],
    }


def previous_predictions(
    model_path: Path, held_out: list[dict[str, Any]]
) -> tuple[list[str], dict[str, Any]]:
    model = json.loads(model_path.read_text(encoding="utf-8"))
    include_rating = bool(model["provenance"]["include_rating"])
    rows = [local_feature_row(record) for record in held_out]
    matrix = matrix_for(rows, include_rating=include_rating)
    predictions = [
        predict_exported(
            model,
            vector,
            played_is_best=row["played_is_best"] == "1",
        )["label"]
        for row, vector in zip(rows, matrix, strict=True)
    ]
    return predictions, {
        "path": portable_path(model_path),
        "sha256": sha256(model_path),
        "candidate": model["provenance"]["candidate"],
        "feature_adapter": "existing local_feature_row; White-POV scores oriented by mover colour",
    }


def counts(records: list[dict[str, Any]]) -> dict[str, int]:
    return dict(Counter(record["chesscom_class"] for record in records))


def minority_recalls_preserved(
    metrics: dict[str, Any], grading6: dict[str, Any]
) -> bool:
    return all(
        metrics["per_class"][label]["recall"] >= grading6["per_class"][label]["recall"]
        for label in ("mistake", "blunder", "miss")
    )


def main() -> None:
    args = parse_args()
    started = time.monotonic()
    records, provenance = load_local_data(args.corpus, args.sample)
    plain = [record for record in records if record["chesscom_class"] in PLAIN_CLASSES]
    train, held_out = split_local_rows(plain)
    train_non_best = [record for record in train if not local_same_search_best(record)]
    expected_train = [record["chesscom_class"] for record in train]
    expected_held_out = [record["chesscom_class"] for record in held_out]
    args.output_dir.mkdir(parents=True, exist_ok=True)

    grading_all, grading_provenance = grading6_predictions(args.grading6_predictions, plain)
    grading_by_key = {
        (record["game_id"], record["ply"]): prediction
        for record, prediction in zip(plain, grading_all, strict=True)
    }
    grading_held_out = [
        grading_by_key[(record["game_id"], record["ply"])] for record in held_out
    ]
    previous_held_out, previous_provenance = previous_predictions(args.previous_model, held_out)
    target = target_marginals(args.corpus_summary)
    train_raking = rake_weights(
        train,
        target,
        dimensions=("labels", "time_classes", "rating_buckets", "tactical"),
    )
    held_out_raking = rake_weights(
        train[:0] + held_out,
        target,
        dimensions=("labels", "time_classes", "tactical"),
    )
    held_out_weights = held_out_raking["weights"]
    train_non_best_weights = [
        weight
        for record, weight in zip(train, train_raking["weights"], strict=True)
        if not local_same_search_best(record)
    ]

    summary: dict[str, Any] = {
        "experiment": EXPERIMENT,
        "dataset": provenance
        | {
            "train_rows": len(train),
            "train_games": len({record["game_id"] for record in train}),
            "train_label_counts": counts(train),
            "held_out_rows": len(held_out),
            "held_out_games": len({record["game_id"] for record in held_out}),
            "held_out_label_counts": counts(held_out),
            "train_non_best_rows": len(train_non_best),
            "held_out_below_2100_rows": sum(record["mover_elo"] < 2100 for record in held_out),
            "train_below_1500_rows": sum(record["mover_elo"] < 1500 for record in train),
        },
        "split": SPLIT,
        "training_seed": SEED,
        "numpy_version": np.__version__,
        "sklearn_version": sklearn.__version__,
        "raking": {
            "target": "full source-corpus marginals; labels restricted to the seven plain classes",
            "train": without_weights(train_raking),
            "held_out": without_weights(held_out_raking),
            "held_out_rating_limit": (
                "rating raking is impossible: no held-out row is below 2100; raw and raked "
                "estimates do not measure low-rating generalisation"
            ),
        },
        "baselines": {},
        "candidates": {},
    }
    for name, predictions, metadata in (
        ("grading6", grading_held_out, grading_provenance),
        ("chesscom_plain_v1", previous_held_out, previous_provenance),
    ):
        summary["baselines"][name] = {
            "provenance": metadata,
            "held_out_metrics": classification_metrics(
                expected_held_out, predictions, PLAIN_CLASSES
            ),
            "held_out_raked_metrics": weighted_classification_metrics(
                expected_held_out, predictions, PLAIN_CLASSES, held_out_weights
            ),
        }

    selected_candidates = [
        candidate for candidate in CANDIDATES if args.candidates is None or candidate.name in args.candidates
    ]
    grading_metrics = summary["baselines"]["grading6"]["held_out_metrics"]
    for candidate in selected_candidates:
        candidate_started = time.monotonic()
        names = local_feature_names(include_rating=candidate.include_rating)
        matrix = local_matrix(train_non_best, include_rating=candidate.include_rating)
        target_labels = np.asarray([record["chesscom_class"] for record in train_non_best])
        model = build_model(candidate, args.max_iter)
        resolved_weight = fit_local_model(
            model,
            matrix,
            target_labels,
            weight_mode=candidate.weight_mode,
            row_weights=train_non_best_weights if candidate.raked else None,
        )
        predicted_train = predict_local_with_best(
            model, train, include_rating=candidate.include_rating
        )
        predicted_held_out = predict_local_with_best(
            model, held_out, include_rating=candidate.include_rating
        )
        train_metrics = classification_metrics(expected_train, predicted_train, PLAIN_CLASSES)
        held_out_metrics = classification_metrics(
            expected_held_out, predicted_held_out, PLAIN_CLASSES
        )
        result: dict[str, Any] = {
            "kind": candidate.kind,
            "include_rating": candidate.include_rating,
            "feature_names": list(names),
            "parameters": parameters(candidate, args.max_iter),
            "resolved_class_weight": resolved_weight,
            "train_metrics": train_metrics,
            "held_out_metrics": held_out_metrics,
            "held_out_raked_metrics": weighted_classification_metrics(
                expected_held_out, predicted_held_out, PLAIN_CLASSES, held_out_weights
            ),
            "minority_recalls_preserved": minority_recalls_preserved(
                held_out_metrics, grading_metrics
            ),
            "training_seconds": time.monotonic() - candidate_started,
        }
        model_provenance = {
            "experiment": EXPERIMENT,
            "candidate": candidate.name,
            "data": provenance,
            "training_seed": SEED,
            "split": SPLIT,
            "include_rating": candidate.include_rating,
            "depth_used": False,
            "feature_order": list(names),
            "parameters": parameters(candidate, args.max_iter),
            "resolved_class_weight": resolved_weight,
            "metrics": {
                "train": train_metrics,
                "held_out": held_out_metrics,
                "held_out_raked": result["held_out_raked_metrics"],
            },
            "numpy_version": np.__version__,
            "sklearn_version": sklearn.__version__,
        }
        exported = (
            export_histogram_model(model, names, model_provenance)
            if candidate.kind == "hgb"
            else export_logistic_model(model, names, model_provenance)
        )
        model_path = args.output_dir / f"{candidate.name}.json"
        result["model_bytes"] = write_model_json(exported, model_path)
        result["model_path"] = portable_path(model_path)
        summary["candidates"][candidate.name] = result
        print(
            f"{candidate.name}: train={train_metrics['agreement']:.4%} "
            f"held-out={held_out_metrics['agreement']:.4%} "
            f"raked={result['held_out_raked_metrics']['agreement']:.4%} "
            f"balanced={held_out_metrics['balanced_recall']:.4%} "
            f"minority-preserved={result['minority_recalls_preserved']}",
            flush=True,
        )

    if not summary["candidates"]:
        raise ValueError("no candidates selected")
    best_name, best_result = max(
        summary["candidates"].items(),
        key=lambda item: (
            item[1]["minority_recalls_preserved"],
            item[1]["held_out_metrics"]["agreement"],
            item[1]["held_out_metrics"]["balanced_recall"],
        ),
    )
    best_candidate = next(candidate for candidate in CANDIDATES if candidate.name == best_name)
    best_model = build_model(best_candidate, args.max_iter)
    best_matrix = local_matrix(train_non_best, include_rating=best_candidate.include_rating)
    best_target = np.asarray([record["chesscom_class"] for record in train_non_best])
    fit_local_model(
        best_model,
        best_matrix,
        best_target,
        weight_mode=best_candidate.weight_mode,
        row_weights=train_non_best_weights if best_candidate.raked else None,
    )
    best_held_out_predictions = predict_local_with_best(
        best_model, held_out, include_rating=best_candidate.include_rating
    )
    uncertainty = cluster_bootstrap(
        held_out,
        expected_held_out,
        best_held_out_predictions,
        repetitions=args.bootstrap,
        seed=SEED,
    ) if args.bootstrap else None
    paired = {
        baseline: paired_cluster_bootstrap(
            held_out,
            expected_held_out,
            best_held_out_predictions,
            predictions,
            repetitions=args.bootstrap,
            seed=SEED,
        )
        for baseline, predictions in (
            ("grading6", grading_held_out),
            ("chesscom_plain_v1", previous_held_out),
        )
    } if args.bootstrap else {}
    best_metrics = best_result["held_out_metrics"]
    previous_metrics = summary["baselines"]["chesscom_plain_v1"]["held_out_metrics"]
    previous_ci = paired.get("chesscom_plain_v1", {}).get("agreement_delta_95ci")
    adoption = {
        "agreement_gain_over_grading6_points": 100.0
        * (best_metrics["agreement"] - grading_metrics["agreement"]),
        "agreement_gain_over_previous_points": 100.0
        * (best_metrics["agreement"] - previous_metrics["agreement"]),
        "beats_grading6_by_at_least_one_point": best_metrics["agreement"]
        >= grading_metrics["agreement"] + 0.01,
        "beats_previous_decisively": bool(previous_ci and previous_ci[0] > 0.0),
        "minority_recalls_preserved": best_result["minority_recalls_preserved"],
        "selection_rule": (
            "maximise raw held-out agreement among candidates with no Mistake/Blunder/Miss "
            "recall below grading-6; balanced recall breaks ties"
        ),
    }
    adoption["adopt"] = bool(
        adoption["beats_grading6_by_at_least_one_point"]
        and adoption["beats_previous_decisively"]
        and adoption["minority_recalls_preserved"]
    )
    adoption["recommendation"] = "plain-class candidate" if adoption["adopt"] else "shadow-only"
    best_result["held_out_game_bootstrap"] = uncertainty
    best_result["paired_bootstrap"] = paired
    summary["best_model"] = best_name
    summary["adoption"] = adoption

    exported_path = args.output_dir / f"{best_name}.json"
    exported = json.loads(exported_path.read_text(encoding="utf-8"))
    exported["provenance"]["metrics"] = {
        "train": best_result["train_metrics"],
        "held_out": best_metrics,
        "held_out_raked": best_result["held_out_raked_metrics"],
        "held_out_game_bootstrap": uncertainty,
        "paired_bootstrap": paired,
        "baselines": summary["baselines"],
        "adoption": adoption,
    }
    exported["provenance"]["raking"] = summary["raking"]
    exported["provenance"]["data"]["train_rows"] = len(train)
    exported["provenance"]["data"]["held_out_rows"] = len(held_out)
    best_result["model_bytes"] = write_model_json(exported, args.export_model)
    best_result["exported_model"] = portable_path(args.export_model)
    best_result["exported_model_sha256"] = sha256(args.export_model)
    args.metrics_output.parent.mkdir(parents=True, exist_ok=True)
    summary["total_seconds"] = time.monotonic() - started
    args.metrics_output.write_text(
        json.dumps(summary, indent=2, allow_nan=False) + "\n", encoding="utf-8", newline="\n"
    )
    (args.output_dir / "experiment.json").write_text(
        json.dumps(summary, indent=2, allow_nan=False) + "\n", encoding="utf-8", newline="\n"
    )
    print(
        f"best={best_name} agreement={best_metrics['agreement']:.4%} "
        f"adopt={adoption['adopt']} model={args.export_model} "
        f"bytes={best_result['model_bytes']} total={summary['total_seconds']:.1f}s",
        flush=True,
    )


if __name__ == "__main__":
    main()
