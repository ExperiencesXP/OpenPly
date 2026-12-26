# chess.com accuracy research tools

This directory tests whether chess.com's public per-game accuracies can provide weak supervision for OpenPly move classification. It uses only the official [Published-Data API](https://www.chess.com/news/view/published-data-api). It does not scrape the website, log in, call Game Review, or request new reviews.

## Data and licence

- Labels and matching PGN metadata come from the local `open-brilly-finder` export (`moves-with-context.csv.gz`, 1,005 games / 77,696 moves).
- Game records and accuracies come from `https://api.chess.com/pub/player/<user>/games/<year>/<month>`.
- The owner validation labels are `spec/parity/kjsdiweh/labels.json`; the actual public accuracies are White 87.47 and Black 75.17.
- API data belongs to chess.com and its users. It is stored locally for research. **No raw API data, archive cache, sampled PGN, or generated corpus is committed.** Generated files live under `$OPENPLY_DATA/chesscom-accuracy/`. `OPENPLY_DATA` defaults to `~/.cache/openply/data`.

## API etiquette

`fetch.py` and `sample_low_rated.py` share one client with these hard limits:

- official `/pub/` monthly archive endpoints only; no profile scraping;
- descriptive User-Agent: `OpenPly research (github.com/ExperiencesXP/OpenPly)`;
- strictly serial requests, with at least one second between request starts;
- atomic gzip cache of every successful archive response at `cache/archives/<user>/<year>/<month>.json.gz`; a cached month is never fetched again;
- exponential retry delays of 2, 4, 8, 16 and 32 seconds for 429, 5xx and transient transport/JSON failures, honouring `Retry-After` when numeric, then a clean error;
- only the fields needed for matching, sampling and evaluation are retained in normalized output;
- the persistent request counter is `cache/api-stats.json`.

## Phase 1: fetch and fit

Run from the repository root:

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-$HOME/.cache/openply/data}"
python tools/openply-accuracy/fetch.py \
  --csv "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --pgn "$OPENPLY_DATA/open-brilly-finder/pgn/studies_brilliant-selective-2026-11-06__seven-accounts-last-12-months-chesscom-brilliants.pgn" \
  --data-root "$OPENPLY_DATA/chesscom-accuracy"

python tools/openply-accuracy/fit_accuracy.py \
  --csv "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --accuracies "$OPENPLY_DATA/chesscom-accuracy/phase1-accuracies.jsonl.gz" \
  --owner-labels spec/parity/kjsdiweh/labels.json \
  --coverage "$OPENPLY_DATA/chesscom-accuracy/phase1-coverage.json" \
  --output "$OPENPLY_DATA/chesscom-accuracy/phase1-report.json" \
  --bootstrap 200 --gate-mae 2.0
