#!/usr/bin/env python3
"""Snowball public archives and select a deterministic low-rated reviewed corpus."""

from __future__ import annotations

import argparse
import hashlib
import json
from dataclasses import dataclass
from pathlib import Path

from fetch import (
    ApiError,
    ArchiveClient,
    normalise_api_game,
    plies_from_pgn,
    read_jsonl_gz,
    write_json,
    write_jsonl_gz,
)

OWNER = "experiencepoint"
BANDS = (
    (100, 499, "100-499"),
    (500, 799, "500-799"),
    (800, 1099, "800-1099"),
    (1100, 1399, "1100-1399"),
    (1400, 1699, "1400-1699"),
    (1700, 1999, "1700-1999"),
    (2000, 2299, "2000-2299"),
)
BAND_NAMES = tuple(name for _, _, name in BANDS)


def rating_band(rating: int) -> str | None:
    for lower, upper, name in BANDS:
        if lower <= int(rating) <= upper:
            return name
    return None


@dataclass
class SelectionResult:
    selected: list[dict]
    bands: dict
    players: int
    excluded_owner_games: int
    eligible_games: int


def eligible(record: dict) -> bool:
    accuracies = record.get("accuracies")
    return bool(
        accuracies
        and accuracies.get("white") is not None
        and accuracies.get("black") is not None
        and record.get("rated") is True
        and record.get("time_class") in {"rapid", "blitz"}
        and record.get("rules", "chess") == "chess"
        and int(record.get("plies") or 0) >= 20
    )


def select_stratified(records: list[dict], target_per_band: int = 100,
                      per_player_cap: int = 3, seed: int = 20261126,
                      owner: str = OWNER) -> SelectionResult:
    unique = {}
    for record in records:
        unique.setdefault(str(record["game_id"]), record)
    owner = owner.lower()
    excluded_owner = sum(
        owner in {row["white"]["username"].lower(), row["black"]["username"].lower()}
        for row in unique.values()
    )
    candidates = [
        row for row in unique.values()
        if owner not in {row["white"]["username"].lower(), row["black"]["username"].lower()}
        and eligible(row)
        and (rating_band(row["white"]["rating"]) or rating_band(row["black"]["rating"]))
    ]
    candidates.sort(key=lambda row: hashlib.sha256(f"{seed}:{row['game_id']}".encode("ascii")).hexdigest())
    bands = {
        name: {"games": 0, "sides": {"white": 0, "black": 0, "total": 0}}
        for name in BAND_NAMES
    }
    player_counts: dict[str, int] = {}
    selected = []
    for row in candidates:
        side_bands = {side: rating_band(row[side]["rating"]) for side in ("white", "black")}
        needed = {name for name in set(side_bands.values()) if name and bands[name]["games"] < target_per_band}
        if not needed:
            continue
        usernames = [row[side]["username"].lower() for side in ("white", "black")]
        if any(player_counts.get(username, 0) >= per_player_cap for username in usernames):
            continue
        selected.append(row)
        for username in usernames:
            player_counts[username] = player_counts.get(username, 0) + 1
        for name in set(side_bands.values()):
            if not name:
                continue
            bands[name]["games"] += 1
            for side in ("white", "black"):
                if side_bands[side] == name:
                    bands[name]["sides"][side] += 1
                    bands[name]["sides"]["total"] += 1
        if all(row["games"] >= target_per_band for row in bands.values()):
            break
    selected.sort(key=lambda row: int(row["game_id"]))
    return SelectionResult(
        selected=selected,
        bands=bands,
        players=len(player_counts),
        excluded_owner_games=excluded_owner,
        eligible_games=len(candidates),
    )


def archive_games(payload: dict, envelope: dict) -> list[dict]:
    rows = []
    for raw in payload.get("games", []):
        try:
            rows.append(normalise_api_game(raw, envelope["source_url"], envelope["fetched_at"]))
        except (ValueError, TypeError, KeyError):
            continue
    return rows


