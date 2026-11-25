"""The exact FNV-1a game partition used by the grading-6 evidence table."""

from __future__ import annotations

from collections.abc import Iterable, Mapping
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