```

The fetcher uses a deterministic greedy set cover over player-month archives. It retries a missing game through the other player's archive. It made **93 API requests** (87 primary archives, 6 fallback archives) and recorded **999 / 1,005 accuracies (99.403%)**. All 1,005 source games had PGN dates. Six IDs were absent from both players' public archives; there were no HTTP failures:

`164075952136`, `165349702972`, `166699653212`, `173820532932`, `186312822844`, `186314657416`.

### Model and gate result

Each observation is one side of one game. Features are the side's per-class move proportions. Candidate variants include/exclude Book and Forced, exclude the first 10 or 20 plies, and add repeated-blunder and mate-distance terms. Fitting uses bounded least squares (class scores 0–100, no intercept). Five-fold cross-validation splits by SHA-256 of game ID, keeping both sides of a game together. Uncertainty is a 200-resample whole-game cluster bootstrap.

| Variant | Held-out MAE | RMSE | R² |
| --- | ---: | ---: | ---: |
| all classes | 4.4292 | 5.6925 | 0.7278 |
| exclude Forced | 4.4571 | 5.7300 | 0.7242 |
| exclude Book + Forced | 4.6855 | 6.0610 | 0.6914 |
| exclude Book + Forced + first 10 plies | 4.9244 | 6.3739 | 0.6587 |
| exclude Book + Forced + first 20 plies | 5.5284 | 7.1696 | 0.5684 |
| exclude Forced + adjustments | **4.4215** | **5.6932** | **0.7277** |
| exclude Book + Forced + adjustments | 4.6574 | 6.0181 | 0.6957 |
| exclude Book + Forced + first 10 + adjustments | 4.9037 | 6.3393 | 0.6624 |

The selected model excludes Forced and includes both adjustment terms. Its fitted values below are empirical estimates, not chess.com's unpublished official table. Intervals are whole-game bootstrap 95% intervals.

| Class | Score | 95% interval |
| --- | ---: | ---: |
| Best | 99.87 | 98.56–100.00 |
| Excellent | 84.75 | 82.76–87.22 |
| Good | 80.00 | 74.71–85.04 |
| Inaccuracy | 63.65 | 58.43–70.35 |
| Mistake | 13.05 | 9.31–15.96 |
| Blunder | 0.00 | 0.00–16.85 |
| Miss | 0.00 | 0.00–0.00 |
| Book | 98.43 | 95.67–100.00 |
| Forced | excluded | — |
| Great | 88.44 | 83.31–93.53 |
| Brilliant | 100.00 | 97.52–100.00 |

Repeated-blunder adjustment: **−19.53** points per normalized extra blunder (95% interval −46.48 to −10.59). Mate-distance adjustment: **−8.31** (95% interval −13.68 to −3.21).

On the separate owner game, predicted White accuracy is **89.2386** versus **87.47** actual (absolute error 1.7686); predicted Black accuracy is **77.8874** versus **75.17** actual (absolute error 2.7174).

**Historical class-model gate: FAIL.** Held-out MAE 4.4215 exceeds the brief's original 2.0-point threshold. The class-only model is retained as a negative result, not as the Phase 2 calibration. Full machine-readable class results are in `phase1-report.json` outside git.

### Continuous model and revised gate

The approved replacement uses chess.com's own per-move evaluations rather than quantizing them into class counts. For each non-forced move it computes Lichess win-probability loss in mover POV (cp clamped to ±1000, mate at ±1000), converts it with `103.1668*exp(-4.354*loss)-3.1669`, and takes the side's arithmetic mean. An engine-best played move reuses its played evaluation as `before`, giving zero loss. See [R10](../../research/R10-chesscom-accuracy-signal.md) for sources, derivation and caveats.

```bash
python tools/openply-accuracy/fit_continuous.py \
  --csv "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --accuracies "$OPENPLY_DATA/chesscom-accuracy/phase1-accuracies.jsonl.gz" \
  --output "$OPENPLY_DATA/chesscom-accuracy/continuous-report.json" \
  --bootstrap 500
```

The stdlib-only port uses deterministic SHA-256 game folds and reproduces the parent's measurements within 0.01:

| Model | Intercept | Move-accuracy slope | Rating / 100 Elo | In-sample MAE | 5-fold game-grouped CV MAE |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline | -111.846 | 2.1119 | — | 2.146 | 2.149 (parent: 2.148) |
| + mover rating | -106.674 | 2.0541 | +0.2282 | 2.085 | **2.089** |

The rating effect has a 95% whole-game cluster-bootstrap interval of **+0.177 to +0.280** accuracy points per 100 Elo (500 resamples). Baseline mean residuals are -0.726 below 2600, -0.021 at 2600–2899 and +0.510 at 2900+; correlation with rating is +0.214. Time-class residuals are +0.350 blitz, -0.208 bullet and -0.252 rapid.

**Revised gate: PASS.** The objective is band-mean residual estimation, not a 2.0-point per-game prediction guarantee. The baseline CV RMSE is 2.769 points, so 100 games per band targets a standard error near 0.2 points. Accuracy follows a Lichess-like curve: its rating dependence is evidence about the shared EP model, **not proof of the label curve's rating dependence**. Owner-labelled games remain the validation target.

## Phase 2 commands (revised gate passed; resume instructions)

Use Python 3.11 or newer. Install the board-replay dependency with `python -m pip install python-chess==1.999 chess==1.11.2` (`python-chess` 1.999 is a shim; pinning `chess` keeps replay reproducible), then run the sampler and evaluator.

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-$HOME/.cache/openply/data}"
DATA="$OPENPLY_DATA/chesscom-accuracy"
python tools/openply-accuracy/sample_low_rated.py sample \
  --data-root "$DATA" --seed-month 2026-11 --target 100 --cap 3 \
  --seed 20261126 --max-archives 500 --import-dir "$DATA/import-pgn"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/rust/openply}"
cargo run --release -p openply-parity -- import "$DATA/import-pgn" --out "$DATA/corpus"
python tools/openply-accuracy/sample_low_rated.py finalize \
  --selected "$DATA/phase2-selected.jsonl.gz" --corpus "$DATA/corpus"

cargo build --release -p openply-parity
python tools/openply-accuracy/evaluate.py \
  --corpus "$DATA/corpus" \
  --parity-bin "$CARGO_TARGET_DIR/release/openply-parity" \
  --engine <path-to-stockfish> \
  --work-root "$DATA/eval-work" --depth 18 --multipv 3 --threads 2 --limit 3
```

