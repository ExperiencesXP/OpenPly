#!/usr/bin/env python3
"""Run the owner's committed parity game as a no-tuning local-model sanity check."""

from __future__ import annotations

import argparse
import json
import sys
from collections import Counter
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

from openply_ml.export import predict_exported  # noqa: E402
from openply_ml.features import PLAIN_CLASSES  # noqa: E402
from openply_ml.local_data import read_local_jsonl, sha256  # noqa: E402
from openply_ml.local_features import local_same_search_best  # noqa: E402
from openply_ml.local_training import local_matrix  # noqa: E402
from openply_ml.metrics import classification_metrics  # noqa: E402
from train_local import grading6_predictions, previous_predictions  # noqa: E402


def score_to_white(score: dict[str, Any], fen: str) -> tuple[int | None, int | None]:
    """Convert OpenPly's side-to-move Score JSON to the local corpus's White POV fields."""

    fields = fen.split()
    if len(fields) < 2 or fields[1] not in {"w", "b"}:
        raise ValueError("position FEN has no side to move")
    sign = 1 if fields[1] == "w" else -1
    value = int(score["value"]) * sign
    if score["kind"] == "cp":
        return value, None
    if score["kind"] == "mate":
        return None, value
    raise ValueError(f"unknown score kind: {score['kind']}")


def search_object(position: dict[str, Any], played_uci: str | None) -> dict[str, Any]:
    lines = []
    for index, line in enumerate(position["lines"], start=1):
        cp, mate = score_to_white(line["score"], position["fen"])
        lines.append(
            {
                "uci": line["uci"],
                "multipv": index,
                "cp_white": cp,
                "mate_white": mate,
                "pv": line.get("pv", []),
            }
        )

    def line_at(index: int) -> dict[str, Any]:
        return lines[index] if len(lines) > index else {}

    best = line_at(0)
    second = line_at(1)
    third = line_at(2)
    played = next((line for line in lines if line["uci"] == played_uci), None)
    return {
        "best_uci": best.get("uci"),
        "best_cp_white": best.get("cp_white"),
        "best_mate_white": best.get("mate_white"),
        "second_uci": second.get("uci"),
        "second_cp_white": second.get("cp_white"),
        "second_mate_white": second.get("mate_white"),
        "third_uci": third.get("uci"),
        "third_cp_white": third.get("cp_white"),
        "third_mate_white": third.get("mate_white"),
        "played_move": played,
        "lines": lines,
    }


def owner_records(
    game: dict[str, Any], evals: dict[str, Any], labels: dict[str, Any]
) -> list[dict[str, Any]]:
    """Construct review-time features without reading SAN as a model input."""

    by_ply: dict[int, str] = {}
    for move in labels["moves"]:
        if move.get("white") is not None:
            by_ply[2 * int(move["move"]) - 1] = move["white"]
        if move.get("black") is not None:
            by_ply[2 * int(move["move"])] = move["black"]
    positions = evals["positions"]
    if len(positions) != len(game["moves"]) + 1:
        raise ValueError("owner eval positions do not match game moves")
    records = []
    previous_class = ""
    for index, move in enumerate(game["moves"]):
        ply = int(move["ply"])
        label = by_ply[ply]
        # Capture/check are review facts, not SAN text features. SAN is discarded after deriving
        # those two public move facts; no player name, clock or SAN reaches either model.
        san = move["san"]
        before = search_object(positions[index], move["uci"])
        after = search_object(positions[index + 1], None)
        records.append(
            {
                "game_id": game["id"],
                "ply": ply,
                "uci": move["uci"],
                "chesscom_class": label,
                "mover_elo": game["white" if ply % 2 else "black"]["rating"],
                "time_class": game["time_control"]["speed"],
                "fen_before": positions[index]["fen"],
                "fen_after": positions[index + 1]["fen"],
                "chesscom": {
                    "is_capture": "1" if "x" in san else "0",
                    "is_check": "1" if san.endswith(("+", "#")) else "0",
                    "prev_class": previous_class,
                },
                "local_before": before,
                "local_after": after,
            }
        )
        previous_class = label
    return records


def local_predictions(model_path: Path, records: list[dict[str, Any]]) -> list[str]:
    model = json.loads(model_path.read_text(encoding="utf-8"))
    include_rating = bool(model["provenance"]["include_rating"])
    matrix = local_matrix(records, include_rating=include_rating)
    return [
        predict_exported(
            model,
            vector,
            played_is_best=local_same_search_best(record),
        )["label"]
        for record, vector in zip(records, matrix, strict=True)
    ]


def convert(args: argparse.Namespace) -> None:
    game = json.loads(args.game.read_text(encoding="utf-8"))
    evals = json.loads(args.evals.read_text(encoding="utf-8"))
    labels = json.loads(args.labels.read_text(encoding="utf-8"))
    records = owner_records(game, evals, labels)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        "".join(json.dumps(record, separators=(",", ":")) + "\n" for record in records),
        encoding="utf-8",
        newline="\n",
    )
    print(f"owner sanity: {len(records)} labelled plies -> {args.output}")


def score(args: argparse.Namespace) -> None:
    records = read_local_jsonl(args.input)
    plain = [record for record in records if record["chesscom_class"] in PLAIN_CLASSES]
    expected = [record["chesscom_class"] for record in plain]
    local = local_predictions(args.model, plain)
    previous, previous_provenance = previous_predictions(args.previous_model, plain)
    grading, grading_provenance = grading6_predictions(args.grading6_predictions, plain)
    report = {
        "schema": "openply-local-owner-sanity-v1",
        "role": "Read-only sanity check; never used for training, selection, calibration or tuning",
        "input_sha256": sha256(args.input),
        "model_sha256": sha256(args.model),
        "previous_model": previous_provenance,
        "grading6": grading_provenance,
        "labelled_plies": len(records),
        "plain_rows": len(plain),
        "plain_label_counts": dict(Counter(expected)),
        "mover_ratings": sorted({record["mover_elo"] for record in plain}),
        "evaluation_depths": sorted(
            {
                int(line["depth"])
                for position in json.loads(args.evals.read_text(encoding="utf-8"))["positions"]
                for line in position["lines"]
                if "depth" in line
            }
        ),
        "metrics": {
            "chesscom_local_plain_v1": classification_metrics(expected, local, PLAIN_CLASSES),
            "grading6": classification_metrics(expected, grading, PLAIN_CLASSES),
            "chesscom_plain_v1": classification_metrics(expected, previous, PLAIN_CLASSES),
        },
        "caution": "One low-rated game is not a generalisation estimate or an independent adoption gate",
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8", newline="\n"
    )
    for name, metrics in report["metrics"].items():
        print(f"{name}: agreement={metrics['agreement']:.4%} rows={metrics['rows']}")
    print(f"report={args.output}")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    for name in ("convert", "score"):
        subparser = subparsers.add_parser(name)
        subparser.add_argument("--game", type=Path, required=True)
        subparser.add_argument("--evals", type=Path, required=True)
        subparser.add_argument("--labels", type=Path, required=True)
        subparser.add_argument("--output", type=Path, required=True)
        if name == "convert":
            subparser.set_defaults(handler=convert)
        else:
            subparser.add_argument("--input", type=Path, required=True)
            subparser.add_argument("--model", type=Path, required=True)
            subparser.add_argument("--previous-model", type=Path, required=True)
            subparser.add_argument("--grading6-predictions", type=Path, required=True)
            subparser.set_defaults(handler=score)
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    args.handler(args)


if __name__ == "__main__":
    main()