def gather(data_root: Path, seed_month: str, target: int, cap: int, seed: int,
           max_archives: int, max_depth: int = 2) -> dict:
    year, month = (int(part) for part in seed_month.split("-"))
    client = ArchiveClient(data_root / "cache")
    payload, envelope = client.archive_detailed(OWNER, year, month)
    seed_rows = archive_games(payload, envelope)
    candidates: dict[str, dict] = {}
    owner_rows: dict[str, dict] = {}
    failures = []
    visited = {(OWNER, year, month)}
    queue = []

    def consider(row: dict) -> None:
        usernames = {row[side]["username"].lower() for side in ("white", "black")}
        if OWNER in usernames:
            if row.get("accuracies"):
                owner_rows[row["game_id"]] = row
        elif row.get("accuracies"):
            candidates[row["game_id"]] = row

    def queue_opponents(rows: list[dict], username: str, depth: int) -> None:
        if depth > max_depth:
            return
        for row in rows:
            sides = {row[side]["username"].lower(): side for side in ("white", "black")}
            if username not in sides:
                continue
            opponent_side = "black" if sides[username] == "white" else "white"
            opponent = row[opponent_side]
            name = opponent["username"].lower()
            if name == OWNER or not name:
                continue
            queue.append((depth, -int(opponent["rating"]), name, row["date"][:7], row["game_id"]))

    for row in seed_rows:
        consider(row)
    queue_opponents(seed_rows, OWNER, 1)
    processed = 1
    consecutive_failures = 0
    while queue and processed < max_archives:
        queue.sort()
        depth, _, username, opponent_month, source_game = queue.pop(0)
        if not opponent_month or len(opponent_month) != 7:
            continue
        opponent_year, opponent_month_number = (int(part) for part in opponent_month.split("-"))
        key = (username, opponent_year, opponent_month_number)
        if key in visited:
            continue
        visited.add(key)
        print(f"phase2 archive [{processed + 1}/{max_archives}] depth {depth} {username} {opponent_month}", flush=True)
        try:
            payload, envelope = client.archive_detailed(username, opponent_year, opponent_month_number)
        except (ApiError, OSError, ValueError) as error:
            failures.append({"username": username, "month": opponent_month,
                             "source_game": source_game, "error": str(error)})
            consecutive_failures += 1
            if consecutive_failures >= 5:
                failures.append({"stop": "five consecutive archive failures"})
                break
            continue
        consecutive_failures = 0
        processed += 1
        rows = archive_games(payload, envelope)
        for row in rows:
            consider(row)
        queue_opponents(rows, username, depth + 1)
        if processed % 10 == 0:
            current = select_stratified(list(candidates.values()), target, cap, seed)
            if all(row["games"] >= target for row in current.bands.values()):
                break
    selection = select_stratified(list(candidates.values()), target, cap, seed)
    selected_path = data_root / "phase2-selected.jsonl.gz"
    owner_path = data_root / "owner-reviewed.jsonl.gz"
    write_jsonl_gz(selected_path, selection.selected)
    write_jsonl_gz(owner_path, sorted(owner_rows.values(), key=lambda row: int(row["game_id"])))
    summary = {
        "seed": {"username": OWNER, "month": seed_month, "random_seed": seed},
        "procedure": "breadth-first snowball: owner opponents, then their opponents; same-month public archives; higher-rated opponents first within depth",
        "max_depth": max_depth,
        "max_archives": max_archives,
        "archives_processed": processed,
        "reviewed_candidate_games": len(candidates),
        "eligible_games": selection.eligible_games,
        "selected_games": len(selection.selected),
        "target_games_per_band": target,
        "per_player_cap": cap,
        "bands": selection.bands,
        "players": selection.players,
        "excluded_owner_games": selection.excluded_owner_games,
        "owner_reviewed_games_saved": len(owner_rows),
        "selected_path": str(selected_path),
        "owner_path": str(owner_path),
        "api_requests_made": client.requests_made,
        "cache_hits_this_run": client.cache_hits,
        "failures": failures,
    }
    write_json(data_root / "phase2-sample-summary.json", summary)
    print(json.dumps(summary, indent=2), flush=True)
    return summary


def write_import_pgns(selected_path: Path, import_dir: Path) -> int:
    rows = read_jsonl_gz(selected_path)
    import_dir.mkdir(parents=True, exist_ok=True)
    for row in rows:
        (import_dir / f"chesscom-{row['game_id']}.pgn").write_text(row["pgn"], encoding="utf-8")
    return len(rows)


def finalize_corpus(selected_path: Path, corpus_root: Path) -> dict:
    rows = read_jsonl_gz(selected_path)
    missing = []
    for row in rows:
        directory = corpus_root / f"chesscom-{row['game_id']}"
        if not (directory / "game.json").is_file():
            missing.append(row["game_id"])
            continue
        write_json(directory / "accuracy.json", {
            "white": row["accuracies"]["white"],
            "black": row["accuracies"]["black"],
            "source_url": row["source_url"],
            "fetched_at": row["fetched_at"],
        })
        # The generic importer emits empty labels and a duplicate PGN. This corpus has neither.
        for name in ("labels.json", "labels.txt", "source.pgn"):
            path = directory / name
            if path.exists():
                path.unlink()
    result = {"selected_games": len(rows), "imported_games": len(rows) - len(missing),
              "missing_game_ids": missing, "corpus_root": str(corpus_root)}
    write_json(corpus_root.parent / "phase2-corpus-summary.json", result)
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    sample = subparsers.add_parser("sample")
    sample.add_argument("--data-root", type=Path, required=True)
    sample.add_argument("--seed-month", default="2026-11")
    sample.add_argument("--target", type=int, default=100)
    sample.add_argument("--cap", type=int, default=3)
    sample.add_argument("--seed", type=int, default=20261126)
    sample.add_argument("--max-archives", type=int, default=500)
    sample.add_argument("--max-depth", type=int, default=2)
    sample.add_argument("--import-dir", type=Path)
    importer = subparsers.add_parser("write-import")
    importer.add_argument("--selected", type=Path, required=True)
    importer.add_argument("--import-dir", type=Path, required=True)
    finalizer = subparsers.add_parser("finalize")
    finalizer.add_argument("--selected", type=Path, required=True)
    finalizer.add_argument("--corpus", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "sample":
        gather(args.data_root, args.seed_month, args.target, args.cap, args.seed,
               args.max_archives, args.max_depth)
        if args.import_dir:
            count = write_import_pgns(args.data_root / "phase2-selected.jsonl.gz", args.import_dir)
            print(f"wrote {count} import PGNs to {args.import_dir}")
    elif args.command == "write-import":
        print(f"wrote {write_import_pgns(args.selected, args.import_dir)} import PGNs")
    else:
        print(json.dumps(finalize_corpus(args.selected, args.corpus), indent=2))


if __name__ == "__main__":
    main()
