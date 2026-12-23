# Grading 17 move trials

## Freeze

Select on the 420 development games (32,623 labels) at `bd18b6c`. Keep the
191 benchmark games for regression only. Replay each change separately from
the same saved lines with the default settings. Leave the EP bands alone.

| Trial | Hypothesis | Development F1 (%) | Exact matches out of 32,623 |
| --- | --- | --- | ---: |
| Baseline | Grading 17 including #170 | | 22,914 |
| threat | Credit a near-best non-capture that ignores a newly attacked piece. Exclude promotions, repeat offers and declined decoys. | Brilliant 82.342 → 83.019 | 22,921 |
| shared | In an already lost position, skip the material penalty when the best line sheds at least as much. | Mistake 65.412 → 65.884 | 22,941 |
| damage | Remove the previous gift when the reply and answer leave a deficit that the best line avoids over those three plies. | Miss 67.125 → 67.205, Blunder 67.302 → 68.979 | 22,932 |

Require a strict F1 gain for the target on both development and fresh games,
with no other class losing more than 0.5 percentage points on either.
The smallest F1 change for another class in development was zero. Treat
absent classes and unchanged predictions as insufficient evidence of a gain.

Use the two historical ChessProfessor transcripts for a fresh all-class
check. Separately check Brilliant on the reviewed Master 19 sample games
and the covered classes on the two eloholic games below 1500. A partial
review cannot certify the other classes. Exclude overlap with prior games.
Use Stockfish 18 AVX2, one thread, MultiPV 3 and 128 MiB hash cleared per
game, 100,000 nodes per position on the small panels and 20,000 on the
larger binary panel. Score the frozen predictions once. Do not select
variants on these games.

## What changed

With both changes together, exact matches increase from 22,914 to 22,948
of 32,623 in development and from 10,211 to 10,229 of 14,904 on the
benchmark. The changes affect separate moves. The replay checks every
combined prediction against the frozen trials. Miss and Blunder stay
unchanged.

### Brilliant for ignoring a new threat

Keep **threat**. When the opponent has just attacked a piece, the mover
can leave it hanging and play a near-best move elsewhere. Require a
non-capture, no promotion, the previous board and the usual safety and
sacrifice checks. A piece left loose twice still earns no repeat credit.

| Games | Brilliant hits / calls / references before → after | Brilliant F1 (%) |
| --- | --- | --- |
| 420 development | 429 / 512 / 530 → 440 / 530 / 530 | 82.342 → 83.019 |
| 191 benchmark | 191 / 226 / 239 → 195 / 231 / 239 | 82.151 → 82.979 |
| 150 fresh with Brilliant records | 89 / 133 / 108 → 92 / 139 / 108 | 73.859 → 74.494 |

Of the 498 Master 19 sample games, 87 have sequence-checked badges
and 63 have a record of zero Brilliants. Exclude the 348 unchecked
games. The checked games were selected partly for another detector’s
awards. These results apply only to the 13,160 checked plies.
All six changes came from Excellent, three correct and three extra
Brilliants. The precise Excellent F1 is unknown. Even if all three
extra calls removed correct Excellents, losing three hits out of
1,747 calls costs at most 100 × 6 / 1,747 = 0.344 F1 points. The
denominator also shrinks, which can only help. No other class changes.
On the two complete historical games the trial leaves Brilliant at one
hit from two calls and two references. It changes no low-rated move.

### Mistake when both lines lose material

Keep **shared**. A move in an already lost position can cost a piece and
barely change expected points (EP). Grading 16 treated that as a Mistake.
Sometimes the engine's first choice costs just as much. Below 0.05 EP,
check the existing seven-ply material window on both lines before
applying that extra penalty. If the best line loses at least as much, use
the ordinary band. If the best line loses less or supplies no reply, keep
the previous rule. The comparison uses the stored lines and the same
starting board. It needs no new search.

