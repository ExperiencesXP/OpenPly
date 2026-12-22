#!/usr/bin/env python3
"""Resumable local Stockfish measurements for chess.com-labelled positions.

Only Python's standard library is used. Scores emitted by Stockfish are from the
side-to-move point of view; :func:`score_in_white_pov` is the single conversion
boundary used before scores are persisted or analysed.
"""

from __future__ import annotations

from collections import Counter, deque
from dataclasses import dataclass
from datetime import datetime, timezone
import argparse
import csv
import gzip
import hashlib
import json
import math
import os
from pathlib import Path
import queue
import statistics
import subprocess
import threading
import time
from typing import Any, Iterable


LABEL_QUOTAS = {
    "great": 96,
    "brilliant": 60,
    "best": 120,
    "excellent": 55,
    "good": 45,
    "inaccuracy": 35,
    "mistake": 45,
    "blunder": 35,
    "miss": 35,
    "book": 35,
    "forced": 39,
}
SAMPLE_TARGET = 600
SELECTION_RULE = (
    "Seed 20261125 by default. Include every row with mover_elo < 1500. Fill Great to 96 "
    "and Brilliant to 60 by seeded round-robin across time_class x rating_bucket x "
    "tactical/quiet strata. Greedily match every selected Great to a distinct, not already "
    "selected Best control by minimum absolute chess.com mover-eval difference (mate mapped "
    "to +/-7000 cp for matching only), hardest-to-match Great first and seeded hash tie-breaks. "
    "Fill Best to 120 and each remaining label to its fixed quota with the same stratified "
    "round-robin, then top up to 600 across label x time x rating x tactical strata if needed. "
    "Emit in seeded hash order so an interrupted run remains representative. Selection is deterministic "
    "for identical input rows and seed; labels are deliberately not sampled in corpus "
    "proportion, and Great/Brilliant positions are enriched."
)
PLAIN_LABELS = ("best", "excellent", "good", "inaccuracy", "mistake", "blunder", "miss")
TRAINING_SPECIAL_QUOTAS = {"great": 360, "brilliant": 180, "book": 180, "forced": 180}
TRAINING_TARGET = 6000
TRAINING_PLAIN_TARGET = 5100
TRAINING_SEED = 20261126
TRAINING_SELECTION_RULE = (
    "Seed 20261126 by default. Exclude every game_id+ply in the completed 600-row diagnostic. "
    "Include every otherwise eligible row with mover_elo < 1500 so the diagnostic and training "
    "profiles jointly preserve all low-rating rows. Reserve 360 Great, 180 Brilliant, 180 Book "
    "and 180 Forced rows. Allocate the remaining 5100 rows across Best, Excellent, Good, "
    "Inaccuracy, Mistake, Blunder and Miss in proportion to their eligible corpus counts using "
    "largest-remainder rounding. Fill each label by seeded round-robin over time_class x "
    "rating_bucket x tactical/quiet strata, then top up across label x time x rating x tactical "
    "strata if a source label is short. Emit in seeded hash order. Selection is deterministic "
    "for identical input rows, exclusions and seed; plain classes hold 85% of requested quotas "
    "and the sidecar stores full-corpus and eligible-corpus raking marginals."
)


@dataclass(frozen=True)
class Score:
    """A UCI score in the point of view documented by its context."""

    cp: int | None = None
    mate: int | None = None

    def __post_init__(self) -> None:
        if (self.cp is None) == (self.mate is None):
            raise ValueError("exactly one of cp and mate is required")


@dataclass(frozen=True)
class InfoLine:
    """The fields needed from one Stockfish ``info`` response."""

    depth: int
    multipv: int
    score: Score
    uci: str
    pv: list[str]
    nodes: int | None
    time_ms: int | None
    bound: str | None


def _integer_after(tokens: list[str], name: str, default: int | None = None) -> int | None:
    try:
        return int(tokens[tokens.index(name) + 1])
    except (ValueError, IndexError):
        return default


def parse_info(line: str) -> InfoLine | None:
    """Parse a scored UCI info line, returning ``None`` for other engine output."""

    tokens = line.split()
    if len(tokens) < 2 or tokens[0] != "info" or "score" not in tokens or "pv" not in tokens:
        return None
    depth = _integer_after(tokens, "depth")
    if depth is None:
        return None
    try:
        score_index = tokens.index("score")
        score_kind = tokens[score_index + 1]
        score_value = int(tokens[score_index + 2])
        pv_index = tokens.index("pv")
        pv = list(tokens[pv_index + 1 :])
    except (ValueError, IndexError):
        return None
    if score_kind not in {"cp", "mate"} or not pv:
        return None
    score = Score(cp=score_value) if score_kind == "cp" else Score(mate=score_value)
    bound = next((token for token in ("lowerbound", "upperbound") if token in tokens), None)
    return InfoLine(
        depth=depth,
        multipv=_integer_after(tokens, "multipv", 1) or 1,
        score=score,
        uci=pv[0],
        pv=pv,
        nodes=_integer_after(tokens, "nodes"),
        time_ms=_integer_after(tokens, "time"),
        bound=bound,
    )


def latest_lines(infos: Iterable[InfoLine]) -> list[InfoLine]:
    """Keep the deepest (then most recent) scored PV for each MultiPV rank."""

    deepest: dict[int, InfoLine] = {}
    for info in infos:
        previous = deepest.get(info.multipv)
        if previous is None or info.depth >= previous.depth:
            deepest[info.multipv] = info
    return [deepest[rank] for rank in sorted(deepest)]


def score_in_white_pov(score: Score, fen: str) -> Score:
    """Convert a side-to-move UCI score to White POV using the FEN active colour."""

    fields = fen.split()
    if len(fields) < 2 or fields[1] not in {"w", "b"}:
        raise ValueError("FEN has no valid active-colour field")
    sign = 1 if fields[1] == "w" else -1
    if score.cp is not None:
        return Score(cp=sign * score.cp)
    if score.mate is None:  # Narrowed by Score's invariant; keeps type checkers explicit.
        raise AssertionError("score lost its mate value")
    return Score(mate=sign * score.mate)


def row_key(row: dict[str, str]) -> tuple[str, str]:
    return row["game_id"], row["ply"]


def rating_bucket(row: dict[str, str]) -> str:
    rating = int(row["mover_elo"])
    if rating < 1500:
        return "<1500"
    if rating < 1800:
        return "1500-1799"
    if rating < 2100:
        return "1800-2099"
    if rating < 2400:
        return "2100-2399"
    if rating < 2700:
        return "2400-2699"
    return "2700+"


def is_tactical(row: dict[str, str]) -> bool:
    return row.get("is_capture") == "1" or row.get("is_check") == "1"


def stable_order_key(seed: int, namespace: str, row: dict[str, str]) -> str:
    game_id, ply = row_key(row)
    return hashlib.sha256(f"{seed}:{namespace}:{game_id}:{ply}".encode()).hexdigest()


