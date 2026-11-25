#!/usr/bin/env python3
"""Install an exported model and generate identity-free native validation vectors."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from pathlib import Path
from typing import Any

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

from openply_ml.data import split_rows  # noqa: E402
from openply_ml.export import predict_exported, write_model_json  # noqa: E402
from openply_ml.features import PLAIN_CLASSES, engineered_features, feature_names  # noqa: E402
from openply_ml.training import matrix_for  # noqa: E402
from train import SEED, load_rows  # noqa: E402


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--output-model", type=Path, required=True)
    parser.add_argument("--output-validation", type=Path, required=True)
    return parser.parse_args()


def native_input(row: dict[str, str]) -> dict[str, Any]:
    def optional_int(name: str) -> int | None:
        return int(row[name]) if row.get(name) else None

    fen_fields = row["fen_before"].split()
    return {
        "played_is_best": row["played_is_best"] == "1",
        "mover_is_white": fen_fields[1] == "w",
        "eval_cp_white": optional_int("eval_cp_white"),
        "mate_white": optional_int("mate_white"),
        "best_eval_cp_white": optional_int("best_eval_cp_white"),
        "best_mate_white": optional_int("best_mate_white"),
        "mover_elo": optional_int("mover_elo"),
        "is_capture": row["is_capture"] == "1",
        "is_check": row["is_check"] == "1",
        "previous_class": row.get("prev_class") or None,
        "time_class": row.get("time_class") or None,
    }


def json_vector(vector: list[float] | np.ndarray) -> list[float | None]:
    return [float(value) if math.isfinite(float(value)) else None for value in vector]


def make_case(
    model: dict[str, Any],
    row: dict[str, str] | None,
    vector: list[float] | np.ndarray,
    tags: list[str],
) -> dict[str, Any]:
    played_is_best = bool(row and row["played_is_best"] == "1")
    prediction = predict_exported(model, vector, played_is_best=played_is_best)
    return {
        "tags": tags,
        "input": native_input(row) if row is not None else None,
        "played_is_best": played_is_best,
        "vector": json_vector(vector),
        "expected_label": prediction["label"],
        "expected_probabilities": prediction["probabilities"],
    }


def main() -> None:
    args = parse_args()
    model = json.loads(args.model.read_text(encoding="utf-8"))
    include_rating = bool(model["provenance"]["include_rating"])
    rows = load_rows(args.csv)
    plain = [row for row in rows if row["chesscom_class"] in PLAIN_CLASSES]
    _, held_out = split_rows(plain)
    rng = np.random.default_rng(SEED)
    selected: list[dict[str, str]] = []
    for label in PLAIN_CLASSES:
        candidates = [row for row in held_out if row["chesscom_class"] == label]
        indices = rng.choice(len(candidates), size=15, replace=False)
        selected.extend(candidates[int(index)] for index in indices)
    selected_ids = {id(row) for row in selected}
    mate_rows = [
        row
        for row in held_out
        if (row["mate_white"] or row["best_mate_white"]) and id(row) not in selected_ids
    ]
    selected.extend(mate_rows[:12])

    cases: list[dict[str, Any]] = []
    for index, row in enumerate(selected):
        tags = ["held_out", f"class:{row['chesscom_class']}"]
        if row["mate_white"] or row["best_mate_white"]:
            tags.append("mate")
        vector = matrix_for([row], include_rating=include_rating)[0]
        cases.append(make_case(model, row, vector, tags))

    missing = dict(selected[0])
    for field in (
        "eval_cp_white",
        "mate_white",
        "best_eval_cp_white",
        "best_mate_white",
        "mover_elo",
        "prev_class",
        "time_class",
    ):
        missing[field] = ""
    missing["played_is_best"] = "0"
    missing["prev_class"] = "future-label"
    missing_vector = matrix_for([missing], include_rating=include_rating)[0]
    cases.append(
        make_case(model, missing, missing_vector, ["synthetic", "missing", "unknown"])
    )

    best_missing = dict(missing)
    best_missing["played_is_best"] = "1"
    best_vector = matrix_for([best_missing], include_rating=include_rating)[0]
    cases.append(
        make_case(model, best_missing, best_vector, ["synthetic", "missing", "best"])
    )

    tie_vector = matrix_for([selected[0]], include_rating=include_rating)[0]
    root: list[float | int] | None = None
    for class_trees in model["trees"]:
        for tree in class_trees:
            candidate = tree["nodes"][0]
            if candidate[0] == 0:
                root = candidate
                break
        if root is not None:
            break
    if root is None:
        raise ValueError("model has no internal root for a tie probe")
    tie_vector[int(root[1])] = float(root[2])
    cases.append(make_case(model, None, tie_vector, ["synthetic", "tie", "leaf"]))
    cases.append(
        make_case(
            model,
            None,
            np.zeros(len(model["feature_names"])),
            ["synthetic", "zero_vector", "leaf"],
        )
    )

    model_size = write_model_json(model, args.output_model)
    model_sha = hashlib.sha256(args.output_model.read_bytes()).hexdigest()
    fixture = {
        "format": "openply-native-validation-v1",
        "model_sha256": model_sha,
        "model_bytes": model_size,
        "feature_order": model["feature_names"],
        "rows": len(cases),
        "cases": cases,
    }
    args.output_validation.parent.mkdir(parents=True, exist_ok=True)
    args.output_validation.write_text(
        json.dumps(fixture, separators=(",", ":"), allow_nan=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(
        f"model={args.output_model} bytes={model_size} sha256={model_sha}\n"
        f"validation={args.output_validation} rows={len(cases)} "
        f"mate={sum('mate' in case['tags'] for case in cases)}"
    )


if __name__ == "__main__":
    main()
