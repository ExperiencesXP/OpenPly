# Local chess.com parity evaluator

`local_eval.py` measures domain shift between chess.com's evaluations and local Stockfish using only the Python standard library. It reads the public `moves-with-context.csv.gz`; it does not use an owner's game as a fitting target and does not change grading defaults.

## Run

```bash
python tools/openply-parity/tools/local_eval.py run \
  --input C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/moves-with-context.csv.gz \
  --output C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-sample.jsonl \
  --engine C:/Chess/stockfish/stockfish/stockfish-windows-x86-64-universal.exe \
  --threads 2 --hash-mb 256
```

The sampler uses seed `20261125` and selects 600 distinct `game_id+ply` rows:

- all 92 rows with mover rating below 1500;
- 96 Great and 60 Brilliant rows;
- one distinct Best control per Great, greedily matched by chess.com mover evaluation (hardest-to-match first);
- fixed label quotas filled to 600 by seeded round-robin over time-class, rating-bucket, and tactical/quiet strata.

Tactical means `is_capture=1` or `is_check=1`; all other rows are quiet. Great, Brilliant, rapid, and low-rating rows are deliberately enriched. The analysis therefore reports both unweighted fits and fits raked to the public corpus's label, time-class, rating-bucket, and tactical marginals. The exact selection rule and all counts are stored in `local-eval-sample-summary.json`.

Re-running the same command resumes by `game_id+ply`. Each completed row is appended and `fsync`ed before the atomic summary update. Existing rows are never reanalysed. Malformed or duplicate JSONL rows fail closed rather than being skipped.

## 6,000-row training corpus

Use the `training` profile to extend the diagnostic into a larger local-engine training set without reusing any of its positions:

```bash
python tools/openply-parity/tools/local_eval.py run \
  --profile training \
  --input C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/moves-with-context.csv.gz \
  --exclude C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-sample.jsonl \
  --output C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-corpus.jsonl \
  --engine C:/Chess/stockfish/stockfish/stockfish-windows-x86-64-universal.exe \
  --threads 2 --hash-mb 256
```

The training seed is `20261126`. With the pinned input and completed diagnostic, it selects exactly 6,000 distinct `game_id+ply` rows from 931 games, disjoint from all 600 diagnostic rows. The 5,100 plain-class rows (85%) are allocated by largest-remainder rounding to the eligible corpus marginals: 2,349 Best, 1,082 Excellent, 461 Good, 379 Inaccuracy, 512 Mistake, 189 Blunder and 128 Miss. Fixed quotas retain 360 Great, 180 Brilliant, 180 Book and 180 Forced rows for later study. Every label is stratified over time class, rating bucket and tactical/quiet; the resulting sample has 3,390 quiet and 2,610 tactical rows rather than selecting only tactics.

The diagnostic already contains all 92 source rows below 1500 Elo, so the disjoint training profile contains none itself; the exclusion and low-rating coverage are audited in the sidecar. `local-eval-corpus-summary.json` records the profile, seed, exact label quotas, exclusion path/count, selection counts, and both full-corpus and eligible-corpus marginals for raking over labels, time classes, rating buckets and tactical/quiet. Analysis of the training file alone rakes to the eligible corpus; use both profiles together when full-corpus low-rating coverage matters.

Outputs are:

- `C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-corpus.jsonl`
- `C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-corpus-summary.json`

At the diagnostic's measured 692.779 seconds for 600 rows, 6,000 rows project to 6,927.79 seconds (roughly two hours); allow several hours under varying engine load. To resume after interruption, re-run exactly the same command. Completed keys are skipped, every new row is appended and `fsync`ed, and the sidecar is updated after every row. Malformed or duplicate rows fail closed before another engine search. The training output and `--exclude` diagnostic paths must differ, so the 600-row diagnostic cannot be appended to or overwritten by this profile.

## Engine protocol and scores

One persistent Stockfish process is used, with at most two threads and 256-512 MiB hash. Every position receives `ucinewgame`. The before position is searched at depth 18 / MultiPV 3; the position after the played UCI is searched at depth 18 / MultiPV 1. The joined dataset omits promotion suffixes from its four-character UCI values, so a played move whose SAN contains `=Q`, `=R`, `=B` or `=N` is normalised to the corresponding lowercase full UCI after checking its destination against SAN. The full UCI is used for Stockfish replay and played-line/best-UCI matching; the original dataset value is preserved separately as `dataset_uci` and inside `chesscom`. Stockfish's own `d` command supplies the after-move FEN, avoiding a second chess-rules implementation.

If Stockfish exits or closes a UCI stream unexpectedly, the diagnostic includes its return code. Cleanup tolerates broken or already-closed streams and cannot replace the active analysis exception. The runner closes and reaps the dead engine, starts a replacement, and retries the current row because records are appended only after both searches complete. It allows three consecutive restarts, resets that count after each durable row append, and fails with the current `game_id+ply` if Stockfish keeps dying. A failed attempt never skips the row or appends a duplicate.

UCI scores are side-to-move POV. They are negated when the FEN active colour is Black and all persisted `cp_white` and `mate_white` fields are White POV. Great gaps are converted back to mover POV only for best-minus-second subtraction. Mates map to +/-7000 cp for EP calculations, matching the current grading curve; mate rows are excluded from CP regressions and counted separately.

A `bestmove` with no scored PV is a legitimate terminal result, not an error. The row keeps `bestmove`, `status: terminal`, `terminal_reason: no_scored_pv`, its chess.com label, FEN, and context. If the before position itself is terminal, the after search is marked `status: not_searched`, `reason: before_position_terminal` instead of applying an impossible played move. Every engine process is sent `quit` and reaped on exit or failure.

## Analysis

```bash
python tools/openply-parity/tools/local_eval.py analyze \
  --input C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-sample.jsonl
```

This writes `local-eval-sample-analysis.json` beside the JSONL and summary. The report contains:

- OLS and Theil-Sen fits in the direction `chesscom_cp = slope * local_cp + intercept_cp`;
- raw absolute local-vs-chess.com error separately from fitted residual error, overall and by eval bucket and tactical/quiet;
- exact and top-three best-UCI agreement, deriving chess.com's best from the played UCI when `played_is_best=1`;
- CP and EP second-best gap distributions for Great versus eval-matched Best controls;
- confusion counts for the current 0.10 EP gap-only rule and candidate threshold sweeps;
- preliminary, low-confidence recommendations with sample sizes and effective raked sample size.

The Great threshold is evaluated alone, not presented as the complete Great classifier. No confidence intervals are claimed: positions within a game are correlated, engine/depth conditions differ from chess.com, and independent validation is still required.

## Tests

```bash
python -m unittest tools/openply-parity/tools/test_local_eval.py -v
```

Tests do not start Stockfish. They cover UCI parsing, sign conversion, diagnostic and training sampling determinism and quotas, 6,000-row disjointness and class coverage, low-rating preservation, JSONL append/fsync and resume, malformed/duplicate fail-closed handling, diagnostic overwrite protection, terminal search handling, promotion UCI normalisation and replay, Stockfish EOF diagnostics, safe cleanup and bounded same-row restart, robust/raked calibration, Great gaps, and integrated reporting. Generated JSONL and JSON outputs live outside the repository and must not be committed.
