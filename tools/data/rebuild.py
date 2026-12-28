#!/usr/bin/env python3
"""Rebuild OpenPly's public research datasets idempotently under OPENPLY_DATA."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import urllib.request


DEFAULT_DATA = os.path.join(os.path.expanduser("~"), ".cache", "openply", "data")
DEFAULT_TARGET = os.path.join(os.path.expanduser("~"), ".cache", "rust", "openply")
USER_AGENT = "OpenPly research (github.com/ExperiencesXP/OpenPly)"
SOURCE_ROOT = "https://raw.githubusercontent.com/Dash1971/open-brilly-finder/HEAD/"
CSV_RELATIVE = "studies/brilliant-exchange-2026-11-22/data/chesscom-review-moves.csv.gz"
PGN_RELATIVE = (
    "studies/brilliant-selective-2026-11-06/data/"
    "seven-accounts-last-12-months-chesscom-brilliants.pgn"
)
PGN_NAME = (
    "studies_brilliant-selective-2026-11-06__"
    "seven-accounts-last-12-months-chesscom-brilliants.pgn"
)
CSV_SHA256 = "a8976aa660fe437ea7e47415bc94eaf17109865f755b3464d501ef5a805d33c0"
PGN_SHA256 = "0089e8896924a5a370d7213f3336dd1a72f7d6ec9e1449ff8117917d3d2442df"
JOINED_SHA256 = "6edaf4f9034fd21824059c9873203e3ea8754b4866a784597689edfef8423c22"
JOINED_GZIP_MTIME = 1795619543  # 2026-11-25T16:12:23+01:00, recovered from the original audit.
JOINED_GZIP_FILENAME = "moves-with-context.csv.gz.tmp"
JOIN_REQUIREMENTS = ("python-chess==1.999", "chess==1.11.2")
STANDARD_ZLIB_PROBE = (
    "import sys, zlib; sys.exit(1 if 'zlib-ng' in zlib.ZLIB_RUNTIME_VERSION else 0)"
)


def data_root() -> Path:
    return Path(os.environ.get("OPENPLY_DATA", DEFAULT_DATA))


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def download(url: str, destination: Path, expected_sha256: str, opener=None) -> str:
    """Return a verified cached download, or atomically fetch and verify it."""
    if destination.is_file():
        actual = sha256(destination)
        if actual == expected_sha256:
            print(f"verified cache {destination}", flush=True)
            return actual
        raise ValueError(
            f"existing {destination} SHA-256 mismatch: expected {expected_sha256}, got {actual}"
        )
    destination.parent.mkdir(parents=True, exist_ok=True)
    opener = opener or urllib.request.urlopen
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    temporary = destination.with_name(f".{destination.name}.part-{os.getpid()}")
    try:
        with opener(request, timeout=90) as response, temporary.open("wb") as output:
            while chunk := response.read(1 << 20):
                output.write(chunk)
            output.flush()
            os.fsync(output.fileno())
        actual = sha256(temporary)
        if actual != expected_sha256:
            raise ValueError(
                f"{url} SHA-256 mismatch: expected {expected_sha256}, got {actual}"
            )
        os.replace(temporary, destination)
        print(f"downloaded and verified {destination}", flush=True)
        return actual
    finally:
        if temporary.exists():
            temporary.unlink()


def run(command: list[str], cwd: Path, env: dict[str, str]) -> None:
    print("+ " + subprocess.list2cmdline([str(part) for part in command]), flush=True)
    subprocess.run([str(part) for part in command], cwd=cwd, env=env, check=True)


def default_join_python(root: Path) -> Path:
    directory = "Scripts" if os.name == "nt" else "bin"
    name = "python.exe" if os.name == "nt" else "python"
    return root.parent / "venv" / directory / name


def uses_standard_zlib(python: str) -> bool:
    probe = subprocess.run(
        [python, "-c", STANDARD_ZLIB_PROBE],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    return probe.returncode == 0


def gzip_compressor(gzip_python: str | None, join_python: Path) -> list[str]:
    if gzip_python:
        return [gzip_python]
    if uses_standard_zlib(str(join_python)):
        return [str(join_python)]
    raise ValueError(
        "the join interpreter uses zlib-ng, which cannot reproduce the pinned historical gzip "
        "stream; pass --gzip-python with a standard-zlib Python, such as Python 3.12"
    )


def ensure_join_python(root: Path, join_python: Path, env: dict[str, str], repo: Path) -> None:
    if not join_python.is_file():
        print(f"creating join venv at {join_python.parent.parent}", flush=True)
        run([sys.executable, "-m", "venv", str(join_python.parent.parent)], repo, env)
    probe = subprocess.run(
        [str(join_python), "-m", "pip", "show", "python-chess"],
        cwd=repo,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    if probe.returncode != 0:
        run([str(join_python), "-m", "pip", "install", *JOIN_REQUIREMENTS], repo, env)
    check = subprocess.run(
        [str(join_python), "-m", "pip", "show", "chess"],
        cwd=repo,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    if check.returncode != 0:
        run([str(join_python), "-m", "pip", "install", *JOIN_REQUIREMENTS], repo, env)


def build_obf(
    repo: Path,
    root: Path,
    join_python: Path,
    env: dict[str, str],
    gzip_python: str | None,
) -> dict[str, str]:
    obf = root / "open-brilly-finder"
    work = obf / ".rebuild"
    raw_csv = obf / "chesscom-review-moves.csv.gz"
    pgn = obf / "pgn" / PGN_NAME
    joined = obf / "moves-with-context.csv.gz"
    intermediate = work / "moves-with-context-zlib-ng.csv.gz"
    download(SOURCE_ROOT + CSV_RELATIVE, raw_csv, CSV_SHA256)
    download(SOURCE_ROOT + PGN_RELATIVE, pgn, PGN_SHA256)
    if joined.is_file() and sha256(joined) == JOINED_SHA256:
        actual = JOINED_SHA256
        print(f"verified cache {joined}", flush=True)
    else:
        run([
            str(join_python),
            str(repo / "tools/openply-ml/obf_join.py"),
            "join",
            "--csv", str(raw_csv),
            "--pgn", str(pgn),
            "--output", str(intermediate),
            "--stats", str(work / "join-stats.json"),
            "--gzip-mtime", "0",
        ], repo, env)
        compressor = gzip_compressor(gzip_python, join_python)
        compression_stats = work / "compression-stats.json"
        run([
            *compressor,
            str(repo / "tools/data/recompress_gzip.py"),
            "--source", str(intermediate),
            "--output", str(joined),
            "--original-filename", JOINED_GZIP_FILENAME,
            "--gzip-mtime", str(JOINED_GZIP_MTIME),
            "--stats", str(compression_stats),
        ], repo, env)
        actual = sha256(joined)
        if actual != JOINED_SHA256:
            compression = json.loads(compression_stats.read_text(encoding="utf-8"))
            raise ValueError(
                "joined CSV SHA-256 mismatch: "
                f"expected {JOINED_SHA256}, got {actual}; "
                f"gzip_mtime={JOINED_GZIP_MTIME}, "
                f"zlib={compression['zlib_runtime_version']}. The replayed output and "
                "compression audit are left in place for diagnosis."
            )
        join_stats_path = obf / "join-stats.json"
        join_stats = json.loads((work / "join-stats.json").read_text(encoding="utf-8"))
        compression = json.loads(compression_stats.read_text(encoding="utf-8"))
        join_stats.update({
            "output_sha256": actual,
            "output_bytes": joined.stat().st_size,
            "gzip_mtime": JOINED_GZIP_MTIME,
            "gzip_filename": JOINED_GZIP_FILENAME,
            "compression": compression,
        })
        temporary = join_stats_path.with_name(f".{join_stats_path.name}.tmp-{os.getpid()}")
        join_stats_path.parent.mkdir(parents=True, exist_ok=True)
        with temporary.open("w", encoding="utf-8", newline="\n") as output:
            json.dump(join_stats, output, indent=2, sort_keys=True)
            output.write("\n")
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, join_stats_path)
    run([
        str(join_python), str(repo / "tools/openply-ml/obf_join.py"),
        "verify", "--csv", str(joined),
    ], repo, env)
    return {"csv_sha256": CSV_SHA256, "joined_sha256": actual}


def build_phase1(repo: Path, root: Path, python: str, env: dict[str, str]) -> None:
    obf = root / "open-brilly-finder"
    accuracy = root / "chesscom-accuracy"
    run([
        python, str(repo / "tools/openply-accuracy/fetch.py"),
        "--csv", str(obf / "moves-with-context.csv.gz"),
        "--pgn", str(obf / "pgn" / PGN_NAME),
        "--data-root", str(accuracy),
    ], repo, env)
    run([
        python, str(repo / "tools/openply-accuracy/fit_continuous.py"),
        "--csv", str(obf / "moves-with-context.csv.gz"),
        "--accuracies", str(accuracy / "phase1-accuracies.jsonl.gz"),
        "--output", str(accuracy / "continuous-report.json"),
        "--bootstrap", "500",
    ], repo, env)


def build_phase2(repo: Path, root: Path, python: str, env: dict[str, str]) -> None:
    accuracy = root / "chesscom-accuracy"
    run([
        python, str(repo / "tools/openply-accuracy/sample_low_rated.py"), "sample",
        "--data-root", str(accuracy),
        "--seed-month", "2026-11",
        "--target", "100",
        "--cap", "3",
        "--seed", "20261126",
        "--max-archives", "500",
        "--import-dir", str(accuracy / "import-pgn"),
    ], repo, env)
    run([
        "cargo", "run", "--release", "-p", "openply-parity", "--", "import",
        str(accuracy / "import-pgn"), "--out", str(accuracy / "corpus"),
    ], repo, env)
    run([
        python, str(repo / "tools/openply-accuracy/sample_low_rated.py"), "finalize",
        "--selected", str(accuracy / "phase2-selected.jsonl.gz"),
        "--corpus", str(accuracy / "corpus"),
    ], repo, env)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--stage", choices=("setup", "obf", "phase1", "phase2", "all"), default="all"
    )
    parser.add_argument("--data-root", type=Path, default=data_root())
    parser.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument("--join-python", type=Path)
    parser.add_argument("--python", default=sys.executable)
    parser.add_argument(
        "--cargo-target-dir",
        type=Path,
        default=Path(os.environ.get("CARGO_TARGET_DIR", DEFAULT_TARGET)),
    )
    parser.add_argument(
        "--gzip-python",
        help="standard-zlib Python used to reproduce the historical joined gzip "
        "(default: the join interpreter when it uses standard zlib)",
    )
    args = parser.parse_args()
    repo = args.repo_root.resolve()
    root = args.data_root.resolve()
    root.mkdir(parents=True, exist_ok=True)
    join_python = (args.join_python or default_join_python(root)).resolve()
    env = os.environ.copy()
    env["OPENPLY_DATA"] = str(root)
    # Every Cargo child uses this build target directory; no repository target is produced.
    env["CARGO_TARGET_DIR"] = str(args.cargo_target_dir.resolve())

    ensure_join_python(root, join_python, env, repo)
    if args.stage == "setup":
        print(f"join interpreter ready: {join_python}", flush=True)
        return
    result = build_obf(repo, root, join_python, env, args.gzip_python)
    if args.stage in {"phase1", "phase2", "all"}:
        build_phase1(repo, root, args.python, env)
    if args.stage in {"phase2", "all"}:
        build_phase2(repo, root, args.python, env)
    print(
        f"rebuild stage {args.stage} complete: {result['joined_sha256']} "
        f"under {root}",
        flush=True,
    )


if __name__ == "__main__":
    main()
