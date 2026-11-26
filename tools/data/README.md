# Reproducible research-data rebuild

`rebuild.py` recreates the public OpenPly research inputs outside git. It is serial, resumable and
idempotent: verified downloads and the chess.com archive cache are reused, and rerunning a stage
continues from those caches. Raw API data, PGNs and generated corpora stay under `OPENPLY_DATA`.

## Layout and setup

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-D:/dev/.cache/openply/data}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-D:/dev/.cache/rust/openply}"
python tools/data/rebuild.py --stage setup
```

The default data root is `D:/dev/.cache/openply/data`. The setup stage creates the join-only virtual
environment beside it at `D:/dev/.cache/openply/venv` and installs pinned `python-chess` packages.
Use that interpreter for `tools/openply-ml/obf_join.py`; the other research scripts continue to use
system Python. Every Cargo child receives the D: `CARGO_TARGET_DIR` above.

## Rebuild stages

Run everything in dependency order:

```bash
python tools/data/rebuild.py --stage all
```

Or resume one stage (its prerequisites run first and use the existing caches):

```bash
python tools/data/rebuild.py --stage obf
python tools/data/rebuild.py --stage phase1
python tools/data/rebuild.py --stage phase2
```

### 1. open-brilly-finder

Source: [Dash1971/open-brilly-finder](https://github.com/Dash1971/open-brilly-finder), **AGPL-3.0**.
The downloader uses the two upstream `HEAD` URLs and verifies content before use:

- `chesscom-review-moves.csv.gz`: SHA-256
  `a8976aa660fe437ea7e47415bc94eaf17109865f755b3464d501ef5a805d33c0`.
- `seven-accounts-last-12-months-chesscom-brilliants.pgn`: SHA-256
  `0089e8896924a5a370d7213f3336dd1a72f7d6ec9e1449ff8117917d3d2442df` (the source PGN recorded
  by the original join audit).
- `moves-with-context.csv.gz`: expected SHA-256
  `6edaf4f9034fd21824059c9873203e3ea8754b4866a784597689edfef8423c22`.

`tools/openply-ml/obf_join.py join` ports the original replay join and atomic audit. Its own gzip
header uses `--gzip-mtime 0` by default so identical rows are byte-reproducible. The historical
pinned artifact additionally depends on standard-zlib stream chunking, its original gzip filename
and its original timestamp (`1795619543`, `2026-11-25T16:12:23+01:00`). Current Python 3.14 builds
using zlib-ng produce a different valid stream, so `rebuild.py` writes a deterministic intermediate
and then runs `tools/data/recompress_gzip.py` with `py -3.12` (standard zlib on this worker). Use
`--gzip-python /path/to/python` to select another standard-zlib interpreter. This compatibility
step changes only the gzip container, never a CSV row; the recovered hash is the original pinned
SHA-256 above.

`obf_join.py verify` independently replays every stored FEN chain, UCI/SAN pair, capture/check flag,
time class, rating parity and previous-class link. The pipeline fails closed on a source, join or
verification mismatch and leaves the audit/output available for diagnosis. The main `join-stats.json`
records both the replay audit and the compressor/zlib provenance.

### 2. chess.com accuracy phases

Phase 1 runs `fetch.py` and `fit_continuous.py --bootstrap 500`. Phase 2 uses the recorded sample
arguments: seed month `2026-11`, target `100`, per-player cap `3`, seed `20261126`, archive cap `500`.
It then imports and finalizes the selected corpus. The existing tools retain the official-API-only,
serial, cached, one-request-per-second policy and the User-Agent
`OpenPly research (github.com/ExperiencesXP/OpenPly)`. Public archives can grow, so newly sampled
counts are reported rather than forced to the historical 482 games.

### Tests

```bash
python -m unittest discover -s tools/data/tests -v
python -m unittest discover -s tools/openply-ml/tests -v
D:/dev/.cache/openply/venv/Scripts/python.exe \
  -m unittest discover -s tools/openply-ml/tests -p 'test_obf_join.py' -v
```

The orchestrator tests use temporary directories and loopback fake responses. Join tests use a
synthetic one-game PGN and never read the real default path. The system-Python ML suite skips the
join tests when `python-chess` is absent; the join venv executes them fully.

## Deferred local-engine corpus (do not start during a data rebuild)

The 6,000-row local-evaluation corpus is intentionally **not** part of `rebuild.py`; it takes hours
of Stockfish time. After both the 600-row diagnostic and the joined input exist, its resumable command
is:

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-D:/dev/.cache/openply/data}"
python tools/openply-parity/tools/local_eval.py run \
  --profile training \
  --input "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --exclude "$OPENPLY_DATA/open-brilly-finder/local-eval-sample.jsonl" \
  --output "$OPENPLY_DATA/open-brilly-finder/local-eval-corpus.jsonl" \
  --engine C:/Chess/stockfish/stockfish/stockfish-windows-x86-64-universal.exe \
  --threads 2 --hash-mb 256
```

Run at most one long Stockfish job at a time, with at most two threads per engine process. Rerun the
identical command to resume; completed `game_id+ply` keys are skipped and appended rows are `fsync`ed.
