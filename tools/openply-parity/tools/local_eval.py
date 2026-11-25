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


class Stockfish:
    """One persistent UCI engine with a queued reader and bounded waits."""

    def __init__(self, path: Path, threads: int, hash_mb: int, timeout_seconds: float) -> None:
        if threads not in {1, 2}:
            raise ValueError("Stockfish threads must be 1 or 2")
        if hash_mb not in {256, 384, 512}:
            raise ValueError("Stockfish hash must be 256, 384, or 512 MiB")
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
        if self._process.poll() is not None:
            raise RuntimeError(f"Stockfish exited with code {self._process.returncode}")
        assert self._process.stdin is not None
        self._process.stdin.write(command + "\n")
        self._process.stdin.flush()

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
                raise RuntimeError("Stockfish stdout closed")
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
        infos = [parsed for line in output if (parsed := parse_info(line)) is not None]
        lines = latest_lines(infos)
        if not lines:
            raise RuntimeError("Stockfish search returned no scored principal variation")
        bestmove = next(line for line in reversed(output) if line.startswith("bestmove ")).split()[1]
        return SearchResult(lines=lines, bestmove=bestmove, elapsed_ms=elapsed_ms)

    def close(self) -> None:
        if self._process.poll() is None:
            try:
                self._send("quit")
                self._process.wait(timeout=10)
            except (OSError, RuntimeError, subprocess.TimeoutExpired):
                self._process.terminate()
                try:
                    self._process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self._process.kill()
                    self._process.wait(timeout=5)
        if self._process.stdin is not None:
            self._process.stdin.close()
        if self._process.stdout is not None:
            self._process.stdout.close()
        self._reader.join(timeout=5)

    def __enter__(self) -> Stockfish:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()


def search_to_json(result: SearchResult, fen: str, depth: int, multipv: int) -> dict[str, Any]:
    lines = [info_to_dict(info, fen) for info in result.lines]
    search: dict[str, Any] = {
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


def analyse_row(engine: Stockfish, row: dict[str, str], depth: int) -> dict[str, Any]:
    started = time.perf_counter()
    engine.prepare(row["fen_before"], [], 3)
    before_result = engine.search(depth)
    before = search_to_json(before_result, row["fen_before"], depth, 3)
    before["played_move"] = next(
        (line for line in before["lines"] if line["uci"] == row["uci"]), None
    )

    fen_after = engine.prepare(row["fen_before"], [row["uci"]], 1, show_board=True)
    assert fen_after is not None
    after_result = engine.search(depth)
    after = search_to_json(after_result, fen_after, depth, 1)
    return {
        "schema_version": 1,
        "game_id": row["game_id"],
        "ply": int(row["ply"]),
        "uci": row["uci"],
        "sample_role": row["_sample_role"],
        "matched_great_key": row.get("_matched_great_key"),
        "chesscom_class": row["chesscom_class"],
        "mover_elo": int(row["mover_elo"]),
        "time_class": row["time_class"],
        "fen_before": row["fen_before"],
        "fen_after": fen_after,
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
    source_rows = load_source(Path(args.input))
    selected = select_sample(source_rows, seed=args.seed)
    completed = load_completed_keys(output)
    pending = [row for row in selected if row_key(row) not in completed]
    started_clock = time.perf_counter()
    summary: dict[str, Any] = {
        "schema_version": 1,
        "status": "running",
        "started_utc": utc_now(),
        "updated_utc": utc_now(),
        "input_path": str(Path(args.input)),
        "output_path": str(output),
        "source_rows": len(source_rows),
        "sample_target": len(selected),
        "rows_completed": len(completed),
        "selected_completed": len(selected) - len(pending),
        "pending": len(pending),
        "seed": args.seed,
        "selection_rule": SELECTION_RULE,
        "selection_counts": selection_counts(selected),
        "source_counts": source_counts(source_rows),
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
    try:
        engine = Stockfish(Path(args.engine), args.threads, args.hash_mb, args.timeout)
        summary["settings"]["engine_name"] = engine.name
        summary["settings"]["engine_pid"] = engine.pid
        print(f"Started {engine.name}, pid {engine.pid}; {len(pending)} rows pending.", flush=True)
        persist("running")
        processed = 0
        for row in pending:
            if args.max_rows is not None and processed >= args.max_rows:
                status = "partial"
                break
            record = analyse_row(engine, row, args.depth)
            append_jsonl_record(output, record)
            completed.add(row_key(row))
            processed += 1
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
        "mean_absolute_error_cp": None,
        "mean_error_chesscom_minus_local_cp": None,
        "r_squared": None,
    }
    if not pairs or slope is None or intercept is None:
        return result
    errors = [y - (slope * x + intercept) for x, y in pairs]
    absolute = [abs(error) for error in errors]
    total = sum(weights)
    result["median_absolute_error_cp"] = weighted_median(absolute, weights)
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


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    run = subparsers.add_parser("run", help="select and evaluate the resumable sample")
    run.add_argument("--input", required=True, help="moves-with-context CSV or CSV.GZ")
    run.add_argument("--output", required=True, help="destination JSONL")
    run.add_argument("--engine", required=True, help="Stockfish executable")
    run.add_argument("--seed", type=int, default=20261125)
    run.add_argument("--threads", type=int, choices=(1, 2), default=2)
    run.add_argument("--hash-mb", type=int, choices=(256, 384, 512), default=256)
    run.add_argument("--depth", type=int, choices=(18,), default=18)
    run.add_argument("--timeout", type=float, default=180.0)
    run.add_argument("--max-rows", type=int, default=None, help=argparse.SUPPRESS)
    run.set_defaults(handler=run_evaluation)
    return parser


def main(argv: list[str] | None = None) -> None:
    args = build_parser().parse_args(argv)
    args.handler(args)


if __name__ == "__main__":
    main()