def mover_eval_cp(row: dict[str, str]) -> int:
    """Return chess.com's played-move eval in mover POV, mapping mate for matching only."""

    sign = 1 if row["fen_before"].split()[1] == "w" else -1
    if row.get("eval_cp_white"):
        return sign * int(row["eval_cp_white"])
    if row.get("mate_white"):
        mate_white = int(row["mate_white"])
        return sign * (7000 if mate_white > 0 else -7000)
    raise ValueError(f"row {row_key(row)} has neither chess.com cp nor mate eval")


def _selection_stratum(row: dict[str, str], include_label: bool = False) -> tuple[str, ...]:
    fields = (row["time_class"], rating_bucket(row), "tactical" if is_tactical(row) else "quiet")
    return (row["chesscom_class"], *fields) if include_label else fields


def _fill_stratified(
    selected: dict[tuple[str, str], dict[str, str]],
    candidates: list[dict[str, str]],
    target: int,
    seed: int,
    namespace: str,
    role: str,
    label: str | None = None,
    include_label_in_strata: bool = False,
) -> None:
    needed = target - len(selected) if label is None else target - sum(
        row["chesscom_class"] == label for row in selected.values()
    )
    if needed <= 0:
        return
    groups: dict[tuple[str, ...], deque[dict[str, str]]] = {}
    for row in candidates:
        key = row_key(row)
        if key in selected or (label is not None and row["chesscom_class"] != label):
            continue
        groups.setdefault(_selection_stratum(row, include_label_in_strata), deque()).append(row)
    for stratum, group in groups.items():
        groups[stratum] = deque(sorted(group, key=lambda row: stable_order_key(seed, namespace, row)))
    while needed and any(groups.values()):
        for stratum in sorted(groups):
            group = groups[stratum]
            if not group:
                continue
            source = group.popleft()
            selected_row = dict(source)
            selected_row["_sample_role"] = role
            selected[row_key(source)] = selected_row
            needed -= 1
            if needed == 0:
                return


def select_sample(rows: list[dict[str, str]], seed: int = 20261125) -> list[dict[str, str]]:
    """Select the deterministic, enriched 600-row sample described by SELECTION_RULE."""

    if len({row_key(row) for row in rows}) != len(rows):
        raise ValueError("game_id+ply must be unique in the source corpus")
    selected: dict[tuple[str, str], dict[str, str]] = {}
    for source in rows:
        if int(source["mover_elo"]) < 1500:
            row = dict(source)
            row["_sample_role"] = "low_rating"
            selected[row_key(source)] = row

    _fill_stratified(
        selected, rows, LABEL_QUOTAS["great"], seed, "great", "great_stratified", "great"
    )
    _fill_stratified(
        selected,
        rows,
        LABEL_QUOTAS["brilliant"],
        seed,
        "brilliant",
        "brilliant_stratified",
        "brilliant",
    )

    control_candidates = [
        (row, mover_eval_cp(row), stable_order_key(seed, "match-control", row))
        for row in rows
        if row["chesscom_class"] == "best" and row_key(row) not in selected
    ]
    great_rows = sorted(
        (row for row in selected.values() if row["chesscom_class"] == "great"),
        key=lambda row: (
            -min(abs(candidate[1] - mover_eval_cp(row)) for candidate in control_candidates),
            stable_order_key(seed, "match-great", row),
        ),
    )
    available_controls = control_candidates.copy()
    for great in great_rows:
        if not available_controls:
            raise ValueError("not enough distinct Best rows for Great controls")
        great_eval = mover_eval_cp(great)
        control, _, _ = min(
            available_controls, key=lambda candidate: (abs(candidate[1] - great_eval), candidate[2])
        )
        selected_control = dict(control)
        selected_control["_sample_role"] = "great_control"
        selected_control["_matched_great_key"] = ":".join(row_key(great))
        selected[row_key(control)] = selected_control
        available_controls = [item for item in available_controls if row_key(item[0]) != row_key(control)]

    for label, target in LABEL_QUOTAS.items():
        if label in {"great", "brilliant"}:
            continue
        _fill_stratified(selected, rows, target, seed, f"fill-{label}", f"{label}_stratified", label)
    _fill_stratified(
        selected,
        rows,
        min(SAMPLE_TARGET, len(rows)),
        seed,
        "top-up",
        "top_up",
        include_label_in_strata=True,
    )
    return sorted(selected.values(), key=lambda row: stable_order_key(seed, "output", row))


def training_label_quotas(rows: list[dict[str, str]]) -> dict[str, int]:
    """Allocate training quotas from the eligible corpus's plain-label marginals."""

    counts = Counter(row["chesscom_class"] for row in rows if row["chesscom_class"] in PLAIN_LABELS)
    total = sum(counts.values())
    if total == 0:
        raise ValueError("training selection needs at least one eligible plain-class row")
    exact = {label: counts[label] * TRAINING_PLAIN_TARGET / total for label in PLAIN_LABELS}
    quotas = {label: math.floor(exact[label]) for label in PLAIN_LABELS}
    remainder = TRAINING_PLAIN_TARGET - sum(quotas.values())
    by_fraction = sorted(PLAIN_LABELS, key=lambda label: (-(exact[label] - quotas[label]), label))
    for label in by_fraction[:remainder]:
        quotas[label] += 1
    quotas.update(TRAINING_SPECIAL_QUOTAS)
    return quotas


def select_training_sample(
    rows: list[dict[str, str]],
    excluded_keys: set[tuple[str, str]],
    seed: int = TRAINING_SEED,
) -> list[dict[str, str]]:
    """Select the deterministic 6000-row corpus-aware training profile."""

    if len({row_key(row) for row in rows}) != len(rows):
        raise ValueError("game_id+ply must be unique in the source corpus")
    eligible = [row for row in rows if row_key(row) not in excluded_keys]
    if len(eligible) < TRAINING_TARGET:
        raise ValueError(
            f"training profile needs {TRAINING_TARGET} eligible rows, found {len(eligible)}"
        )
    quotas = training_label_quotas(eligible)
    selected: dict[tuple[str, str], dict[str, str]] = {}
    for source in eligible:
        if int(source["mover_elo"]) < 1500:
            row = dict(source)
            row["_sample_role"] = "low_rating"
            selected[row_key(source)] = row
    for label, target in quotas.items():
        _fill_stratified(
            selected,
            eligible,
            target,
            seed,
            f"training-fill-{label}",
            f"training_{label}_stratified",
            label,
        )
    _fill_stratified(
        selected,
        eligible,
        TRAINING_TARGET,
        seed,
        "training-top-up",
        "training_top_up",
        include_label_in_strata=True,
    )
    return sorted(selected.values(), key=lambda row: stable_order_key(seed, "training-output", row))


def selection_counts(rows: list[dict[str, str]]) -> dict[str, dict[str, int]]:
    """Small, serialisable selection audit for the run summary."""

    return {
        "labels": dict(sorted(Counter(row["chesscom_class"] for row in rows).items())),
        "time_classes": dict(sorted(Counter(row["time_class"] for row in rows).items())),
        "rating_buckets": dict(sorted(Counter(rating_bucket(row) for row in rows).items())),
        "tactical": dict(
            sorted(Counter("tactical" if is_tactical(row) else "quiet" for row in rows).items())
        ),
        "roles": dict(sorted(Counter(row["_sample_role"] for row in rows).items())),
    }


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat()


