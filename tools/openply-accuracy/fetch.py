#!/usr/bin/env python3
"""Fetch and cache chess.com Published-Data API archive responses.

Only official /pub/ endpoints are used. Network access is serial, rate limited,
and every successfully fetched monthly archive is cached as gzip JSON.
"""

from __future__ import annotations

import argparse
import csv
import gzip
import io
import json
import os
import re
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

API_ROOT = "https://api.chess.com/pub"
USER_AGENT = "OpenPly research (github.com/ExperiencesXP/OpenPly)"
MIN_REQUEST_INTERVAL = 1.0
MAX_ATTEMPTS = 5
GAME_ID_RE = re.compile(r"/game/(?:live|daily)/(\d+)(?:[/?#]|$)")
TAG_RE = re.compile(r'^\[([A-Za-z0-9_]+)\s+"((?:[^"\\]|\\.)*)"\]\s*$')


class ApiError(RuntimeError):
    """A public API request failed after its bounded retry policy."""


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


def atomic_write(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}.tmp-{os.getpid()}")
    with temporary.open("wb") as output:
        output.write(data)
        output.flush()
        os.fsync(output.fileno())
    os.replace(temporary, path)


def write_json(path: Path, value: object) -> None:
    raw = json.dumps(value, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
    atomic_write(path, raw.encode("utf-8"))


def write_jsonl_gz(path: Path, rows: list[dict]) -> None:
    buffer = io.StringIO()
    for row in rows:
        buffer.write(json.dumps(row, sort_keys=True, ensure_ascii=False, separators=(",", ":")))
        buffer.write("\n")
    atomic_write(path, gzip.compress(buffer.getvalue().encode("utf-8"), mtime=0))


def read_jsonl_gz(path: Path) -> list[dict]:
    with gzip.open(path, "rt", encoding="utf-8") as source:
        return [json.loads(line) for line in source if line.strip()]


def game_id_from_url(value: object) -> str | None:
    if not isinstance(value, str):
        return None
    raw = value.strip()
    if raw.startswith("chesscom:") and raw[9:].isdigit():
        return raw[9:]
    if raw.isdigit():
        return raw
    match = GAME_ID_RE.search(raw)
    return match.group(1) if match else None


def pgn_headers(pgn: str) -> dict[str, str]:
    headers = {}
    for line in pgn.splitlines():
        if not line.startswith("["):
            if line.strip():
                break
            continue
        match = TAG_RE.match(line)
        if match:
            headers[match.group(1)] = match.group(2).replace(r'\"', '"').replace(r"\\", "\\")
    return headers


def plies_from_pgn(pgn: str) -> int:
    """Count main-line SAN moves without implementing chess rules."""
    text = re.sub(r"(?m)^\s*\[[^\]\n]*\]\s*$", " ", pgn)
    text = re.sub(r"\{[^}]*\}", " ", text)
    text = re.sub(r";[^\n]*", " ", text)
    previous = None
    while previous != text:
        previous = text
        text = re.sub(r"\([^()]*\)", " ", text)
    text = re.sub(r"\$\d+", " ", text)
    tokens = []
    for token in text.split():
        if re.fullmatch(r"\d+\.(?:\.\.)?", token):
            continue
        token = re.sub(r"^\d+\.\.\.", "", token)
        if not token or token in {"1-0", "0-1", "1/2-1/2", "*"}:
            continue
        tokens.append(token)
    return len(tokens)


def iter_pgn_games(text: str):
    current: list[str] = []
    for line in text.splitlines(keepends=True):
        if line.startswith("[Event ") and current:
            yield "".join(current)
            current = []
        current.append(line)
    if current:
        yield "".join(current)


def normalise_api_game(game: dict, source_url: str = "", fetched_at: str = "") -> dict:
    pgn = game.get("pgn") or ""
    headers = pgn_headers(pgn)
    url = game.get("url") or headers.get("Link") or ""
    game_id = game_id_from_url(url)
    if not game_id:
        raise ValueError(f"archive game has no live/daily game id: {url!r}")
    date = headers.get("UTCDate", "").replace(".", "-")
    if not date and isinstance(game.get("end_time"), (int, float)):
        date = datetime.fromtimestamp(game["end_time"], timezone.utc).date().isoformat()
    accuracies = game.get("accuracies")
    if isinstance(accuracies, dict):
        accuracies = {"white": float(accuracies["white"]), "black": float(accuracies["black"])}
    else:
        accuracies = None
    return {
        "game_id": game_id,
        "url": url,
        "date": date,
        "time_control": game.get("time_control") or headers.get("TimeControl") or "",
        "time_class": game.get("time_class") or "",
        "rules": game.get("rules") or "chess",
        "rated": bool(game.get("rated")),
        "white": {
            "username": (game.get("white") or {}).get("username") or headers.get("White") or "",
            "rating": int((game.get("white") or {}).get("rating") or headers.get("WhiteElo") or 0),
            "result": (game.get("white") or {}).get("result") or "",
        },
        "black": {
            "username": (game.get("black") or {}).get("username") or headers.get("Black") or "",
            "rating": int((game.get("black") or {}).get("rating") or headers.get("BlackElo") or 0),
            "result": (game.get("black") or {}).get("result") or "",
        },
        "result": headers.get("Result") or "",
        "accuracies": accuracies,
        "pgn": pgn,
        "plies": plies_from_pgn(pgn),
        "source_url": source_url,
        "fetched_at": fetched_at,
    }


def backoff_seconds(attempt: int) -> int:
    if attempt < 0:
        raise ValueError("attempt must be non-negative")
    return min(32, 2 ** (attempt + 1))


class ArchiveClient:
    """Strictly serial, persistent, one-request-per-second API client."""

    def __init__(self, cache_root: Path, opener=None, sleeper=time.sleep, clock=time.monotonic,
                 stats_path: Path | None = None):
        self.cache_root = Path(cache_root)
        self.opener = opener or urllib.request.urlopen
        self.sleeper = sleeper
        self.clock = clock
        self.stats_path = stats_path or self.cache_root / "api-stats.json"
        self._lock = threading.Lock()
        self._last_request_started: float | None = None
        self.cache_hits = 0
        self.requests_made = 0
        if self.stats_path.is_file():
            with self.stats_path.open(encoding="utf-8") as source:
                self.requests_made = int(json.load(source).get("api_requests_made", 0))

    def _count_request(self) -> None:
        self.requests_made += 1
        write_json(self.stats_path, {"api_requests_made": self.requests_made})

    def _request_json(self, url: str) -> dict:
        with self._lock:
            for attempt in range(MAX_ATTEMPTS):
                if self._last_request_started is not None:
                    delay = MIN_REQUEST_INTERVAL - (self.clock() - self._last_request_started)
                    if delay > 0:
                        self.sleeper(delay)
                self._last_request_started = self.clock()
                self._count_request()
                request = urllib.request.Request(
                    url,
                    headers={"User-Agent": USER_AGENT, "Accept": "application/json"},
                    method="GET",
                )
                try:
                    with self.opener(request, timeout=45) as response:
                        return json.loads(response.read().decode("utf-8"))
                except urllib.error.HTTPError as error:
                    retryable = error.code == 429 or 500 <= error.code < 600
                    if not retryable or attempt == MAX_ATTEMPTS - 1:
                        raise ApiError(f"GET {url} failed with HTTP {error.code} after {attempt + 1} attempt(s)") from error
                    retry_after = error.headers.get("Retry-After")
                    try:
                        delay = max(float(backoff_seconds(attempt)), float(retry_after or 0))
                    except ValueError:
                        delay = float(backoff_seconds(attempt))
                    self.sleeper(delay)
                except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as error:
                    if attempt == MAX_ATTEMPTS - 1:
                        raise ApiError(f"GET {url} failed after {attempt + 1} attempt(s): {error}") from error
                    self.sleeper(backoff_seconds(attempt))
        raise AssertionError("unreachable")

    def archive_detailed(self, username: str, year: int, month: int) -> tuple[dict, dict]:
        username = username.strip().lower()
        if not username or not re.fullmatch(r"[a-z0-9_-]+", username):
            raise ValueError(f"invalid chess.com username {username!r}")
        if not 1 <= month <= 12:
            raise ValueError("month must be in 1..12")
        quoted = urllib.parse.quote(username, safe="")
        url = f"{API_ROOT}/player/{quoted}/games/{year:04d}/{month:02d}"
        path = self.cache_root / "archives" / username / f"{year:04d}" / f"{month:02d}.json.gz"
        if path.is_file():
            self.cache_hits += 1
            with gzip.open(path, "rt", encoding="utf-8") as source:
                envelope = json.load(source)
            return envelope["payload"], envelope
        payload = self._request_json(url)
        envelope = {"source_url": url, "fetched_at": utc_now(), "payload": payload}
        raw = json.dumps(envelope, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        atomic_write(path, gzip.compress(raw, mtime=0))
        return payload, envelope

    def archive(self, username: str, year: int, month: int) -> dict:
        return self.archive_detailed(username, year, month)[0]


def load_phase1_targets(csv_path: Path, pgn_path: Path) -> tuple[dict[str, dict], list[str]]:
    targets: dict[str, dict] = {}
    with gzip.open(csv_path, "rt", encoding="utf-8", newline="") as source:
        for row in csv.DictReader(source):
            game_id = row["game_id"]
            targets.setdefault(game_id, {"game_id": game_id, "white": row["white"], "black": row["black"]})
    missing = set(targets)
    with pgn_path.open(encoding="utf-8") as source:
        for raw_pgn in iter_pgn_games(source.read()):
            headers = pgn_headers(raw_pgn)
            game_id = game_id_from_url(headers.get("Link", ""))
            if game_id not in targets:
                continue
            date = headers.get("UTCDate", "")
            if not re.fullmatch(r"\d{4}\.\d{2}\.\d{2}", date):
                continue
            targets[game_id]["month"] = date[:7].replace(".", "-")
            missing.discard(game_id)
    return targets, sorted(missing)


def choose_archives(targets: dict[str, dict]) -> dict[str, tuple[str, str]]:
    coverage: dict[tuple[str, str], set[str]] = defaultdict(set)
    for game_id, target in targets.items():
        month = target.get("month")
        if not month:
            continue
        for side in ("white", "black"):
            username = target[side].lower()
            if username:
                coverage[(username, month)].add(game_id)
    remaining = {game_id for game_id, target in targets.items() if target.get("month")}
    assignment = {}
    while remaining:
        key, covered = max(
            ((key, games & remaining) for key, games in coverage.items()),
            key=lambda item: (len(item[1]), item[0]),
        )
        if not covered:
            raise RuntimeError("archive set-cover made no progress")
        for game_id in sorted(covered):
            assignment[game_id] = key
        remaining -= covered
    return assignment


def run_phase1(csv_path: Path, pgn_path: Path, data_root: Path) -> dict:
    data_root.mkdir(parents=True, exist_ok=True)
    targets, missing_pgn = load_phase1_targets(csv_path, pgn_path)
    assignments = choose_archives(targets)
    by_archive: dict[tuple[str, str], set[str]] = defaultdict(set)
    for game_id, key in assignments.items():
        by_archive[key].add(game_id)
    client = ArchiveClient(data_root / "cache")
    records = []
    missing_api = set(assignments)
    failures = []
    for index, (key, wanted) in enumerate(sorted(by_archive.items()), 1):
        username, month = key
        year, month_number = (int(part) for part in month.split("-"))
        print(f"phase1 archive [{index}/{len(by_archive)}] {username} {month}: {len(wanted)} target games", flush=True)
        try:
            payload, envelope = client.archive_detailed(username, year, month_number)
        except (ApiError, OSError, ValueError) as error:
            failures.append({"username": username, "month": month, "error": str(error)})
            continue
        for raw_game in payload.get("games", []):
            game_id = game_id_from_url(raw_game.get("url", ""))
            if game_id not in wanted:
                continue
            try:
                record = normalise_api_game(raw_game, envelope["source_url"], envelope["fetched_at"])
            except (ValueError, TypeError, KeyError) as error:
                failures.append({"game_id": game_id, "error": str(error)})
                continue
            records.append(record)
            missing_api.discard(game_id)
    # A monthly archive can occasionally omit a game present in the source PGN.
    # Try the other player's archive before declaring the accuracy unavailable.
    fallback_archives: dict[tuple[str, str], set[str]] = defaultdict(set)
    attempted = set(by_archive)
    for game_id in sorted(missing_api, key=int):
        target = targets[game_id]
        for side in ("white", "black"):
            key = (target[side].lower(), target["month"])
            if key not in attempted:
                fallback_archives[key].add(game_id)
    for index, (key, wanted) in enumerate(sorted(fallback_archives.items()), 1):
        username, month = key
        attempted.add(key)
        year, month_number = (int(part) for part in month.split("-"))
        print(f"phase1 fallback [{index}/{len(fallback_archives)}] {username} {month}: {len(wanted)} target games", flush=True)
        try:
            payload, envelope = client.archive_detailed(username, year, month_number)
        except (ApiError, OSError, ValueError) as error:
            failures.append({"username": username, "month": month, "error": str(error)})
            continue
        for raw_game in payload.get("games", []):
            game_id = game_id_from_url(raw_game.get("url", ""))
            if game_id not in wanted or game_id not in missing_api:
                continue
            try:
                record = normalise_api_game(raw_game, envelope["source_url"], envelope["fetched_at"])
            except (ValueError, TypeError, KeyError) as error:
                failures.append({"game_id": game_id, "error": str(error)})
                continue
            records.append(record)
            missing_api.discard(game_id)
    records.sort(key=lambda row: int(row["game_id"]))
    write_jsonl_gz(data_root / "phase1-accuracies.jsonl.gz", records)
    with_accuracy = [row for row in records if row["accuracies"] is not None]
    coverage = {
        "labelled_games": len(targets),
        "games_with_pgn_month": len(targets) - len(missing_pgn),
        "archives_selected": len(attempted),
        "primary_archives_selected": len(by_archive),
        "fallback_archives_selected": len(fallback_archives),
        "api_games_matched": len(records),
        "games_with_accuracies": len(with_accuracy),
        "coverage_percent": round(100 * len(with_accuracy) / len(targets), 3) if targets else 0.0,
        "missing_pgn_game_ids": missing_pgn,
        "missing_api_game_ids": sorted(missing_api, key=int),
        "failures": failures,
        "api_requests_made": client.requests_made,
        "cache_hits_this_run": client.cache_hits,
        "archive_selection": "greedy maximum-uncovered-games player-month set cover; lexical tie break",
    }
    write_json(data_root / "phase1-coverage.json", coverage)
    print(json.dumps({key: value for key, value in coverage.items() if not key.endswith("ids")}, indent=2), flush=True)
    return coverage


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", type=Path, required=True, help="moves-with-context.csv.gz")
    parser.add_argument("--pgn", type=Path, required=True, help="multi-game PGN with UTCDate and Link tags")
    parser.add_argument("--data-root", type=Path, required=True)
    args = parser.parse_args()
    run_phase1(args.csv, args.pgn, args.data_root)


if __name__ == "__main__":
    main()
