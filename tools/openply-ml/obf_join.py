#!/usr/bin/env python3
"""Join and independently verify the AGPL-3.0 open-brilly-finder research data.

Source data: https://github.com/Dash1971/open-brilly-finder (AGPL-3.0).
The join replays each source PGN with python-chess, checks every dataset UCI, and
adds player, rating, time-control, SAN, FEN, capture/check and previous-class
context. Gzip output is deterministic for a fixed ``--gzip-mtime``.
"""

from __future__ import annotations

import argparse
import csv
import gzip
import hashlib
import io
import json
import os
import statistics
from pathlib import Path

try:
    import chess
    import chess.pgn
except ModuleNotFoundError:  # The main test suite does not require the join dependency.
    chess = None


DEFAULT_DATA = os.path.join(os.path.expanduser("~"), ".cache", "openply", "data")
BASE_COLS = [
    "game_id", "ply", "uci", "chesscom_class", "eval_cp_white", "mate_white", "depth",
    "played_is_best", "best_uci", "best_eval_cp_white", "best_mate_white",
]
NEW_COLS = [
    "white", "black", "white_elo", "black_elo", "mover_elo", "opponent_elo",
    "time_control", "time_class", "san", "fen_before", "is_capture", "is_check",
    "prev_class",
]
DEFAULT_PGN_NAME = (
    "studies_brilliant-selective-2026-11-06__seven-accounts-last-12-months-chesscom-brilliants.pgn"
)


def data_path(*parts: str) -> Path:
    return Path(os.environ.get("OPENPLY_DATA", DEFAULT_DATA)).joinpath(*parts)


def require_chess() -> None:
    if chess is None:
        raise RuntimeError("python-chess is required; run tools/data/rebuild.py --stage setup")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def atomic_json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}.tmp-{os.getpid()}")
    try:
        with temporary.open("w", encoding="utf-8", newline="\n") as output:
            json.dump(value, output, indent=2, sort_keys=True)
            output.write("\n")
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, path)
    finally:
        if temporary.exists():
            temporary.unlink()


def time_class(time_control: str | None) -> str:
    value = (time_control or "").strip()
    if not value:
        return ""
    if "/" in value:
        return "daily"
    try:
        base = float(value.split("+")[0].strip())
    except ValueError:
        return ""
    if base < 180:
        return "bullet"
    if base < 600:
        return "blitz"
    if base <= 3600:
        return "rapid"
    return "classical"


def expand_pgn_paths(paths: list[Path]) -> list[Path]:
    expanded: list[Path] = []
    for path in paths:
        if path.is_dir():
            expanded.extend(sorted(path.glob("*.pgn"), key=lambda item: item.name))
        else:
            expanded.append(path)
    if not expanded:
        raise ValueError("no PGN files supplied")
    return expanded


def load_games(paths: list[Path]) -> tuple[dict[str, dict], list[dict]]:
    """Index every PGN by the numeric chess.com game id in its Link header."""
    require_chess()
    games: dict[str, dict] = {}
    files = []
    for path in expand_pgn_paths(paths):
        files.append({"name": path.name, "sha256": sha256(path), "size": path.stat().st_size})
        before = len(games)
        with path.open(encoding="utf-8", errors="replace") as source:
            while True:
                game = chess.pgn.read_game(source)
                if game is None:
                    break
                link = game.headers.get("Link", "")
                game_id = link.rstrip("/").rsplit("/", 1)[-1] if "/game/" in link else ""
                if not game_id.isdigit() or game_id in games:
                    continue
                games[game_id] = {
                    "file": path.name,
                    "headers": dict(game.headers),
                    "game": game,
                }
        print(f"{path.name}: +{len(games) - before} games", flush=True)
    return games, files