def info_to_dict(info: InfoLine, fen: str) -> dict[str, Any]:
    """Serialise one PV with its score converted from side-to-move to White POV."""

    white = score_in_white_pov(info.score, fen)
    return {
        "depth": info.depth,
        "multipv": info.multipv,
        "uci": info.uci,
        "cp_white": white.cp,
        "mate_white": white.mate,
        "pv": info.pv,
        "nodes": info.nodes,
        "time_ms": info.time_ms,
        "bound": info.bound,
    }


def append_jsonl_record(path: Path, record: dict[str, Any]) -> None:
    """Append and durably flush exactly one completed result."""

    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8", newline="\n") as handle:
        handle.write(json.dumps(record, ensure_ascii=False, separators=(",", ":")) + "\n")
        handle.flush()
        os.fsync(handle.fileno())


def load_completed_keys(path: Path) -> set[tuple[str, str]]:
    """Load resumable keys; malformed or partial lines fail closed instead of duplicating rows."""

    if not path.exists():
        return set()
    completed: set[tuple[str, str]] = set()
    with path.open(encoding="utf-8") as handle:
        for line_number, line in enumerate(handle, 1):
            if not line.strip():
                continue
            try:
                record = json.loads(line)
                key = (str(record["game_id"]), str(record["ply"]))
            except (json.JSONDecodeError, KeyError, TypeError) as error:
                raise ValueError(f"invalid JSONL record at {path}:{line_number}") from error
            if key in completed:
                raise ValueError(f"duplicate game_id+ply {key} in {path}")
            completed.add(key)
    return completed


