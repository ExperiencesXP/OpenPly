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

## Engine protocol and scores

One persistent Stockfish process is used, with at most two threads and 256-512 MiB hash. Every position receives `ucinewgame`. The before position is searched at depth 18 / MultiPV 3; the position after the played UCI is searched at depth 18 / MultiPV 1. Stockfish's own `d` command supplies the after-move FEN, avoiding a second chess-rules implementation.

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

Tests do not start Stockfish. They cover UCI parsing, sign conversion, sampling determinism and quotas, JSONL resume, terminal search handling, robust/raked calibration, Great gaps, and integrated reporting. Generated JSONL and JSON outputs live outside the repository and must not be committed.