def replay(game) -> tuple[list[dict] | None, str | None]:
    """Return per-ply UCI/SAN/FEN/capture/check context, or a replay error."""
    board = game.board()
    plies = []
    try:
        for move in game.mainline_moves():
            fen_before = board.fen()
            san = board.san(move)
            capture = board.is_capture(move)
            board.push(move)
            plies.append({
                "uci": move.uci(),
                "san": san,
                "fen_before": fen_before,
                "is_capture": "1" if capture else "0",
                "is_check": "1" if board.is_check() else "0",
            })
    except Exception as error:  # Illegal or malformed third-party PGN.
        return None, f"{type(error).__name__}: {error}"
    return plies, None


def write_joined_csv(
    rows: list[dict], output: Path, gzip_mtime: int
) -> None:
    output.parent.mkdir(parents=True, exist_ok=True)
    temporary = output.with_name(f".{output.name}.tmp-{os.getpid()}")
    try:
        with temporary.open("wb") as raw:
            with gzip.GzipFile(
                filename="", mode="wb", compresslevel=9, fileobj=raw, mtime=gzip_mtime
            ) as compressed:
                with io.TextIOWrapper(compressed, encoding="utf-8", newline="") as text:
                    writer = csv.DictWriter(text, fieldnames=BASE_COLS + NEW_COLS)
                    writer.writeheader()
                    writer.writerows(rows)
            raw.flush()
            os.fsync(raw.fileno())
        os.replace(temporary, output)
    finally:
        if temporary.exists():
            temporary.unlink()


