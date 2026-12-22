# Local chess.com parity evaluator

`local_eval.py` measures domain shift between chess.com's evaluations and local Stockfish using only the Python standard library. It reads the public `moves-with-context.csv.gz`; it does not use an owner's game as a fitting target and does not change grading defaults.

## Run

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-$HOME/.cache/openply/data}"
python tools/openply-parity/tools/local_eval.py run \
  --input "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --output "$OPENPLY_DATA/open-brilly-finder/local-eval-sample.jsonl" \
  --engine <path-to-stockfish> \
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
  --input "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --exclude "$OPENPLY_DATA/open-brilly-finder/local-eval-sample.jsonl" \
  --output "$OPENPLY_DATA/open-brilly-finder/local-eval-corpus.jsonl" \
  --engine <path-to-stockfish> \
  --threads 2 --hash-mb 256
```

The training seed is `20261126`. With the pinned input and completed diagnostic, it selects exactly 6,000 distinct `game_id+ply` rows from 931 games, disjoint from all 600 diagnostic rows. The 5,100 plain-class rows (85%) are allocated by largest-remainder rounding to the eligible corpus marginals: 2,349 Best, 1,082 Excellent, 461 Good, 379 Inaccuracy, 512 Mistake, 189 Blunder and 128 Miss. Fixed quotas retain 360 Great, 180 Brilliant, 180 Book and 180 Forced rows for later study. Every label is stratified over time class, rating bucket and tactical/quiet; the resulting sample has 3,390 quiet and 2,610 tactical rows rather than selecting only tactics.

The diagnostic already contains all 92 source rows below 1500 Elo, so the disjoint training profile contains none itself; the exclusion and low-rating coverage are audited in the sidecar. `local-eval-corpus-summary.json` records the profile, seed, exact label quotas, exclusion path/count, selection counts, and both full-corpus and eligible-corpus marginals for raking over labels, time classes, rating buckets and tactical/quiet. Analysis of the training file alone rakes to the eligible corpus; use both profiles together when full-corpus low-rating coverage matters.

Outputs are:

- `$OPENPLY_DATA/open-brilly-finder/local-eval-corpus.jsonl`
- `$OPENPLY_DATA/open-brilly-finder/local-eval-corpus-summary.json`

At the diagnostic's measured 692.779 seconds for 600 rows, 6,000 rows project to 6,927.79 seconds (roughly two hours); allow several hours under varying engine load. To resume after interruption, re-run exactly the same command. Completed keys are skipped, every new row is appended and `fsync`ed, and the sidecar is updated after every row. Malformed or duplicate rows fail closed before another engine search. The training output and `--exclude` diagnostic paths must differ, so the 600-row diagnostic cannot be appended to or overwritten by this profile.

## Engine protocol and scores

One persistent Stockfish process is used, with at most two threads and 256-512 MiB hash. Every position receives `ucinewgame`. The before position is searched at depth 18 / MultiPV 3; the position after the played UCI is searched at depth 18 / MultiPV 1. The joined dataset omits promotion suffixes from its four-character UCI values, so a played move whose SAN contains `=Q`, `=R`, `=B` or `=N` is normalised to the corresponding lowercase full UCI after checking its destination against SAN. The full UCI is used for Stockfish replay and played-line/best-UCI matching; the original dataset value is preserved separately as `dataset_uci` and inside `chesscom`. Stockfish's own `d` command supplies the after-move FEN, avoiding a second chess-rules implementation.

If Stockfish exits or closes a UCI stream unexpectedly, the diagnostic includes its return code. Cleanup tolerates broken or already-closed streams and cannot replace the active analysis exception. The runner closes and reaps the dead engine, starts a replacement, and retries the current row because records are appended only after both searches complete. It allows three consecutive restarts, resets that count after each durable row append, and fails with the current `game_id+ply` if Stockfish keeps dying. A failed attempt never skips the row or appends a duplicate.

UCI scores are side-to-move POV. They are negated when the FEN active colour is Black and all persisted `cp_white` and `mate_white` fields are White POV. Great gaps are converted back to mover POV only for best-minus-second subtraction. Mates map to +/-7000 cp for EP calculations, matching the current grading curve; mate rows are excluded from CP regressions and counted separately.

A `bestmove` with no scored PV is a legitimate terminal result, not an error. The row keeps `bestmove`, `status: terminal`, `terminal_reason: no_scored_pv`, its chess.com label, FEN, and context. If the before position itself is terminal, the after search is marked `status: not_searched`, `reason: before_position_terminal` instead of applying an impossible played move. Every engine process is sent `quit` and reaped on exit or failure.

## Analysis

```bash
python tools/openply-parity/tools/local_eval.py analyze \
  --input "$OPENPLY_DATA/open-brilly-finder/local-eval-sample.jsonl"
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

