"""The exact FNV-1a game partition used by the grading-6 evidence table."""

from __future__ import annotations

import os
from collections.abc import Iterable, Mapping
from pathlib import Path
from typing import TypeVar

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK_64 = 0xFFFFFFFFFFFFFFFF

Row = TypeVar("Row", bound=Mapping[str, str])


def fnv1a_64(value: str) -> int:
    """Hash a game id without Python's randomised string hash."""

    result = FNV_OFFSET
    for byte in value.encode("utf-8"):
        result ^= byte
        result = (result * FNV_PRIME) & MASK_64
    return result


def is_held_out_game(game_id: str) -> bool:
    """Return whether a game belongs to the fixed 20% partition."""

    return fnv1a_64(game_id) % 5 == 0


def split_rows(rows: Iterable[Row]) -> tuple[list[Row], list[Row]]:
    """Split by game id, never by row, preserving input order."""

    train: list[Row] = []
    held_out: list[Row] = []
    for row in rows:
        destination = held_out if is_held_out_game(row["game_id"]) else train
        destination.append(row)
    return train, held_out


REPO_ROOT = Path(__file__).resolve().parents[3]


def portable_path(
    path: Path | str,
    *,
    repo_root: Path = REPO_ROOT,
    data_root: Path | str | None = None,
) -> str:
    """Return a path safe to commit in provenance: never an absolute, personal location.

    Paths inside the repository are written repo-relative, paths inside ``$OPENPLY_DATA`` as
    ``$OPENPLY_DATA/...`` (both with ``/`` separators), and anything else as its bare file name.
    The recorded SHA-256 beside a path, not the path, identifies the input.
    """

    resolved = Path(path).resolve()
    try:
        return resolved.relative_to(repo_root.resolve()).as_posix()
    except ValueError:
        pass
    data = data_root if data_root is not None else os.environ.get("OPENPLY_DATA")
    if data:
        try:
            return "$OPENPLY_DATA/" + resolved.relative_to(Path(data).resolve()).as_posix()
        except ValueError:
            pass
    return resolved.name