def join(
    csv_path: Path,
    pgn_paths: list[Path],
    output: Path,
    stats_path: Path | None = None,
    gzip_mtime: int = 0,
) -> dict:
    """Build the joined CSV and return its complete machine-readable audit."""
    require_chess()
    games, pgn_files = load_games(pgn_paths)
    with gzip.open(csv_path, "rt", encoding="utf-8", newline="") as source:
        rows = list(csv.DictReader(source))
    print(f"input rows {len(rows)}", flush=True)

    by_game: dict[str, list[dict]] = {}
    for row in rows:
        by_game.setdefault(row["game_id"], []).append(row)
    by_ply = {
        game_id: {int(row["ply"]): row for row in group}
        for game_id, group in by_game.items()
    }

    matched: dict[str, list[dict]] = {}
    mismatched: dict[str, str] = {}
    no_pgn = []
    promotion_only: dict[str, list[tuple[str, str, str]]] = {}
    for game_id, group in by_game.items():
        record = games.get(game_id)
        if record is None:
            no_pgn.append(game_id)
            continue
        plies, error = replay(record["game"])
        if plies is None:
            mismatched[game_id] = f"PGN replay failed: {error}"
            continue
        bad = []
        promotions = []
        if len(group) != len(plies):
            bad.append(("ply-count", str(len(group)), str(len(plies))))
        for row in group:
            ply = int(row["ply"])
            if ply > len(plies):
                bad.append((row["ply"], row["uci"], "<pgn ended>"))
                continue
            dataset_uci, pgn_uci = row["uci"], plies[ply - 1]["uci"]
            if dataset_uci == pgn_uci:
                continue
            # The source labels omit a promotion suffix; only the identical squares may differ.
            if (
                len(dataset_uci) == 4
                and len(pgn_uci) == 5
                and pgn_uci[:4] == dataset_uci
                and pgn_uci[4] in "qrbn"
            ):
                promotions.append((row["ply"], dataset_uci, pgn_uci))
                continue
            bad.append((row["ply"], dataset_uci, pgn_uci))
        if bad:
            mismatched[game_id] = "; ".join(
                f"ply {ply}: dataset {dataset} vs PGN {pgn}" for ply, dataset, pgn in bad[:5]
            )
            continue
        if promotions:
            promotion_only[game_id] = promotions
        matched[game_id] = plies

    output_rows = []
    matched_rows = 0
    for row in rows:
        game_id, ply = row["game_id"], int(row["ply"])
        result = {column: row.get(column, "") for column in BASE_COLS}
        if game_id in matched:
            headers = games[game_id]["headers"]
            position = matched[game_id][ply - 1]
            white, black = headers.get("White", ""), headers.get("Black", "")
            white_elo, black_elo = headers.get("WhiteElo", ""), headers.get("BlackElo", "")
            mover_is_white = ply % 2 == 1
            result.update({
                "white": white,
                "black": black,
                "white_elo": white_elo,
                "black_elo": black_elo,
                "mover_elo": white_elo if mover_is_white else black_elo,
                "opponent_elo": black_elo if mover_is_white else white_elo,
                "time_control": headers.get("TimeControl", ""),
                "time_class": time_class(headers.get("TimeControl", "")),
                "san": position["san"],
                "fen_before": position["fen_before"],
                "is_capture": position["is_capture"],
                "is_check": position["is_check"],
                "prev_class": (
                    by_ply[game_id][ply - 1]["chesscom_class"] if ply >= 2 else ""
                ),
            })
            matched_rows += 1
        else:
            result.update({column: "" for column in NEW_COLS})
        output_rows.append(result)

    write_joined_csv(output_rows, output, gzip_mtime)
    elos = sorted(int(row["mover_elo"]) for row in output_rows if row["mover_elo"].isdigit())
    # Python 3.12 requires two samples; a singleton has the same rating at every quartile.
    quartiles = statistics.quantiles(elos, n=4) if len(elos) > 1 else elos * 3
    time_counts: dict[str, int] = {}
    for row in output_rows:
        key = row["time_class"] or "(none)"
        time_counts[key] = time_counts.get(key, 0) + 1
    checked = [row for row in output_rows if row["san"]]
    sanity = {
        "rows_with_san": len(checked),
        "rows_is_capture": sum(row["is_capture"] == "1" for row in checked),
        "rows_is_check": sum(row["is_check"] == "1" for row in checked),
        "rows_ply1_prev_class_empty": sum(
            row["ply"] == "1" and row["prev_class"] == "" for row in checked
        ),
        "rows_ply_gt1_prev_class_empty": sum(
            row["ply"] != "1" and row["prev_class"] == "" for row in checked
        ),
        "rows_elo_missing": sum(not row["mover_elo"].isdigit() for row in checked),
        "rows_tc_missing": sum(not row["time_control"] for row in checked),
        "fen_parses": sum(chess.Board(row["fen_before"]) is not None for row in checked),
    }
    stats = {
        "source": "https://github.com/Dash1971/open-brilly-finder (AGPL-3.0)",
        "input_rows": len(rows),
        "games_total": len(by_game),
        "games_matched": len(matched),
        "games_matched_exact": len(matched) - len(promotion_only),
        "games_matched_promotion_suffix": len(promotion_only),
        "games_mismatched": len(mismatched),
        "games_no_pgn": len(no_pgn),
        "rows_matched": matched_rows,
        "rows_unmatched": len(rows) - matched_rows,
        "mismatched_game_ids": sorted(mismatched),
        "no_pgn_game_ids": sorted(no_pgn),
        "mismatch_detail": mismatched,
        "promotion_suffix_games": {game: len(value) for game, value in promotion_only.items()},
        "sanity": sanity,
        "mover_elo": {
            "n": len(elos),
            "min": elos[0] if elos else None,
            "q1": round(quartiles[0], 1) if quartiles else None,
            "median": round(quartiles[1], 1) if quartiles else None,
            "q3": round(quartiles[2], 1) if quartiles else None,
            "max": elos[-1] if elos else None,
        },
        "time_class_counts": time_counts,
        "pgn_files": pgn_files,
        "input_sha256": sha256(csv_path),
        "output_sha256": sha256(output),
        "output_bytes": output.stat().st_size,
        "gzip_mtime": gzip_mtime,
    }
    atomic_json(stats_path or output.parent / "join-stats.json", stats)
    print(json.dumps({
        key: value for key, value in stats.items()
        if key not in {"mismatch_detail", "pgn_files", "promotion_suffix_games"}
    }, indent=2), flush=True)
    return stats