The sampler snowballs from ExperiencePoint's November 2026 opponents and their opponents, deduplicates games and players, excludes every ExperiencePoint game, saves owner-reviewed games separately, and enforces rapid/blitz, rated, at least 20 plies, seven rating bands and a three-game/player cap. Selection order is deterministic from seed `20261126`; each game can serve both players' rating bands. Raw owner and selected records are gzip JSONL.

The generic parity importer requires label discovery and emits empty labels. `finalize` removes `labels.json`, `labels.txt` and the duplicate `source.pgn`, leaving `game.json` plus `accuracy.json`. `evaluate.py` stages one game at a time with a temporary empty discovery stub, invokes the unchanged `openply-parity eval`, atomically moves each completed `evals.json` into the real corpus, and deletes staging. **To resume the full evaluation, rerun the last command without `--limit 3`.** The evaluator replays each game and verifies its position sequence, search depth, legal MultiPV lines, thread count and engine binary fingerprint before reusing a result. Files created before request metadata was recorded are refreshed once. A failed refresh preserves the previous file. Each `openply-parity eval` call gets `--timeout` seconds (default 3600); a game that runs longer is killed, counted as a failure and retried once like any other. After retries, exit code 1 means at least one requested game still failed; the summary lists those games.

### Achieved Phase 2 sample (2026-11-26)

The run exhausted `--max-archives 500` without HTTP failures and did not relax any eligibility rule. It found 11,001 reviewed candidate games, of which 8,357 were eligible, and selected **482 distinct games from 730 players**. The independent import check confirmed the three-game/player cap, unique IDs, rated rapid/blitz standard chess of at least 20 plies, and owner exclusion. All 482 folders contain `game.json` and `accuracy.json`; all 482 imported successfully.

| Mover rating band | Games | In-band sides (White + Black = total) |
| --- | ---: | ---: |
| 100–499 | 100 | 93 + 95 = 188 |
| 500–799 | 129 | 108 + 101 = 209 |
| 800–1099 | 100 | 70 + 80 = 150 |
| 1100–1399 | 149 | 122 + 118 = 240 |
| 1400–1699 | 100 | 75 + 76 = 151 |
| 1700–1999 | **12 / 100** | 9 + 6 = 15 |
| 2000–2299 | **7 / 100** | 5 + 6 = 11 |

A game can serve both players' bands, so 500–799 and 1100–1399 exceed the 100-game target when a game needed by another band also lands there. The two highest bands could not be filled within the archive cap and are reported as deficits. The separate `owner-reviewed.jsonl.gz` contains **32** owner games. Phase 2 made **500 new API requests** (593 cumulative including Phase 1), with no cache hits in this run and no failures. Exact sampling metadata is in `phase2-sample-summary.json`; the corpus manifest is `phase2-corpus-summary.json`.

### Analyze the completed corpus

`analyze_corpus.py` applies the fixed Phase 1 baseline calibration to local evaluations and reports every side plus residual means and whole-game-bootstrap 95% intervals by rating band and time class. It uses the played position's evaluation in mover POV, treats one pre-move MultiPV line as a forced move, handles terminal mate/draw positions, and reuses the played evaluation for engine-best moves. Local Stockfish and chess.com evaluations differ, so the caveat in R10 still applies.

```bash
python tools/openply-accuracy/analyze_corpus.py \
  --corpus "$DATA/corpus" \
  --model-report "$DATA/continuous-report.json" \
  --output "$DATA/corpus-analysis.json" --bootstrap 500
```

The default refuses any missing `evals.json`. `--allow-partial` exists only for a tiny smoke test and marks the output `partial: true`; do not report partial output as a corpus result. The analyzer's synthetic tests cover POV conversion, mate handling, forced exclusion, residual groups, bootstrap intervals and the partial-data guard.

## Compare the shipped accuracies

`reference.py` grades a completed corpus with OpenPly and compares both accuracy methods with Chess.com's numbers.
`--fit` searches the three constants of the Chess.com-style formula. Keep held-out games away from it. Results are in
[the report](../../docs/accuracy-chesscom.md).

```bash
cargo build --release -p openply-parity --example accuracy_replay
python tools/openply-accuracy/reference.py "$DATA/corpus" \
  --replay "$CARGO_TARGET_DIR/release/examples/accuracy_replay"
```

## Tests

```bash
python -m unittest discover -s tools/openply-accuracy/tests
```

Tests are offline `unittest` suites covering API parsing, cache skip, retry schedule, game-ID matching, PGN month joins, synthetic label-to-accuracy fitting, continuous mover-POV scoring, mate clamping, forced-move exclusion, affine and rating-term fits, deterministic game-grouped CV, residual tables, whole-game bootstrap intervals, rating bands, PGN ply counts, sampling determinism, per-player caps and owner exclusion.
