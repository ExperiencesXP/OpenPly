#!/usr/bin/env python3
"""Recompress a joined CSV with a pinned historical gzip header and zlib stream.

The original open-brilly-finder artifact was streamed through Python's standard
zlib with a source-name gzip header. Some current Python builds link zlib-ng,
whose valid deflate stream differs. Running this stdlib-only helper with a
standard-zlib interpreter reproduces the pinned artifact without changing rows.
"""

from __future__ import annotations

import argparse
import csv
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import zlib


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def decompressed_sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with gzip.open(path, "rb") as source:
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


def recompress(
    source: Path,
    destination: Path,
    original_filename: str,
    gzip_mtime: int,
) -> dict:
    """Stream CSV rows into a deterministic gzip container and return its audit."""
    with gzip.open(source, "rt", encoding="utf-8", newline="") as handle:
        reader = csv.DictReader(handle)
        if reader.fieldnames is None:
            raise ValueError(f"{source} has no CSV header")
        fields = list(reader.fieldnames)
        rows = list(reader)
    destination.parent.mkdir(parents=True, exist_ok=True)
    temporary = destination.with_name(f".{destination.name}.tmp-{os.getpid()}")
    try:
        with temporary.open("wb") as raw:
            with gzip.GzipFile(
                filename=original_filename,
                mode="wb",
                compresslevel=9,
                fileobj=raw,
                mtime=gzip_mtime,
            ) as compressed:
                with io.TextIOWrapper(compressed, encoding="utf-8", newline="") as text:
                    writer = csv.DictWriter(text, fieldnames=fields)
                    writer.writeheader()
                    writer.writerows(rows)
            raw.flush()
            os.fsync(raw.fileno())
        os.replace(temporary, destination)
    finally:
        if temporary.exists():
            temporary.unlink()
    return {
        "rows": len(rows),
        "source_sha256": sha256(source),
        "decompressed_sha256": decompressed_sha256(source),
        "output_sha256": sha256(destination),
        "output_bytes": destination.stat().st_size,
        "gzip_filename": original_filename,
        "gzip_mtime": gzip_mtime,
        "zlib_version": zlib.ZLIB_VERSION,
        "zlib_runtime_version": zlib.ZLIB_RUNTIME_VERSION,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--original-filename", required=True)
    parser.add_argument("--gzip-mtime", type=int, required=True)
    parser.add_argument("--stats", type=Path)
    args = parser.parse_args()
    metadata = recompress(
        args.source, args.output, args.original_filename, args.gzip_mtime
    )
    if args.stats:
        atomic_json(args.stats, metadata)
    print(json.dumps(metadata, indent=2), flush=True)


if __name__ == "__main__":
    main()