def verify_joined(path: Path) -> dict:
    """Independently replay every joined row from its stored initial position."""
    require_chess()
    with gzip.open(path, "rt", encoding="utf-8", newline="") as source:
        reader = csv.DictReader(source)
        header = reader.fieldnames
        rows = list(reader)
    errors = []
    if header != BASE_COLS + NEW_COLS:
        errors.append(("header", header))
    games: dict[str, list[dict]] = {}
    for row in rows:
        games.setdefault(row["game_id"], []).append(row)
    promotion_rows = 0
    for game_id, group in games.items():
        plies = [int(row["ply"]) for row in group]
        if plies != list(range(1, len(group) + 1)):
            errors.append((game_id, "ply sequence"))
            continue
        board = chess.Board()
        for row in group:
            if board.fen() != row["fen_before"]:
                errors.append((game_id, row["ply"], "fen_before mismatch"))
                break
            candidates = [move for move in board.legal_moves if move.uci()[:4] == row["uci"]]
            move = next((item for item in candidates if board.san(item) == row["san"]), None)
            if move is None:
                errors.append((game_id, row["ply"], "no legal move for uci/san"))
                break
            if len(candidates) > 1:
                promotion_rows += 1
            capture = board.is_capture(move)
            board.push(move)
            if ("1" if capture else "0") != row["is_capture"]:
                errors.append((game_id, row["ply"], "is_capture"))
                break
            if ("1" if board.is_check() else "0") != row["is_check"]:
                errors.append((game_id, row["ply"], "is_check"))
                break
            if time_class(row["time_control"]) != row["time_class"]:
                errors.append((game_id, row["ply"], "time_class"))
                break
            white = int(row["ply"]) % 2 == 1
            if row["mover_elo"] != (row["white_elo"] if white else row["black_elo"]):
                errors.append((game_id, row["ply"], "mover_elo parity"))
                break
            ply = int(row["ply"])
            if ply > 1 and row["prev_class"] != group[ply - 2]["chesscom_class"]:
                errors.append((game_id, row["ply"], "prev_class"))
                break
            if ply == 1 and row["prev_class"]:
                errors.append((game_id, row["ply"], "prev_class on ply 1"))
                break
    return {
        "header": header,
        "rows": len(rows),
        "games_replayed": len(games),
        "promotion_rows": promotion_rows,
        "errors": errors,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    join_parser = subparsers.add_parser("join")
    join_parser.add_argument(
        "--csv", type=Path,
        default=data_path("open-brilly-finder", "chesscom-review-moves.csv.gz"),
    )
    join_parser.add_argument("--pgn", type=Path, action="append")
    join_parser.add_argument(
        "--output", type=Path,
        default=data_path("open-brilly-finder", "moves-with-context.csv.gz"),
    )
    join_parser.add_argument("--stats", type=Path)
    join_parser.add_argument("--gzip-mtime", type=int, default=0)
    verify_parser = subparsers.add_parser("verify")
    verify_parser.add_argument(
        "--csv", type=Path,
        default=data_path("open-brilly-finder", "moves-with-context.csv.gz"),
    )
    args = parser.parse_args()
    if args.command == "join":
        stats = join(
            args.csv,
            args.pgn or [data_path("open-brilly-finder", "pgn", DEFAULT_PGN_NAME)],
            args.output,
            args.stats,
            args.gzip_mtime,
        )
        if stats["games_mismatched"] or stats["games_no_pgn"]:
            raise SystemExit("join completed with unmatched or mismatched games")
    else:
        result = verify_joined(args.csv)
        print(json.dumps(result, indent=2), flush=True)
        if result["errors"]:
            raise SystemExit("joined CSV verification failed")


if __name__ == "__main__":
    main()
