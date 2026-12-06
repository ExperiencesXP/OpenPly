#!/usr/bin/env python3
"""Evaluate the exported model on the enriched local-engine sample without tuning it."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

from openply_ml.data import portable_path  # noqa: E402
from openply_ml.export import predict_exported  # noqa: E402
from openply_ml.features import PLAIN_CLASSES, feature_names, is_deterministic_best  # noqa: E402
from openply_ml.local_domain import local_feature_row  # noqa: E402
from openply_ml.metrics import classification_metrics  # noqa: E402
from openply_ml.training import matrix_for  # noqa: E402
from train import sha256  # noqa: E402


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sample", type=Path, required=True)
    parser.add_argument("--analysis", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--scale", type=float, default=1.142)
    return parser.parse_args()


def predictions(
    model: dict[str, Any], rows: list[dict[str, str]]
) -> list[str]:
    include_rating = bool(model["provenance"]["include_rating"])
    names = feature_names(include_rating=include_rating)
    if list(names) != model["feature_names"]:
        raise ValueError("model feature order does not match the trainer")
    matrix = matrix_for(rows, include_rating=include_rating)
    return [
        predict_exported(
            model,
            vector,
            played_is_best=is_deterministic_best(row),
        )["label"]
        for row, vector in zip(rows, matrix, strict=True)
    ]


def main() -> None:
    args = parse_args()
    records = [
        json.loads(line)
        for line in args.sample.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    analysis = json.loads(args.analysis.read_text(encoding="utf-8"))
    model = json.loads(args.model.read_text(encoding="utf-8"))
    plain = [record for record in records if record["chesscom_class"] in PLAIN_CLASSES]
    expected = [record["chesscom_class"] for record in plain]
    chesscom_rows = [dict(record["chesscom"]) for record in plain]
    local_exact = [local_feature_row(record, best_policy="exact") for record in plain]
    local_same_search = [local_feature_row(record) for record in plain]
    scaled_exact = [
        local_feature_row(record, cp_scale=args.scale, best_policy="exact") for record in plain
    ]
    scaled_same_search = [
        local_feature_row(record, cp_scale=args.scale) for record in plain
    ]

    def with_chesscom_best(rows: list[dict[str, str]]) -> list[dict[str, str]]:
        copied = []
        for record, row in zip(plain, rows, strict=True):
            changed = dict(row)
            changed["played_is_best"] = record["chesscom"]["played_is_best"]
            copied.append(changed)
        return copied

    chesscom_local_best = [dict(row) for row in chesscom_rows]
    for row, local_row in zip(chesscom_local_best, local_same_search, strict=True):
        row["played_is_best"] = local_row["played_is_best"]
    sources = {
        "chesscom_eval_reference": chesscom_rows,
        "chesscom_eval_local_same_search_best_ablation": chesscom_local_best,
        "local_eval_chesscom_best_ablation": with_chesscom_best(local_same_search),
        "local_eval_exact_best_unscaled": local_exact,
        "local_eval_same_search_best_unscaled": local_same_search,
        "local_scaled_chesscom_best_ablation": with_chesscom_best(scaled_same_search),
        "local_eval_exact_best_provisional_scale": scaled_exact,
        "local_eval_same_search_best_provisional_scale": scaled_same_search,
    }
    metrics = {
        name: classification_metrics(expected, predictions(model, rows), PLAIN_CLASSES)
        for name, rows in sources.items()
    }
    report = {
        "schema": "openply-local-domain-diagnostic-v1",
        "role": (
            "Domain-shift diagnostic only; not model selection, calibration validation or "
            "the adoption gate."
        ),
        "sample": portable_path(args.sample),
        "sample_sha256": sha256(args.sample),
        "analysis_sha256": sha256(args.analysis),
        "model_sha256": sha256(args.model),
        "rows": len(records),
        "games": len({record["game_id"] for record in records}),
        "plain_rows": len(plain),
        "plain_games": len({record["game_id"] for record in plain}),
        "provisional_cp_scale": args.scale,
        "scale_confidence": analysis["recommendations"]["engine_cp_scale"]["confidence"],
        "scale_effective_sample_size": analysis["recommendations"]["engine_cp_scale"][
            "effective_sample_size"
        ],
        "best_uci": analysis["local_vs_chesscom"]["best_uci"],
        "metrics": metrics,
        "cautions": analysis["recommendations"]["cautions"],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8", newline="\n")
    for name, result in metrics.items():
        recalls = result["per_class"]
        print(
            f"{name}: agreement={result['agreement']:.4%} "
            f"balanced={result['balanced_recall']:.4%} "
            f"M/B/Miss={recalls['mistake']['recall']:.2%}/"
            f"{recalls['blunder']['recall']:.2%}/{recalls['miss']['recall']:.2%}"
        )
    print(f"report: {args.output}")


if __name__ == "__main__":
    main()