## What the public game and review data expose

The [Published Data API example](https://api.chess.com/pub/player/erik/games/2025/03)
returned 39 games with moves and clocks, including 38 pairs of game accuracy scores.
None of those PGNs contained move classifications or engine evaluations. A game accuracy
percentage cannot identify the grade of a particular move. This is a sample of a public
archive. The script below uses a different, versioned source.

The [published Game Review export](https://github.com/Dash1971/open-brilly-finder/blob/2b9ce539d27187beb23a8a7f785713da0e1e903f/studies/brilliant-exchange-2026-11-22/METHODS.md)
contains 77,696 played moves in 1,005 games. It comes from a signed-in review study.
The replay reads its archived CSV, with no account, cookies, or live review requests.

| Field | What we can recover |
| --- | --- |
| `game_id`, `ply`, `uci` | Join to PGN by game and one-based half-move. Check the move, keeping promotion suffixes from the PGN. |
| `chesscom_class` | Played label. Apply the repository's [Miss/Blunder mapping](../../../spec/grading/README.md) to this numeric-code source only. |
| `eval_cp_white`, `mate_white`, `depth` | Score after the move, positive for White. Use the preceding score for the position before the move and change sign for Black. Depth is missing on 16 rows. |
| `played_is_best` | The review's preferred move was played on 42,853 plies, including all 1,254 Brilliants. This says nothing about a local engine's ranking. |
| `best_uci`, `best_eval_cp_white`, `best_mate_white` | Populated on the other 34,843 plies. This is the preferred move when it differed. All 33,596 comparable centipawn scores matched the previous position's score. |

There is no second-best line for any of the reference Brilliants, no verified
sacrifice price and no reason code for a failed check. The alternative and exchange
diagnostics come from OpenPly. The data cannot establish Chess.com's internal cutoffs.

From the OpenPly root with Python 3.12 and `chess==1.11.2`, use a public checkout
containing commit `2b9ce539d27187beb23a8a7f785713da0e1e903f`.

```bash
git clone --filter=blob:none --no-checkout https://github.com/Dash1971/open-brilly-finder.git ../obf
python tools/openply-parity/tools/brilliant_evidence.py --obf ../obf
python tools/openply-parity/tools/brilliant_evidence.py --obf ../obf --split dev --out ../dev.json.gz
```

Omit the split for field coverage alone. For the extended sample, exclude the 191
historical holdouts and the 120 frozen development games. Check full move sequences for
duplicates. Split the remaining 694 games by FNV-1a-64 of `brilliant-v1:<game_id>`
modulo two, even for development. One game lacks a complete search. This leaves 339
development and 354 check games. Reserve `--split check` for one frozen comparison.
These games are disjoint for this experiment but contributed to earlier grading-14 research.

Use the initial Stockfish 19 smallnet lines before selective confirmations, depth 12
with a 500 ms cap. The export validates member digests, game identity, lengths, played
moves and legal PVs. Resource fields of zero stand for unknown thread and hash settings.
Keep this sample separate from the depth-18 Stockfish 18 fixtures.

## Where the recommended move ranks

Run from the repository root with the pinned open-brilly-finder
`studies/brilliant-exchange-2026-11-22/data/chesscom-review-moves.csv.gz`.
The report uses stored Stockfish lines and needs only the Python standard library.

```bash
python tools/openply-parity/tools/move_selection.py --moves "$MOVES"
python tools/openply-parity/tools/move_selection.py --moves "$MOVES" --heldout
```

Use the default development split for experiments. Reserve the second command
for reporting frozen choices. Both splits contain Brilliant-gallery games.
The tool verifies the source checksum, matches complete games by move sequence
and checks every ply and reference label. Promotion suffixes are unavailable
upstream, so comparisons use origin and destination only.

`explicit` counts positions with a recorded alternative. `inferred` uses the
played move when the source flags it as best, including Book. `rerankable`
counts references at ranks two and three. The two gap counts are cumulative,
measured from the first line in centipawns. Pairs involving mate are counted
separately. These are candidate counts. They do not predict the number of
grades that would improve by changing the ordering.

| Explicit alternatives | Plies | First | Second | Third | Absent | Within 10 cp at rank 2 or 3 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Development, 420 games | 14,912 | 9,399 | 2,806 | 1,052 | 1,655 | 2,109 |
| Held out, 191 games | 6,656 | 4,094 | 1,257 | 556 | 749 | 927 |

### Selective second search

Pass `--engine /path/to/stockfish` to compare two choices for the same sample.
The baseline always takes the first stored line. The experiment requests a
fresh depth-14, MultiPV 1 search only when the first two local scores are
within 10 cp. It keeps the original choice on mate scores, single lines and
larger gaps. The decision uses neither the reference nor the played move.
Each search starts from the stored FEN with one thread and 16 MiB hash.

```bash
python tools/openply-parity/tools/move_selection.py --moves "$MOVES" --engine "$SF"
```

The default sample reproduces the search sweep's first 764 positions from a
1,400-position draw without replacement (Python random seed 1618, fixture
order). Use `--sample` to change the number of plies. The full-split
`retry_plies` count estimates the number of second searches. The sampled
`selective` counts show how many first choices the second search fixed or
broke. This experiment measures move agreement only. It leaves grades and
the app's engine settings unchanged.

| Stockfish 18 sample | Plies | Searches | Before | After | Fixed | Broken |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Development | 764 | 267 | 524 | 531 | 48 | 41 |
| Held out | 764 | 275 | 502 | 539 | 70 | 33 |

The held-out sample was inspected during exploration. Validate the policy
on new games before drawing conclusions about production performance.

## Great versus Best

Replay the grading-16 classifier and two candidate rules on identical stored
engine lines. No external data or engine executable is needed.

```bash
python tools/openply-parity/tools/great_best.py --changes development.csv
python tools/openply-parity/tools/great_best.py --heldout --changes heldout.csv
```

The default run reports the two development fixtures separately and together.
The CSV lists only moves where a candidate disagrees with the original grade.
It records the game, ply, move, legal reply count, expected points (EP) for the
best and second lines, and the opportunity left by the opponent. Look up the
position and continuations in the corresponding frozen fixture by game and ply.

- **Save** allows the engine's first choice out of check to clear the routine
  evasion filter when the best line is below 0.90 EP and the next line loses
  strictly more than 0.20 EP relative to it. Recaptures, obvious captures and
  other exclusions still apply.
- **Conversion** blocks the opponent-error route to Great when the next
  line also scores above 0.83 EP. A move can still independently qualify as
  the only good move or by changing the outcome band.
- **Both** applies the two changes together. The replay checks every original
  prediction against the game grader before comparing candidates.

| Sample and rule | Great called Best | Best called Great | Fixed | Broken | Great F1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Development, 32,623 plies | 439 | 410 | — | — | 68.26% |
| Save | 410 | 420 | 29 | 10 | 69.31% |
| Conversion | 462 | 378 | 32 | 23 | 68.03% |
| Both | 433 | 388 | 61 | 33 | 69.11% |
| Held out, 14,904 plies | 215 | 179 | — | — | 66.10% |
| Save | 204 | 187 | 11 | 8 | 66.82% |
| Conversion | 230 | 174 | 5 | 15 | 64.82% |
| Both | 219 | 182 | 16 | 23 | 65.57% |

Fixed and broken count changes in exact agreement across all labels. A change
between two wrong labels counts toward neither. Both candidates were frozen
in 4745c6d before their held-out replay. These games were used in earlier
research and every game contains a Brilliant.

The `evasion` column requires another legal king reply for the Save exception. The `refined` column also excludes delivered checkmate and the only legal king move out of check from Great. See the [validation report](../../../docs/grading-17.md). The following results describe the original candidates. Save gained 23 labels on the 300-game
development fixture but lost four on the 120-game fixture. On the latter,
Qf4 (obf-dev-267, ply 39) is a correct promotion to Great,
while Qf2 (obf-dev-168, ply 39) becomes a false positive. Conversion lost ten
labels on the held-out games. The experiment changes only the Great criteria
during replay, leaving stored grades, classification history and the opening
book untouched.
