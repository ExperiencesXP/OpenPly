#!/usr/bin/env python3
"""Generate identity-free native validation cases for the selected local model."""

from __future__ import annotations

import argparse
import copy
import json
import math
import sys
from pathlib import Path
from typing import Any

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

from openply_ml.export import predict_exported  # noqa: E402
from openply_ml.features import PLAIN_CLASSES  # noqa: E402
from openply_ml.local_data import load_local_data, sha256, split_local_rows  # noqa: E402
from openply_ml.local_features import local_native_input  # noqa: E402
from openply_ml.local_training import local_matrix  # noqa: E402
from train_local import SEED  # noqa: E402


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--sample", type=Path)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--output-validation", type=Path, required=True)
    return parser.parse_args()


def json_vector(vector: list[float] | np.ndarray) -> list[float | None]:
    return [float(value) if math.isfinite(float(value)) else None for value in vector]


def make_case(
    model: dict[str, Any],
    record: dict[str, Any] | None,
    vector: list[float] | np.ndarray,
    tags: list[str],
) -> dict[str, Any]:
    played_is_best = bool(record and local_native_input(record)["played_is_best"])
    prediction = predict_exported(model, vector, played_is_best=played_is_best)
    return {
        "tags": tags,
        "input": local_native_input(record) if record is not None else None,
        "played_is_best": played_is_best,
        "vector": json_vector(vector),
        "expected_label": prediction["label"],
        "expected_probabilities": prediction["probabilities"],
    }


def main() -> None:
    args = parse_args()
    model = json.loads(args.model.read_text(encoding="utf-8"))
    include_rating = bool(model["provenance"]["include_rating"])
    records, _ = load_local_data(args.corpus, args.sample)
    plain = [record for record in records if record["chesscom_class"] in PLAIN_CLASSES]
    _, held_out = split_local_rows(plain)
    rng = np.random.default_rng(SEED)
    selected: list[dict[str, Any]] = []
    for label in PLAIN_CLASSES:
        candidates = [record for record in held_out if record["chesscom_class"] == label]
        count = min(15, len(candidates))
        indices = rng.choice(len(candidates), size=count, replace=False)
        selected.extend(candidates[int(index)] for index in indices)
    selected_ids = {id(record) for record in selected}
    mate_rows = [
        record
        for record in held_out
        if id(record) not in selected_ids
        and any(
            record[section].get(key) is not None
            for section, keys in (
                ("local_before", ("best_mate_white", "second_mate_white", "third_mate_white")),
                ("local_after", ("best_mate_white",)),
            )
            for key in keys
        )
    ]
    selected.extend(mate_rows[:12])

    cases: list[dict[str, Any]] = []
    for record in selected:
        tags = ["held_out", f"class:{record['chesscom_class']}"]
        played = record["local_before"].get("played_move") or {}
        if any(
            value is not None
            for value in (
                record["local_before"].get("best_mate_white"),
                record["local_before"].get("second_mate_white"),
                played.get("mate_white"),
                record["local_after"].get("best_mate_white"),
            )
        ):
            tags.append("mate")
        vector = local_matrix([record], include_rating=include_rating)[0]
        cases.append(make_case(model, record, vector, tags))

    missing = copy.deepcopy(selected[0])
    missing["local_before"].update(
        best_uci="a1a2",
        best_cp_white=None,
        best_mate_white=None,
        second_cp_white=None,
        second_mate_white=None,
        third_cp_white=None,
        third_mate_white=None,
        played_move=None,
    )
    missing["local_after"].update(best_cp_white=None, best_mate_white=None)
    missing["mover_elo"] = None
    missing["time_class"] = ""
    missing["chesscom"]["prev_class"] = "future-label"
    missing_vector = local_matrix([missing], include_rating=include_rating)[0]
    cases.append(make_case(model, missing, missing_vector, ["synthetic", "missing", "unknown"]))

    best_missing = copy.deepcopy(missing)
    best_missing["local_before"]["best_uci"] = best_missing["uci"]
    best_vector = local_matrix([best_missing], include_rating=include_rating)[0]
    cases.append(make_case(model, best_missing, best_vector, ["synthetic", "missing", "best"]))
    cases.append(
        make_case(
            model,
            None,
            np.zeros(len(model["feature_names"])),
            ["synthetic", "zero_vector"],
        )
    )
    fixture = {
        "format": "openply-local-native-validation-v1",
        "model_sha256": sha256(args.model),
        "model_bytes": args.model.stat().st_size,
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
        f"validation={args.output_validation} rows={len(cases)} "
        f"mate={sum('mate' in case['tags'] for case in cases)} model_sha256={fixture['model_sha256']}"
    )


if __name__ == "__main__":
    main()