def write_json_atomic(path: Path, value: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    with temporary.open("w", encoding="utf-8", newline="\n") as handle:
        json.dump(value, handle, ensure_ascii=False, indent=2, sort_keys=True)
        handle.write("\n")
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(temporary, path)


def summary_path_for(output: Path) -> Path:
    return output.with_name(output.stem + "-summary.json")


@dataclass(frozen=True)
class SearchResult:
    lines: list[InfoLine]
    bestmove: str
    elapsed_ms: int
    terminal: bool = False
    terminal_reason: str | None = None


def search_result_from_output(output: list[str], elapsed_ms: int) -> SearchResult:
    """Build a result even when a terminal position has no scored PV."""

    bestmove_line = next(line for line in reversed(output) if line.startswith("bestmove "))
    bestmove_fields = bestmove_line.split()
    bestmove = bestmove_fields[1] if len(bestmove_fields) > 1 else "0000"
    infos = [parsed for line in output if (parsed := parse_info(line)) is not None]
    lines = latest_lines(infos)
    terminal = not lines
    return SearchResult(
        lines=lines,
        bestmove=bestmove,
        elapsed_ms=elapsed_ms,
        terminal=terminal,
        terminal_reason="no_scored_pv" if terminal else None,
    )


MAX_ENGINE_RESTARTS = 3


class StockfishDiedError(RuntimeError):
    """Stockfish exited or closed a UCI stream unexpectedly."""


class Stockfish:
    """One persistent UCI engine with a queued reader and bounded waits."""

    def __init__(self, path: Path, threads: int, hash_mb: int, timeout_seconds: float) -> None:
        if threads not in {1, 2}:
            raise ValueError("Stockfish threads must be 1 or 2")
        if hash_mb not in {16, 256, 384, 512}:
            raise ValueError("Stockfish hash must be 16, 256, 384, or 512 MiB")
        self.timeout_seconds = timeout_seconds
        self._lines: queue.Queue[str | None] = queue.Queue()
        self._process = subprocess.Popen(
            [str(path)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self._reader = threading.Thread(target=self._read_stdout, daemon=True)
        self._reader.start()
        self._send("uci")
        identity = self._read_through("uciok")
        self.name = next(
            (line.removeprefix("id name ").strip() for line in identity if line.startswith("id name ")),
            "Stockfish (unnamed)",
        )
        self._send(f"setoption name Threads value {threads}")
        self._send(f"setoption name Hash value {hash_mb}")
        self._send("isready")
        self._read_through("readyok")

    @property
    def pid(self) -> int:
        return self._process.pid

    def _read_stdout(self) -> None:
        assert self._process.stdout is not None
        for line in self._process.stdout:
            self._lines.put(line.rstrip("\r\n"))
        self._lines.put(None)

    def _send(self, command: str) -> None:
        return_code = self._process.poll()
        if return_code is not None:
            raise StockfishDiedError(f"Stockfish exited with code {return_code}")
        assert self._process.stdin is not None
        try:
            self._process.stdin.write(command + "\n")
            self._process.stdin.flush()
        except (OSError, ValueError) as error:
            return_code = self._process.poll()
            raise StockfishDiedError(
                f"Stockfish stdin closed (return code: {return_code})"
            ) from error

    def _read_through(self, prefix: str) -> list[str]:
        deadline = time.monotonic() + self.timeout_seconds
        output: list[str] = []
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError(f"timed out waiting for Stockfish {prefix}")
            try:
                line = self._lines.get(timeout=remaining)
            except queue.Empty as error:
                raise TimeoutError(f"timed out waiting for Stockfish {prefix}") from error
            if line is None:
                return_code = self._process.poll()
                raise StockfishDiedError(
                    f"Stockfish stdout closed (return code: {return_code})"
                )
            output.append(line)
            if line.startswith(prefix):
                return output

    def prepare(self, fen: str, moves: list[str], multipv: int, show_board: bool = False) -> str | None:
        """Start a new game and optionally return Stockfish's own FEN after the moves."""

        self._send("ucinewgame")
        self._send(f"setoption name MultiPV value {multipv}")
        suffix = " moves " + " ".join(moves) if moves else ""
        self._send(f"position fen {fen}{suffix}")
        if show_board:
            self._send("d")
        self._send("isready")
        output = self._read_through("readyok")
        if not show_board:
            return None
        fen_after = next((line.removeprefix("Fen: ").strip() for line in output if line.startswith("Fen: ")), None)
        if fen_after is None:
            raise RuntimeError("Stockfish d command did not report a FEN")
        return fen_after

    def search(self, depth: int) -> SearchResult:
        started = time.perf_counter()
        self._send(f"go depth {depth}")
        output = self._read_through("bestmove ")
        elapsed_ms = round((time.perf_counter() - started) * 1000)
        return search_result_from_output(output, elapsed_ms)

    def close(self) -> None:
        """Best-effort cleanup that cannot replace an active analysis exception."""

        if self._process.poll() is None:
            try:
                self._send("quit")
            except (OSError, RuntimeError, ValueError):
                pass
            try:
                self._process.wait(timeout=10)
            except (OSError, subprocess.TimeoutExpired):
                try:
                    self._process.terminate()
                except OSError:
                    pass
                try:
                    self._process.wait(timeout=5)
                except (OSError, subprocess.TimeoutExpired):
                    try:
                        self._process.kill()
                    except OSError:
                        pass
                    try:
                        self._process.wait(timeout=5)
                    except (OSError, subprocess.TimeoutExpired):
                        pass
        for stream in (self._process.stdin, self._process.stdout):
            if stream is not None:
                try:
                    stream.close()
                except (OSError, ValueError):
                    pass
        try:
            self._reader.join(timeout=5)
        except RuntimeError:
            pass

    def __enter__(self) -> Stockfish:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()


def search_to_json(result: SearchResult, fen: str, depth: int, multipv: int) -> dict[str, Any]:
    lines = [info_to_dict(info, fen) for info in result.lines]
    search: dict[str, Any] = {
        "status": "terminal" if result.terminal else "ok",
        "terminal": result.terminal,
        "terminal_reason": result.terminal_reason,
        "depth": depth,
        "multipv": multipv,
        "bestmove": result.bestmove,
        "elapsed_ms": result.elapsed_ms,
        "lines": lines,
    }
    for index, name in enumerate(("best", "second", "third")):
        line = lines[index] if index < len(lines) else None
        search[f"{name}_uci"] = line["uci"] if line else None
        search[f"{name}_cp_white"] = line["cp_white"] if line else None
        search[f"{name}_mate_white"] = line["mate_white"] if line else None
    return search


def normalise_played_uci(row: dict[str, str]) -> str:
    """Restore the promotion suffix omitted by the joined dataset's four-char UCI."""

    uci = row["uci"]
    san = row.get("san", "")
    if len(uci) != 4 or "=" not in san:
        return uci
    san_move, promotion = san.rsplit("=", 1)
    if (
        not promotion
        or promotion[0] not in "QRBN"
        or len(san_move) < 2
        or uci[2:4] != san_move[-2:]
    ):
        raise ValueError(f"played UCI {uci} is inconsistent with SAN {san}")
    return uci + promotion[0].lower()


def analyse_row(engine: Stockfish, row: dict[str, str], depth: int) -> dict[str, Any]:
    played_uci = normalise_played_uci(row)
    started = time.perf_counter()
    engine.prepare(row["fen_before"], [], 3)
    before_result = engine.search(depth)
    before = search_to_json(before_result, row["fen_before"], depth, 3)
    before["played_move"] = next(
        (line for line in before["lines"] if line["uci"] == played_uci), None
    )

    fen_after: str | None = None
    after_skipped_reason: str | None = None
    if before_result.terminal:
        after_skipped_reason = "before_position_terminal"
        after = {
            "status": "not_searched",
            "reason": after_skipped_reason,
            "terminal": None,
            "terminal_reason": None,
            "depth": depth,
            "multipv": 1,
            "bestmove": None,
            "elapsed_ms": 0,
            "lines": [],
        }
        for name in ("best", "second", "third"):
            after[f"{name}_uci"] = None
            after[f"{name}_cp_white"] = None
            after[f"{name}_mate_white"] = None
    else:
        fen_after = engine.prepare(row["fen_before"], [played_uci], 1, show_board=True)
        assert fen_after is not None
        after_result = engine.search(depth)
        after = search_to_json(after_result, fen_after, depth, 1)
    return {
        "schema_version": 1,
        "game_id": row["game_id"],
        "ply": int(row["ply"]),
        "uci": played_uci,
        "dataset_uci": row["uci"],
        "sample_role": row["_sample_role"],
        "matched_great_key": row.get("_matched_great_key"),
        "chesscom_class": row["chesscom_class"],
        "mover_elo": int(row["mover_elo"]),
        "time_class": row["time_class"],
        "fen_before": row["fen_before"],
        "fen_after": fen_after,
        "after_skipped_reason": after_skipped_reason,
        "chesscom": {key: value for key, value in row.items() if not key.startswith("_")},
        "local_before": before,
        "local_after": after,
        "elapsed_ms": round((time.perf_counter() - started) * 1000),
        "completed_utc": utc_now(),
    }


def load_source(path: Path) -> list[dict[str, str]]:
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", newline="", encoding="utf-8") as handle:
        return list(csv.DictReader(handle))


def source_counts(rows: list[dict[str, str]]) -> dict[str, dict[str, int]]:
    return {
        "labels": dict(sorted(Counter(row["chesscom_class"] for row in rows).items())),
        "time_classes": dict(sorted(Counter(row["time_class"] for row in rows).items())),
        "rating_buckets": dict(sorted(Counter(rating_bucket(row) for row in rows).items())),
        "tactical": dict(
            sorted(Counter("tactical" if is_tactical(row) else "quiet" for row in rows).items())
        ),
    }


def run_evaluation(args: argparse.Namespace) -> None:
    output = Path(args.output)
    summary_path = summary_path_for(output)
    profile = args.profile
    exclusion_path = Path(args.exclude) if args.exclude else None
    if profile == "training":
        if exclusion_path is None:
            raise ValueError("training profile requires --exclude with the 600-row diagnostic JSONL")
        if output.resolve() == exclusion_path.resolve():
            raise ValueError("training output and excluded diagnostic paths must differ")
    elif exclusion_path is not None:
        raise ValueError("--exclude is only valid with --profile training")

    source_rows = load_source(Path(args.input))
    excluded_keys = load_completed_keys(exclusion_path) if exclusion_path is not None else set()
    eligible_rows = [row for row in source_rows if row_key(row) not in excluded_keys]
    seed = args.seed if args.seed is not None else TRAINING_SEED if profile == "training" else 20261125
    if profile == "training":
        selected = select_training_sample(source_rows, excluded_keys, seed=seed)
        label_quotas = training_label_quotas(eligible_rows)
        selection_rule = TRAINING_SELECTION_RULE
    else:
        selected = select_sample(source_rows, seed=seed)
        label_quotas = LABEL_QUOTAS
        selection_rule = SELECTION_RULE
    completed = load_completed_keys(output)
    pending = [row for row in selected if row_key(row) not in completed]
    started_clock = time.perf_counter()
    full_corpus_counts = source_counts(source_rows)
    eligible_corpus_counts = source_counts(eligible_rows)
    low_rating_source = sum(int(row["mover_elo"]) < 1500 for row in source_rows)
    low_rating_excluded = sum(
        int(row["mover_elo"]) < 1500 and row_key(row) in excluded_keys for row in source_rows
    )
    low_rating_selected = sum(int(row["mover_elo"]) < 1500 for row in selected)
    summary: dict[str, Any] = {
        "schema_version": 1,
        "status": "running",
        "started_utc": utc_now(),
        "updated_utc": utc_now(),
        "input_path": str(Path(args.input)),
        "output_path": str(output),
        "profile": profile,
        "source_rows": len(source_rows),
        "eligible_source_rows": len(eligible_rows),
        "sample_target": len(selected),
        "rows_completed": len(completed),
        "selected_completed": len(selected) - len(pending),
        "pending": len(pending),
        "seed": seed,
        "selection_rule": selection_rule,
        "label_quotas": dict(label_quotas),
        "selection_counts": selection_counts(selected),
        "source_counts": eligible_corpus_counts if profile == "training" else full_corpus_counts,
        "exclusion": (
            {"path": str(exclusion_path), "rows": len(excluded_keys)}
            if exclusion_path is not None
            else None
        ),
        "raking": {
            "dimensions": ["labels", "time_classes", "rating_buckets", "tactical"],
            "analysis_target": "eligible_corpus_counts" if profile == "training" else "full_corpus_counts",
            "full_corpus_counts": full_corpus_counts,
            "eligible_corpus_counts": eligible_corpus_counts,
        },
        "low_rating_preservation": {
            "source": low_rating_source,
            "excluded": low_rating_excluded,
            "selected": low_rating_selected,
            "covered": low_rating_excluded + low_rating_selected,
        },
        "settings": {
            "engine_path": args.engine,
            "engine_name": None,
            "engine_pid": None,
            "threads": args.threads,
            "hash_mb": args.hash_mb,
            "depth": args.depth,
            "before_multipv": 3,
            "after_multipv": 1,
            "new_game_between_positions": True,
            "score_pov": "White; UCI side-to-move scores are negated when FEN active colour is b",
            "timeout_seconds": args.timeout,
        },
        "engine_stopped": False,
        "elapsed_seconds": 0.0,
    }

    def persist(status: str) -> None:
        summary["status"] = status
        summary["updated_utc"] = utc_now()
        summary["rows_completed"] = len(completed)
        summary["selected_completed"] = sum(row_key(row) in completed for row in selected)
        summary["pending"] = len(selected) - summary["selected_completed"]
        summary["elapsed_seconds"] = round(time.perf_counter() - started_clock, 3)
        write_json_atomic(summary_path, summary)

    if not pending:
        summary["engine_stopped"] = True
        persist("complete")
        print(f"All {len(selected)} selected rows are already complete.", flush=True)
        return

    engine: Stockfish | None = None
    status = "complete"
    consecutive_restarts = 0
    total_restarts = 0
    summary["engine_restarts"] = 0
    summary["consecutive_engine_restarts"] = 0
    try:
        processed = 0
        for row in pending:
            if args.max_rows is not None and processed >= args.max_rows:
                status = "partial"
                break
            while True:
                try:
                    if engine is None:
                        engine = Stockfish(Path(args.engine), args.threads, args.hash_mb, args.timeout)
                        summary["settings"]["engine_name"] = engine.name
                        summary["settings"]["engine_pid"] = engine.pid
                        summary["engine_stopped"] = False
                        print(
                            f"Started {engine.name}, pid {engine.pid}; "
                            f"{len(pending) - processed} rows pending.",
                            flush=True,
                        )
                        persist("running")
                    record = analyse_row(engine, row, args.depth)
                    break
                except StockfishDiedError as error:
                    consecutive_restarts += 1
                    summary["consecutive_engine_restarts"] = consecutive_restarts
                    summary["last_engine_error"] = str(error)
                    if consecutive_restarts > MAX_ENGINE_RESTARTS:
                        raise RuntimeError(
                            f"Stockfish failed after {MAX_ENGINE_RESTARTS} consecutive restarts "
                            f"while processing {row['game_id']}:{row['ply']}: {error}"
                        ) from error
                    total_restarts += 1
                    summary["engine_restarts"] = total_restarts
                    if engine is not None:
                        engine.close()
                    engine = None
                    summary["settings"]["engine_pid"] = None
                    summary["engine_stopped"] = True
                    print(
                        f"Stockfish died: {error}. Restart {consecutive_restarts}/"
                        f"{MAX_ENGINE_RESTARTS}; retrying {row['game_id']}:{row['ply']}.",
                        flush=True,
                    )
                    persist("running")
            append_jsonl_record(output, record)
            completed.add(row_key(row))
            processed += 1
            consecutive_restarts = 0
            summary["consecutive_engine_restarts"] = 0
            print(
                f"[{summary['selected_completed'] + 1}/{len(selected)}] "
                f"{row['game_id']}:{row['ply']} {row['chesscom_class']} "
                f"{record['elapsed_ms']} ms",
                flush=True,
            )
            persist("running")
    except BaseException as error:
        status = "interrupted" if isinstance(error, KeyboardInterrupt) else "failed"
        summary["error"] = f"{type(error).__name__}: {error}"
        raise
    finally:
        if engine is not None:
            engine.close()
        summary["engine_stopped"] = True
        persist(status)


def weighted_median(values: list[float], weights: list[float]) -> float:
    if len(values) != len(weights) or not values:
        raise ValueError("weighted median needs equally sized, non-empty values and weights")
    total = sum(weights)
    if total <= 0:
        raise ValueError("weighted median needs positive total weight")
    ordered = sorted(zip(values, weights))
    cumulative = 0.0
    for value, weight in ordered:
        cumulative += weight
        if cumulative >= total / 2:
            return value
    return ordered[-1][0]


def _fit_metrics(
    pairs: list[tuple[float, float]],
    weights: list[float],
    slope: float | None,
    intercept: float | None,
    method: str,
) -> dict[str, Any]:
    n = len(pairs)
    result: dict[str, Any] = {
        "method": method,
        "n": n,
        "weight_sum": sum(weights),
        "slope": slope,
        "intercept_cp": intercept,
        "median_absolute_error_cp": None,
        "median_absolute_fit_residual_cp": None,
        "median_absolute_raw_error_cp": None,
        "mean_absolute_raw_error_cp": None,
        "mean_absolute_error_cp": None,
        "mean_error_chesscom_minus_local_cp": None,
        "r_squared": None,
    }
    if not pairs:
        return result
    total = sum(weights)
    raw_absolute = [abs(y - x) for x, y in pairs]
    result["median_absolute_raw_error_cp"] = weighted_median(raw_absolute, weights)
    result["mean_absolute_raw_error_cp"] = sum(
        w * error for w, error in zip(weights, raw_absolute)
    ) / total
    if slope is None or intercept is None:
        return result
    errors = [y - (slope * x + intercept) for x, y in pairs]
    absolute = [abs(error) for error in errors]
    result["median_absolute_error_cp"] = weighted_median(absolute, weights)
    result["median_absolute_fit_residual_cp"] = result["median_absolute_error_cp"]
    result["mean_absolute_error_cp"] = sum(w * error for w, error in zip(weights, absolute)) / total
    result["mean_error_chesscom_minus_local_cp"] = sum(
        w * (y - x) for w, (x, y) in zip(weights, pairs)
    ) / total
    mean_y = sum(w * y for w, (_, y) in zip(weights, pairs)) / total
    total_squares = sum(w * (y - mean_y) ** 2 for w, (_, y) in zip(weights, pairs))
    residual_squares = sum(w * error**2 for w, error in zip(weights, errors))
    result["r_squared"] = 1 - residual_squares / total_squares if total_squares > 0 else None
    return result


def regression(
    pairs: list[tuple[float, float]], weights: list[float] | None = None
) -> dict[str, Any]:
    """Weighted OLS for ``chesscom_cp = slope * local_cp + intercept``."""

    if not pairs:
        return _fit_metrics([], [], None, None, "ols")
    ws = [1.0] * len(pairs) if weights is None else weights
    if len(ws) != len(pairs) or sum(ws) <= 0:
        raise ValueError("regression weights must match pairs and have positive sum")
    total = sum(ws)
    mean_x = sum(w * x for w, (x, _) in zip(ws, pairs)) / total
    mean_y = sum(w * y for w, (_, y) in zip(ws, pairs)) / total
    denominator = sum(w * (x - mean_x) ** 2 for w, (x, _) in zip(ws, pairs))
    if denominator == 0:
        return _fit_metrics(pairs, ws, None, None, "ols")
    numerator = sum(w * (x - mean_x) * (y - mean_y) for w, (x, y) in zip(ws, pairs))
    slope = numerator / denominator
    return _fit_metrics(pairs, ws, slope, mean_y - slope * mean_x, "ols")


def theil_sen(
    pairs: list[tuple[float, float]], weights: list[float] | None = None
) -> dict[str, Any]:
    """Weighted Theil-Sen fit, robust to extreme engine/chess.com eval disagreements."""

    if not pairs:
        return _fit_metrics([], [], None, None, "theil_sen")
    ws = [1.0] * len(pairs) if weights is None else weights
    if len(ws) != len(pairs) or sum(ws) <= 0:
        raise ValueError("fit weights must match pairs and have positive sum")
    slopes: list[float] = []
    slope_weights: list[float] = []
    for index, (x1, y1) in enumerate(pairs):
        for other in range(index + 1, len(pairs)):
            x2, y2 = pairs[other]
            if x1 == x2:
                continue
            slopes.append((y2 - y1) / (x2 - x1))
            slope_weights.append(math.sqrt(ws[index] * ws[other]))
    if not slopes:
        return _fit_metrics(pairs, ws, None, None, "theil_sen")
    slope = weighted_median(slopes, slope_weights)
    intercept = weighted_median([y - slope * x for x, y in pairs], ws)
    return _fit_metrics(pairs, ws, slope, intercept, "theil_sen")


def raking_weights(
    records: list[dict[str, Any]], source_counts: dict[str, dict[str, int]], iterations: int = 20
) -> list[float]:
    """Rake sample weights to all four public-corpus marginal distributions."""

    if not records:
        return []
    weights = [1.0] * len(records)
    dimensions = {
        "labels": lambda record: record["chesscom_class"],
        "time_classes": lambda record: record["time_class"],
        "rating_buckets": lambda record: rating_bucket({"mover_elo": str(record["mover_elo"])}),
        "tactical": lambda record: "tactical"
        if record["chesscom"].get("is_capture") == "1" or record["chesscom"].get("is_check") == "1"
        else "quiet",
    }
    for _ in range(iterations):
        for dimension, key_of in dimensions.items():
            targets = source_counts[dimension]
            target_total = sum(targets.values())
            groups: dict[str, list[int]] = {}
            for index, record in enumerate(records):
                groups.setdefault(key_of(record), []).append(index)
            total = sum(weights)
            for group, indices in groups.items():
                if group not in targets:
                    continue
                current = sum(weights[index] for index in indices) / total
                if current == 0:
                    continue
                factor = (targets[group] / target_total) / current
                for index in indices:
                    weights[index] *= factor
            normaliser = len(weights) / sum(weights)
            weights = [weight * normaliser for weight in weights]
    return weights


def expected_points_mover(cp: float, rating: int) -> float:
    """The current grading-6 EP curve, with explicit engine-scale application."""

    rating_factor = math.exp(0.07 * max(0.0, 2300.0 - rating) / 100.0)

    def logistic(scale: float) -> float:
        value = cp / (scale * rating_factor)
        if value >= 0:
            return 1.0 / (1.0 + math.exp(-value))
        exponential = math.exp(value)
        return exponential / (1.0 + exponential)

    return 0.85 * logistic(125.0) + 0.15 * logistic(3300.0)


def _score_mover_cp(search: dict[str, Any], prefix: str, fen: str) -> float:
    sign = 1 if fen.split()[1] == "w" else -1
    cp_white = search.get(f"{prefix}_cp_white")
    mate_white = search.get(f"{prefix}_mate_white")
    if cp_white is not None:
        return sign * float(cp_white)
    if mate_white is not None:
        return sign * (7000.0 if mate_white > 0 else -7000.0)
    raise ValueError(f"local {prefix} score is missing")


def gap_for_record(record: dict[str, Any], engine_cp_scale: float = 1.0) -> dict[str, float]:
    """Best-minus-second gap in mover POV, in raw cp and grading-6 EP."""

    search = record["local_before"]
    best = _score_mover_cp(search, "best", record["fen_before"])
    second = _score_mover_cp(search, "second", record["fen_before"])
    best_ep = expected_points_mover(best * engine_cp_scale, int(record["mover_elo"]))
    second_ep = expected_points_mover(second * engine_cp_scale, int(record["mover_elo"]))
    return {
        "cp": max(0.0, best - second),
        "ep": max(0.0, best_ep - second_ep),
        "best_mover_cp": best,
        "second_mover_cp": second,
    }


def threshold_metrics(
    great_gaps: list[float], control_gaps: list[float], threshold: float
) -> dict[str, Any]:
    tp = sum(gap >= threshold for gap in great_gaps)
    fn = len(great_gaps) - tp
    fp = sum(gap >= threshold for gap in control_gaps)
    tn = len(control_gaps) - fp
    sensitivity = tp / len(great_gaps) if great_gaps else None
    specificity = tn / len(control_gaps) if control_gaps else None
    precision = tp / (tp + fp) if tp + fp else None
    balanced = (sensitivity + specificity) / 2 if sensitivity is not None and specificity is not None else None
    return {
        "threshold": threshold,
        "n_great": len(great_gaps),
        "n_controls": len(control_gaps),
        "tp": tp,
        "fn": fn,
        "fp": fp,
        "tn": tn,
        "sensitivity": sensitivity,
        "specificity": specificity,
        "precision": precision,
        "accuracy": (tp + tn) / (tp + tn + fp + fn) if tp + tn + fp + fn else None,
        "balanced_accuracy": balanced,
    }


def _optional_cp(value: Any) -> float | None:
    if value is None or value == "":
        return None
    return float(value)


def after_played_pair(record: dict[str, Any]) -> tuple[float, float] | None:
    local = _optional_cp(record["local_after"].get("best_cp_white"))
    chesscom = _optional_cp(record["chesscom"].get("eval_cp_white"))
    return (local, chesscom) if local is not None and chesscom is not None else None


def before_best_pair(record: dict[str, Any]) -> tuple[float, float] | None:
    local = _optional_cp(record["local_before"].get("best_cp_white"))
    source = record["chesscom"]
    chesscom = _optional_cp(source.get("best_eval_cp_white"))
    if chesscom is None and source.get("played_is_best") == "1":
        chesscom = _optional_cp(source.get("eval_cp_white"))
    return (local, chesscom) if local is not None and chesscom is not None else None


def effective_chesscom_best_uci(record: dict[str, Any]) -> str | None:
    source = record["chesscom"]
    if source.get("played_is_best") == "1":
        return record.get("uci") or source.get("uci")
    return source.get("best_uci") or None


def eval_bucket(cp: float) -> str:
    for edge, name in (
        (-500, "(-inf,-500]"),
        (-200, "(-500,-200]"),
        (-50, "(-200,-50]"),
        (50, "(-50,50]"),
        (200, "(50,200]"),
        (500, "(200,500]"),
    ):
        if cp <= edge:
            return name
    return "(500,inf)"


def quantile(values: list[float], probability: float) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    position = (len(ordered) - 1) * probability
    lower = math.floor(position)
    upper = math.ceil(position)
    if lower == upper:
        return ordered[lower]
    return ordered[lower] * (upper - position) + ordered[upper] * (position - lower)


def distribution(values: list[float]) -> dict[str, Any]:
    return {
        "n": len(values),
        "min": min(values) if values else None,
        "p10": quantile(values, 0.10),
        "p25": quantile(values, 0.25),
        "median": quantile(values, 0.50),
        "p75": quantile(values, 0.75),
        "p90": quantile(values, 0.90),
        "max": max(values) if values else None,
        "mean": statistics.fmean(values) if values else None,
    }


def effective_sample_size(weights: list[float]) -> float:
    denominator = sum(weight * weight for weight in weights)
    return sum(weights) ** 2 / denominator if denominator else 0.0


def best_uci_metrics(records: list[dict[str, Any]]) -> dict[str, Any]:
    n = exact = top3 = 0
    by_label: dict[str, dict[str, int]] = {}
    for record in records:
        expected = effective_chesscom_best_uci(record)
        actual = record["local_before"].get("best_uci")
        if not expected or not actual:
            continue
        n += 1
        label = record["chesscom_class"]
        by_label.setdefault(label, {"n": 0, "exact": 0})
        by_label[label]["n"] += 1
        agrees = expected == actual
        exact += agrees
        by_label[label]["exact"] += agrees
        top3 += any(line.get("uci") == expected for line in record["local_before"].get("lines", []))
    return {
        "n": n,
        "exact": exact,
        "agreement": exact / n if n else None,
        "top3": top3,
        "top3_agreement": top3 / n if n else None,
        "by_label": {
            label: {**counts, "agreement": counts["exact"] / counts["n"]}
            for label, counts in sorted(by_label.items())
        },
        "derivation": "For played_is_best=1 the played UCI is chess.com's best; otherwise best_uci is used.",
    }


def best_threshold(
    great: list[float], controls: list[float], candidates: list[float]
) -> dict[str, Any] | None:
    if not great or not controls:
        return None
    metrics = [threshold_metrics(great, controls, threshold) for threshold in candidates]
    return max(
        metrics,
        key=lambda item: (
            item["balanced_accuracy"],
            item["accuracy"],
            item["precision"] if item["precision"] is not None else -1,
            -abs(item["threshold"] - 0.10),
        ),
    )


def _gap_groups(
    records: list[dict[str, Any]], engine_cp_scale: float, require_best_agreement: bool = False
) -> dict[str, Any]:
    groups: dict[str, Any] = {"great": [], "controls": []}
    for record in records:
        if require_best_agreement and effective_chesscom_best_uci(record) != record["local_before"].get(
            "best_uci"
        ):
            continue
        group = "great" if record["chesscom_class"] == "great" else "controls" if record[
            "sample_role"
        ] == "great_control" else None
        if group is None:
            continue
        try:
            gap = gap_for_record(record, engine_cp_scale)
        except ValueError:
            continue
        groups[group].append({"record": record, **gap})
    return groups


def _gap_distribution_block(groups: dict[str, Any]) -> dict[str, Any]:
    return {
        "great_cp": distribution([row["cp"] for row in groups["great"]]),
        "controls_cp": distribution([row["cp"] for row in groups["controls"]]),
        "great_ep": distribution([row["ep"] for row in groups["great"]]),
        "controls_ep": distribution([row["ep"] for row in groups["controls"]]),
    }


def _threshold_block(groups: dict[str, Any]) -> dict[str, Any]:
    great_ep = [row["ep"] for row in groups["great"]]
    controls_ep = [row["ep"] for row in groups["controls"]]
    great_cp = [row["cp"] for row in groups["great"]]
    controls_cp = [row["cp"] for row in groups["controls"]]
    return {
        "current_gap_0_10_ep": threshold_metrics(great_ep, controls_ep, 0.10),
        "best_ep_threshold": best_threshold(
            great_ep, controls_ep, [step / 1000 for step in range(0, 501)]
        ),
        "best_cp_threshold": best_threshold(great_cp, controls_cp, list(range(0, 1001, 5))),
    }


def matching_metrics(records: list[dict[str, Any]]) -> dict[str, Any]:
    great = {(str(row["game_id"]), str(row["ply"])): row for row in records if row["chesscom_class"] == "great"}
    differences: list[float] = []
    for control in records:
        if control["sample_role"] != "great_control" or not control.get("matched_great_key"):
            continue
        game_id, ply = control["matched_great_key"].rsplit(":", 1)
        matched = great.get((game_id, ply))
        if matched is not None:
            differences.append(
                abs(mover_eval_cp(control["chesscom"]) - mover_eval_cp(matched["chesscom"]))
            )
    return {"matched_pairs": len(differences), "absolute_mover_eval_difference_cp": distribution(differences)}


def analyse_records(
    records: list[dict[str, Any]], source_counts: dict[str, dict[str, int]]
) -> dict[str, Any]:
    """Build the complete local-vs-chess.com and Great-gap report."""

    all_weights = raking_weights(records, source_counts) if records else []
    after_indexed = [(index, pair) for index, record in enumerate(records) if (pair := after_played_pair(record))]
    after_pairs = [pair for _, pair in after_indexed]
    after_weights = [all_weights[index] for index, _ in after_indexed]
    before_pairs = [pair for record in records if (pair := before_best_pair(record))]
    after_robust_raked = theil_sen(after_pairs, after_weights)
    slope = after_robust_raked["slope"]
    recommended_scale = round(slope, 3) if slope is not None and 0.25 <= slope <= 4.0 else None

    by_bucket: dict[str, list[tuple[float, float]]] = {}
    for local, chesscom in after_pairs:
        by_bucket.setdefault(eval_bucket(chesscom), []).append((local, chesscom))
    tactical_groups: dict[str, list[tuple[float, float]]] = {"tactical": [], "quiet": []}
    for record in records:
        pair = after_played_pair(record)
        if pair is not None:
            tactical_groups["tactical" if is_tactical(record["chesscom"]) else "quiet"].append(pair)

    great_current = _gap_groups(records, 1.0)
    great_calibrated = _gap_groups(records, recommended_scale or 1.0)
    great_agreement = _gap_groups(records, 1.0, require_best_agreement=True)
    best_ep_candidate = _threshold_block(great_calibrated)["best_ep_threshold"]
    if best_ep_candidate is not None and best_ep_candidate["balanced_accuracy"] >= 0.65:
        recommended_gap = round(best_ep_candidate["threshold"], 3)
    else:
        recommended_gap = 0.10

    mate_excluded_after = len(records) - len(after_pairs)
    return {
        "schema_version": 1,
        "generated_utc": utc_now(),
        "source": "Public 77,696-row chess.com-labelled table only; no owner game is a fitting target.",
        "rows": len(records),
        "unique_games": len({str(record["game_id"]) for record in records}),
        "labels": dict(sorted(Counter(record["chesscom_class"] for record in records).items())),
        "local_vs_chesscom": {
            "score_pov": "White",
            "regression_direction": "chesscom_cp = slope * local_cp + intercept_cp",
            "after_played": {
                "ols": regression(after_pairs),
                "robust": theil_sen(after_pairs),
                "corpus_raked_ols": regression(after_pairs, after_weights),
                "corpus_raked_robust": after_robust_raked,
                "mate_or_missing_excluded_rows": mate_excluded_after,
                "terminal_before_rows": sum(
                    record["local_before"].get("status") == "terminal" for record in records
                ),
                "terminal_after_rows": sum(
                    record["local_after"].get("status") == "terminal" for record in records
                ),
                "after_not_searched_rows": sum(
                    record["local_after"].get("status") == "not_searched" for record in records
                ),
                "raked_pair_effective_sample_size": effective_sample_size(after_weights),
                "by_eval_bucket": {
                    bucket: regression(pairs) for bucket, pairs in sorted(by_bucket.items())
                },
                "by_tactical": {
                    group: {"ols": regression(pairs), "robust": theil_sen(pairs)}
                    for group, pairs in tactical_groups.items()
                },
            },
            "before_best": {"ols": regression(before_pairs), "robust": theil_sen(before_pairs)},
            "best_uci": best_uci_metrics(records),
        },
        "great_gap": {
            "comparison": "Chess.com Great versus distinct eval-matched Best controls; gap-only, not the full Great classifier.",
            "matching": matching_metrics(records),
            "current_engine_scale": {
                "engine_cp_scale": 1.0,
                **_gap_distribution_block(great_current),
                **_threshold_block(great_current),
            },
            "recommended_engine_scale": {
                "engine_cp_scale": recommended_scale or 1.0,
                **_gap_distribution_block(great_calibrated),
                **_threshold_block(great_calibrated),
            },
            "local_best_agreement_subset_current_scale": {
                **_gap_distribution_block(great_agreement),
                **_threshold_block(great_agreement),
            },
        },
        "recommendations": {
            "engine_cp_scale": {
                "value": recommended_scale,
                "intercept_cp": after_robust_raked["intercept_cp"],
                "n": len(after_pairs),
                "effective_sample_size": effective_sample_size(after_weights),
                "unweighted_robust_slope": theil_sen(after_pairs)["slope"],
                "confidence": "low",
                "basis": "Raked weighted Theil-Sen on public-corpus CP pairs; validate independently before changing defaults.",
            },
            "great_only_move_gap_ep": {
                "value": recommended_gap,
                "current": 0.10,
                "best_candidate": best_ep_candidate,
                "n_great": len(great_calibrated["great"]),
                "n_controls": len(great_calibrated["controls"]),
                "confidence": "low",
                "basis": "Keep 0.10 unless the matched-sample candidate reaches 0.65 balanced accuracy; no grading default was changed.",
            },
            "cautions": [
                "This is a preliminary calibration, not independent validation or a fitted grading model.",
                "Great/Brilliant and rare strata are enriched; raking corrects marginal composition, not every interaction.",
                "Stockfish 19 depth 18 differs from chess.com engine versions and per-row depths.",
                "Mate and missing-CP rows are excluded from CP slopes and errors and counted separately.",
                "Multiple positions per game are correlated; confidence intervals are not claimed.",
            ],
        },
        "runtime": {
            "sum_row_elapsed_seconds": sum(record["elapsed_ms"] for record in records) / 1000,
            "row_elapsed_ms": distribution([float(record["elapsed_ms"]) for record in records]),
            "first_completed_utc": min((record["completed_utc"] for record in records), default=None),
            "last_completed_utc": max((record["completed_utc"] for record in records), default=None),
        },
    }


def analysis_path_for(output: Path) -> Path:
    return output.with_name(output.stem + "-analysis.json")


def run_analysis(args: argparse.Namespace) -> None:
    input_path = Path(args.input)
    with input_path.open(encoding="utf-8") as handle:
        records = [json.loads(line) for line in handle if line.strip()]
    summary_path = Path(args.summary) if args.summary else summary_path_for(input_path)
    with summary_path.open(encoding="utf-8") as handle:
        summary = json.load(handle)
    report = analyse_records(records, summary["source_counts"])
    report["settings"] = summary["settings"]
    report["seed"] = summary["seed"]
    report["sample_target"] = summary["sample_target"]
    report["selection_rule"] = summary["selection_rule"]
    output = Path(args.output) if args.output else analysis_path_for(input_path)
    write_json_atomic(output, report)
    print(
        json.dumps(
            {
                "output": str(output),
                "rows": len(records),
                "after_played_robust": report["local_vs_chesscom"]["after_played"]["robust"],
                "after_played_raked_robust": report["local_vs_chesscom"]["after_played"]["corpus_raked_robust"],
                "best_uci": report["local_vs_chesscom"]["best_uci"],
                "recommendations": report["recommendations"],
            },
            indent=2,
        ),
        flush=True,
    )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    run = subparsers.add_parser("run", help="select and evaluate the resumable sample")
    run.add_argument("--input", required=True, help="moves-with-context CSV or CSV.GZ")
    run.add_argument("--output", required=True, help="destination JSONL")
    run.add_argument("--engine", required=True, help="Stockfish executable")
    run.add_argument("--profile", choices=("diagnostic", "training"), default="diagnostic")
    run.add_argument(
        "--exclude",
        help="completed diagnostic JSONL whose game_id+ply keys are excluded from training",
    )
    run.add_argument(
        "--seed",
        type=int,
        default=None,
        help="selection seed (defaults: diagnostic 20261125, training 20261126)",
    )
    run.add_argument("--threads", type=int, choices=(1, 2), default=2)
    run.add_argument("--hash-mb", type=int, choices=(256, 384, 512), default=256)
    run.add_argument("--depth", type=int, choices=(18,), default=18)
    run.add_argument("--timeout", type=float, default=180.0)
    run.add_argument("--max-rows", type=int, default=None, help=argparse.SUPPRESS)
    run.set_defaults(handler=run_evaluation)
    analyse = subparsers.add_parser("analyze", help="analyse a completed or partial JSONL sample")
    analyse.add_argument("--input", required=True, help="local evaluation JSONL")
    analyse.add_argument("--summary", help="run summary JSON (default: beside --input)")
    analyse.add_argument("--output", help="analysis JSON (default: beside --input)")
    analyse.set_defaults(handler=run_analysis)
    return parser


def main(argv: list[str] | None = None) -> None:
    args = build_parser().parse_args(argv)
    args.handler(args)


if __name__ == "__main__":
    main()