| Games | Mistake hits / calls / references before → after | Mistake F1 (%) | All exact matches |
| --- | --- | --- | --- |
| 420 development | 1,911 / 3,043 / 2,800 → 1,880 / 2,907 / 2,800 | 65.412 → 65.884 | 22,914 → 22,941 of 32,623 |
| 191 benchmark | 779 / 1,303 / 1,197 → 760 / 1,221 / 1,197 | 62.320 → 62.862 | 10,211 → 10,225 of 14,904 |
| 2 fresh complete | 4 / 17 / 9 → 4 / 16 / 9 | 30.769 → 32.000 | 105 → 106 of 193 |

On the benchmark, 44 changed positions had the same material cost on
both lines and 38 lost more in the best line. Of the 82 Mistakes removed,
33 became exact matches (31 Excellent and two Good), 19 lost a correct
Mistake and 30 still missed their label. Precision rises from 59.8% to
62.2% while recall falls from 65.1% to 63.5%. Material that disappears
in both lines need not be the same material or equally important.
Excellent and Good F1 rise on development and the benchmark. On the
complete fresh games only Excellent changes alongside Mistake, from
34.211% to 36.364%. No other class loses F1 on any of these panels.

The entire gain on the complete fresh panel is **63.Ke2** in Saint-Amant–Staunton. Both the
move played and the engine's 63.h7 lose the d6 and h6 pawns. A shorter
best line that shows only the h-pawn falling leaves the Mistake in place
in the Rust test. These two historical games have unknown ratings and
very few errors. One correction gives little evidence about other games.

### Below 1500

The two fresh games with both players below 1500 (1314–1383) have 106
plies. Each export lists the classes it covers. Both cover Mistake,
Blunder and Brilliant. Only the 37-ply game covers Miss. Count unmarked
moves as negatives only for covered classes.

| Class | Reference | Hits | Calls before → after | F1 before → after |
| --- | ---: | ---: | ---: | ---: |
| Mistake | 8 | 3 | 9 → 6 | 35.29% → 42.86% |
| Blunder | 2 | 1 | 1 → 1 | 66.67% → 66.67% |
| Miss | 1 | 1 | 1 → 1 | 100% → 100% |
| Brilliant | 0 | 0 | 0 → 0 | undefined |

Three extra Mistakes disappear. These partial reviews cannot tell us
whether the replacement labels are right. Neither development nor the
benchmark has a complete game with both ratings below 1500.

## Diagnosing the benchmark

The [audit](../tools/openply-parity/tools/grading_trials.py) joins the
pinned review table to all 14,904 pre-change predictions. The rows below
are the twelve directions singled out in the lane brief. Each disagreement
gets one starting point for investigation. The columns are proxies, since
the reference grader's internal decisions are unavailable.

| Reference → grading 17 before this change | Engine | Threshold | Chess fact |
| --- | ---: | ---: | ---: |
| Brilliant → Best | 0 | 4 | 15 |
| Brilliant → Excellent | 1 | 0 | 13 |
| Best → Brilliant | 3 | 0 | 14 |
| Mistake → Inaccuracy | 131 | 6 | 0 |
| Inaccuracy → Mistake | 163 | 1 | 6 |
| Excellent → Mistake | 19 | 0 | 107 |
| Miss → Mistake | 11 | 63 | 0 |
| Mistake → Miss | 42 | 17 | 0 |
| Inaccuracy → Miss | 55 | 0 | 0 |
| Blunder → Mistake | 14 | 2 | 24 |
| Mistake → Blunder | 28 | 1 | 47 |
| Blunder → Miss | 0 | 30 | 0 |

- For Brilliant, inspect a vetoed sacrifice first, then disagreement
  about whether the move was first choice. Extra offers with matching
  first-choice evidence go to chess facts. Other vetoes go to thresholds.
