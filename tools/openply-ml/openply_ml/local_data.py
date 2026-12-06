"""Read-only loading and deterministic partitioning of local Stockfish JSONL data."""

from __future__ import annotations

import hashlib
import json
from collections import Counter
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

from .data import portable_path, split_rows
from .features import PLAIN_CLASSES

CORPUS_SHA256 = "925055fbaef62532488f202df381b86c74c9019e6e21cedd3c2c483cc0883026"
SAMPLE_SHA256 = "47aec7914377c41889d1f9d573a6c9212459bccab0d9e01824d6cac3c44dbb41"
CORPUS_LABEL_COUNTS = {
    "best": 2349,
    "excellent": 1082,
    "good": 461,
    "inaccuracy": 379,
    "mistake": 512,
    "blunder": 189,
    "miss": 128,
    "great": 360,
    "brilliant": 180,
    "book": 180,
    "forced": 180,
}
SAMPLE_ROWS = 600
CORPUS_ROWS = 6000


def sha256(path: Path) -> str:
    """Return a file's SHA-256 without loading the whole corpus into memory."""

    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def read_local_jsonl(path: Path) -> list[dict[str, Any]]:
    """Read JSONL strictly: malformed rows are errors, never silently skipped."""

    records: list[dict[str, Any]] = []
    with path.open(encoding="utf-8") as source:
        for line_number, line in enumerate(source, start=1):
            if not line.strip():
                continue
            try:
                value = json.loads(line)
            except json.JSONDecodeError as error:
                raise ValueError(f"{path.name}:{line_number}: malformed JSON: {error.msg}") from error
            if not isinstance(value, dict):
                raise ValueError(f"{path.name}:{line_number}: expected a JSON object")
            records.append(value)
    return records


def validate_local_records(
    records: Sequence[Mapping[str, Any]],
    *,
    expected_rows: int | None = None,
    expected_labels: Mapping[str, int] | None = None,
) -> None:
    """Fail closed on incomplete dimensions or duplicate positions."""

    if expected_rows is not None and len(records) != expected_rows:
        raise ValueError(f"expected {expected_rows} rows, found {len(records)}")
    keys: set[tuple[str, int]] = set()
    required = {
        "game_id",
        "ply",
        "uci",
        "chesscom_class",
        "mover_elo",
        "time_class",
        "fen_before",
        "fen_after",
        "chesscom",
        "local_before",
        "local_after",
    }
    for index, record in enumerate(records):
        missing = required - record.keys()
        if missing:
            raise ValueError(f"row {index + 1} is missing fields: {sorted(missing)}")
        key = (str(record["game_id"]), int(record["ply"]))
        if key in keys:
            raise ValueError(f"duplicate game_id+ply: {key[0]}+{key[1]}")
        keys.add(key)
    if expected_labels is not None:
        actual = Counter(str(record["chesscom_class"]) for record in records)
        if dict(actual) != dict(expected_labels):
            raise ValueError(f"label counts differ: {dict(actual)} != {dict(expected_labels)}")


def load_local_data(
    corpus_path: Path,
    sample_path: Path | None = None,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    """Load the pinned corpus and optional diagnostic, returning all rows and provenance."""

    corpus_hash = sha256(corpus_path)
    if corpus_hash != CORPUS_SHA256:
        raise ValueError(f"local corpus SHA-256 mismatch: {corpus_hash}")
    corpus = read_local_jsonl(corpus_path)
    validate_local_records(
        corpus,
        expected_rows=CORPUS_ROWS,
        expected_labels=CORPUS_LABEL_COUNTS,
    )
    sources = [{"path": portable_path(corpus_path), "sha256": corpus_hash, "rows": len(corpus)}]
    records = list(corpus)
    if sample_path is not None:
        sample_hash = sha256(sample_path)
        if sample_hash != SAMPLE_SHA256:
            raise ValueError(f"local sample SHA-256 mismatch: {sample_hash}")
        sample = read_local_jsonl(sample_path)
        validate_local_records(sample, expected_rows=SAMPLE_ROWS)
        sources.append({"path": portable_path(sample_path), "sha256": sample_hash, "rows": len(sample)})
        records.extend(sample)
    validate_local_records(records, expected_rows=len(records))
    plain = [record for record in records if record["chesscom_class"] in PLAIN_CLASSES]
    provenance = {
        "sources": sources,
        "rows": len(records),
        "plain_rows": len(plain),
        "games": len({record["game_id"] for record in plain}),
        "plain_label_counts": dict(Counter(record["chesscom_class"] for record in plain)),
        "includes_diagnostic_sample": sample_path is not None,
    }
    return records, provenance


def split_local_rows(
    records: Sequence[Mapping[str, Any]],
) -> tuple[list[Mapping[str, Any]], list[Mapping[str, Any]]]:
    """Use the grading-6 FNV-1a game partition for every combined source."""

    train, held_out = split_rows(records)
    overlap = {row["game_id"] for row in train} & {row["game_id"] for row in held_out}
    if overlap:
        raise AssertionError("game-held-out partition overlap")
    return train, held_out