- For errors, look for a mate discrepancy, then a material penalty
  overriding a small loss. Compare the reference and local losses on
  either side of the relevant EP boundary (0.20 for Mistake versus
  Blunder, 0.10 otherwise), including the opponent's gift for Miss.
  Reference evaluations use the measured Chess.com curve directly.
- When both losses exceed 0.20, inspect material for Mistake versus
  Blunder. The remaining threshold group includes the gift allowance,
  position floor and mate table. Agreement on a band cannot rule out
  differences in the underlying searches.

## Trials left out

- **damage** gained 18 exact matches in development and two on the
  benchmark. Benchmark Miss F1 rose from 67.547% to 67.713% and Blunder
  from 70.492% to 71.061%. It changed no fresh complete or low-rated
  move. The complete games had zero reference Misses and Blunders.
  The three covered positives below 1500 cannot establish a gain.
- In development, rejecting every late single-pawn loss as a Blunder
  gained 24 exact matches but lost 1.57 points of Blunder F1. Extending
  the material comparison beyond already lost positions and subtracting
  the best line's cost lost 0.06 points of Mistake F1. Allowing direct
  offers offset by an immediate gain lost 0.25 points of Brilliant F1.
  Repeated offers still fail the existing no-repeat requirement.

## Reproduction

The candidates were frozen at `a0c1997` before scoring the fresh panels.
Counts here predate the [later loss rules](grading-17-errors.md).
The current example reconstructs the earlier classifier inputs and
checks the shipped predictions. From the repository root with the
[Python test dependencies](../tools/ci/requirements.txt) installed, run

```sh
cargo build --locked --release -p openply-parity --bin openply-parity --example grading_trials
cargo build --locked --release -p openply-analysis --example parity_sweep
python3 tools/openply-parity/tools/grading_trials.py
python3 tools/openply-parity/tools/grading_trials.py --benchmark
python3 tools/openply-parity/tools/benchmark.py --check
```

The optional external comparison uses local research inputs. No source
data or engine is bundled. The [validation script](../tools/openply-parity/tools/grading_validation.py)
pins the SHA-256 of each file. Put these files in `$INPUTS` outside the checkout.

- From [open-brilly-finder](https://github.com/Dash1971/open-brilly-finder/tree/2b9ce539d27187beb23a8a7f785713da0e1e903f),
  use `data/master-19/sample-games.pgn.gz` and `sample-moves.csv.gz` from
  that directory. For prior games use
  `studies/brilliant-exchange-2026-11-22/data/chesscom-review-moves.csv.gz`
  and `studies/brilliant-training-2026-11-03/data/games.jsonl.gz`.
- From [ChessProfessor](https://github.com/carlopognant-spec/ChessProfessor/tree/6004046e4d3b571790270c5dc71da340035959ff/Partite/Confermate/Storiche),
  use both historical `riferimento.json` files, each renamed to its
  parent directory name plus `.json`. These games were excluded from
  the earlier below-1500 collection. Verify every SAN and ply.
- From [eloholic](https://github.com/isharghura/eloholic/tree/52deee1b871c3e7bffa1bdabef19793db054efc9/src/analysis/benchmark-labels),
  use the two dated JSON files. These games postdate the earlier
  low-rated samples.

Check IDs when present and the first 30 plies (origin and destination)
against the 1,344 earlier open-brilly-finder games and across panels.
Players and individual positions can recur. Use a new work directory
and the [pinned Stockfish binary](../tools/openply-parity/tools/under1500_run.py).
Only the engine step searches positions. Omit it for subsequent replays.

```sh
python3 tools/openply-parity/tools/grading_trials.py --audit "$INPUTS/chesscom-review-moves.csv.gz"
python3 tools/openply-parity/tools/grading_validation.py "$WORK" --prepare "$INPUTS"
python3 tools/openply-parity/tools/grading_validation.py "$WORK" --engine "$STOCKFISH"
python3 tools/openply-parity/tools/grading_validation.py "$WORK"
```
