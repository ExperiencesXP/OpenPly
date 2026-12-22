# Grading-15 evaluation

[Grading-16](grading-16.md) has since changed the curve, the ties and the rating slope, and
[grading-17](grading-17.md) replaced the curve with a measured one.

**Keep the grading-14 curve core and loss bands.** Grading-15 leaves the 125 cp core and the
0.02 / 0.05 / 0.10 / 0.20 bands alone. It changes the
[mating sacrifice rule](review-spec.md#36-brilliant-moves-openply-grading-15)
([experiments](grading-15-brilliant.md)) and, after this report, the
[rules around the bands and the rating slope](grading-15-weak-classes.md).
This report covers the earlier curve and band experiments. Its figures and its
0.07 slope describe the grader before those rules.

The original draft detected 109 of 194 Blunders on
development, down from 147, and reduced Inaccuracy F1. The single frozen alternative
kept all three gates but dropped below the repository's 75% calibration floor.
There was no further tuning after the freeze. The explanation and retry fixes
carry forward independently.

The [under-1500 follow-up](grading-15-under1500.md) reached the same decision
with new games. Its narrower Good band improved Inaccuracy F1 on five reserved
games but failed calibration. The results below cover the earlier samples.

Why Not previously graded the loss on the display curve. From equality at 2300,
a 40 cp deficit costs about 0.037 display points (Good) and 0.068 classification
points (Inaccuracy). Why Not now shows Inaccuracy and offers the refutation.
At 800 a 60 cp deficit is Good, compared with Mistake at 2300. The same 12
[plain-band cases](../spec/grading/plain-bands.json) run through Review, desktop
and browser Why Not, and Your Mistakes. [Review §3.9](review-spec.md#39-candidate-explanations-and-retries)
describes the special rules that can override these bands. The correction is
independent of the proposed 110 cp curve and leaves Review's predictions intact.

## Selection criteria

Using grading-14 as the baseline, test each parameter on its own before combining
changes. Reject any drop in Blunder recall, Miss recall or Inaccuracy F1 before
considering agreement. The original draft had already used the public benchmark
for reporting, so it was excluded from selection.

## Development games

The 120 games in `spec/grading/obf-dev-subset-games.json.gz` have 8,908 labels.
They are the existing open-brilly-finder development sample (seed 20261220, game hash
modulo 5 nonzero), with frozen Stockfish 18 depth 18, MultiPV 3, one thread and 512 MiB hash.
Each row below grades the same games with the full Rust pipeline. Percentages use 194
reference Blunders, 291 Misses and 588 Inaccuracies. Macro-F1 averages all 11 classes.

| Change from grading-14 | Matches | Macro-F1 | Blunder recall | Miss recall | Inaccuracy F1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| None | 5,333 | 59.63 | 75.77 | 39.52 | 42.76 |
| Best within 8 cp in the later search | 5,457 | 59.58 | 75.77 | 39.52 | 42.76 |
| Curve core 125 → 110 cp | 5,343 | 59.51 | 78.35 | 41.92 | 42.95 |
| Excellent 0.02 → 0.03 | 5,399 | 59.54 | 75.77 | 39.52 | 42.76 |
| Good 0.05 → 0.06 | 5,335 | 59.67 | 75.77 | 39.52 | **40.03** |
| Mistake 0.20 → 0.32 | 5,383 | 60.32 | **54.12** | 39.52 | 42.76 |
| Curve and 8 cp | 5,467 | 59.50 | 78.35 | 41.92 | 42.95 |
| All five (original draft) | 5,616 | 60.86 | **56.19** | 41.92 | **40.58** |

### Paired predictions

These are changes in OpenPly labels at the same game and ply. The JSON breaks each
transition down by Chess.com label, including moves that both settings get wrong.

| Change | Excellent → Best | Good → Excellent | Inaccuracy → Good | Inaccuracy → Best | Blunder → Mistake |
| --- | ---: | ---: | ---: | ---: | ---: |
| 8 cp | 653 | 0 | 0 | 0 | 0 |
| Curve | 0 | 60 | 43 | 0 | 6 |
| Excellent | 0 | 387 | 0 | 0 | 0 |
| Good | 0 | 0 | 225 | 0 | 0 |
| Mistake | 0 | 0 | 0 | 0 | 160 |
| Curve and 8 cp | 648 | 60 | 43 | 0 | 6 |
| Original draft | 648 | 380 | 176 | 0 | 142 |

- The Mistake change alone loses 42 true Blunders. The Good change loses 64 true
  Inaccuracies. Together with the other changes the corresponding losses on those
  two transitions are 37 and 38. Reject both wider bands.
- Widening Excellent loses 92 true Goods and drops Good F1 from 31.56% to 26.89%.
  It also breaks 12.Bxd5 in the real mate fixture. Keep the 0.02 edge.
- The 110 cp core passes the aggregate gates. It costs 2.29 points of Mistake F1
  and lowers Inaccuracy F1 among movers below 2300. Retain the 125 cp core.
- The original 8 cp rule gains 315 correct Best labels and loses 191 correct Excellent
  labels. It accepts a later evaluation even if the original search ranked the move
  far lower or omitted it. Of 653 promotions, 240 lack a root line within 8 cp.
  This motivated the two-search alternative.

### Lower ratings during development

Ratings refer to the mover. Below 2300 there are only 78 labels across four games,
including four Blunders, four Misses and eight Inaccuracies. The subset below 1500
is one player's 19 moves in one game, with one example of each gated class.
The two samples overlap. Neither supports estimating a separate rating curve.

| Change | Matches below 2300 / 78 | Inaccuracy F1 below 2300 | Matches below 1500 / 19 |
| --- | ---: | ---: | ---: |
| None | 46 | 31.58% | 10 |
| 8 cp | 46 | 31.58% | 11 |
| Curve | 46 | 22.22% | 10 |
| Excellent | 46 | 31.58% | 10 |
| Good | 43 | 0% | 10 |
| Mistake | 47 | 31.58% | 10 |
| Curve and 8 cp | 46 | 22.22% | 11 |
| Original draft | 47 | 15.38% | 11 |

## Final evaluation protocol

Commit `34988eb` froze a single alternative after development. It retained every
grading-14 setting except the Best tolerance. An alternative could also earn Best
if both its original MultiPV score and a separate search after the move placed
it within 8 cp of the original first choice from the mover's perspective. This
required a centipawn score in each search, with no mate transition. Exact ties
continued to qualify without a second search.

The paired test compared this candidate with grading-14 on all labelled targets
from [open-brilly-finder's November 3 study](https://github.com/Dash1971/open-brilly-finder/tree/2b9ce539d27187beb23a8a7f785713da0e1e903f/studies/brilliant-training-2026-11-03)
outside the 1,005 games in the November 22 label CSV. The loader excludes games
by original ID. Both upstream
splits were eligible because neither was used to fit this change. The resulting 339 games
also have no identical move sequences among the 120 development and 191 benchmark games.
The 2,553 labels come from explicit review annotations and visible Game Review labels.
The separate November 22 numeric Miss/Blunder correction does not apply.

This is a test of selected positions, enriched for Brilliant examples and their controls.
The frozen Stockfish 18 searches use 300,000 nodes, up to two PVs, one thread and 64 MiB
hash, using the latest complete depth at each position. The 1,498 contiguous sequences
include at least the preceding move, so a gift returned immediately can be detected.
Opening history and longer tactical follow-ups can be missing. Each labelled
game/ply is counted once. The depth-18 full-game benchmark serves only as a
regression check. No parameter selection used either sample.

## Results for the frozen alternative

Every prediction change was Excellent → Best. **Zero** Blunders became Mistakes
and **zero** Inaccuracies became Good or Best on any of these samples. “Other”
counts promotions where both predictions were wrong. Macro-F1 averages defined
class F1 scores only. Each row is a separate comparison against grading-14.

| Sample | Games | Labels | Matches | Macro-F1 (%) | Promotions | Gained Best | Lost Excellent | Other |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Development | 120 | 8,908 | 5,333 → 5,421 | 59.63 → 59.67 | 413 | 200 | 112 | 101 |
| Disjoint test | 339 | 2,553 | 1,494 → 1,498 | 44.17 → 44.08 | 28 | 12 | 8 | 8 |
| Historical benchmark | 191 | 14,904 | 8,790 → 8,944 | 59.09 → 59.13 | 705 | 350 | 196 | 159 |
| Calibration game | 1 | 61 | 46 → 45 | 68.49 → 67.83 | 1 | 0 | 1 | 0 |

On the disjoint test, both versions found 22/29 Blunders and 17/46 Misses.
Inaccuracy F1 was 37.80% for both. The net gain was four labels. Eight correctly
identified Excellent moves were promoted, and Excellent F1 fell by 1.54 points.
Only 29 Blunders and 46 Misses were available. These counts cannot establish a
general improvement for ordinary games.

### Lower ratings for the frozen alternative

Ratings are for the mover. The gates stayed identical within each row. Fractions
show hits over reference count. Parentheses after F1 give reference count.

| Sample | Games | Labels | Matches | Blunder recall | Miss recall | Inaccuracy F1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Development below 2300 | 4 | 78 | 46 → 47 | 2/4 | 0/4 | 31.58% (8) |
| Development below 1500 | 1 | 19 | 10 → 11 | 0/1 | 0/1 | 0% (1) |
| Disjoint below 2300 | 2 | 8 | 5 → 5 | — | — | — |
| Historical below 2300 | 3 | 110 | 65 → 66 | 4/5 | 1/2 | 52.63% (7) |
| Calibration, 763 vs 670 | 1 | 61 | 46 → 45 | 0/1 | 1/1 | 57.14% (4) |

Neither the disjoint nor the historical sample had a mover below 1500.
The eight lower-rated disjoint positions had no reference examples for any gate.

### Per-class precision / recall / F1 (%)

The dash indicates an undefined ratio. The disjoint sample has one Book prediction
with no reference Book moves. No Forced moves were called or labelled there.

| Development | Reference | Grading-14 | Original draft | Frozen alternative |
| --- | ---: | ---: | ---: | ---: |
| Brilliant | 152 | 83.46 / 73.03 / 77.89 | 83.46 / 73.03 / 77.89 | 83.46 / 73.03 / 77.89 |
| Great | 428 | 53.50 / 53.50 / 53.50 | 51.83 / 52.80 / 52.31 | 53.50 / 53.50 / 53.50 |
| Best | 3,433 | 78.29 / 72.07 / 75.05 | 73.04 / 80.98 / 76.81 | 74.84 / 77.89 / 76.33 |
| Excellent | 1,481 | 45.59 / 51.99 / 48.58 | 53.71 / 51.32 / 52.49 | 51.57 / 44.43 / 47.73 |
| Good | 685 | 26.32 / 39.42 / 31.56 | 31.02 / 37.23 / 33.84 | 26.32 / 39.42 / 31.56 |
| Book | 756 | 91.03 / 72.49 / 80.71 | 91.03 / 72.49 / 80.71 | 91.03 / 72.49 / 80.71 |
| Inaccuracy | 588 | 37.08 / 50.51 / 42.76 | 41.04 / 40.14 / 40.58 | 37.08 / 50.51 / 42.76 |
| Mistake | 807 | 66.43 / 34.57 / 45.48 | 62.88 / 46.59 / 53.52 | 66.43 / 34.57 / 45.48 |
| Miss | 291 | 64.61 / 39.52 / 49.04 | 62.56 / 41.92 / 50.21 | 64.61 / 39.52 / 49.04 |
| Blunder | 194 | 38.89 / 75.77 / 51.40 | 46.78 / 56.19 / 51.05 | 38.89 / 75.77 / 51.40 |
| Forced | 93 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 |

| Disjoint test | Reference | Grading-14 | Frozen alternative |
| --- | ---: | ---: | ---: |
| Brilliant | 303 | 78.71 / 80.53 / 79.61 | 78.71 / 80.53 / 79.61 |
| Great | 1,191 | 93.89 / 51.64 / 66.63 | 93.89 / 51.64 / 66.63 |
| Best | 531 | 41.21 / 79.85 / 54.36 | 41.25 / 82.11 / 54.91 |
| Excellent | 121 | 35.59 / 52.07 / 42.28 | 36.91 / 45.45 / 40.74 |
| Good | 71 | 20.00 / 29.58 / 23.86 | 20.00 / 29.58 / 23.86 |
| Book | 0 | 0.00 / — / 0.00 | 0.00 / — / 0.00 |
| Inaccuracy | 132 | 39.34 / 36.36 / 37.80 | 39.34 / 36.36 / 37.80 |
| Mistake | 129 | 58.82 / 31.01 / 40.61 | 58.82 / 31.01 / 40.61 |
| Miss | 46 | 53.12 / 36.96 / 43.59 | 53.12 / 36.96 / 43.59 |
| Blunder | 29 | 40.74 / 75.86 / 53.01 | 40.74 / 75.86 / 53.01 |
| Forced | 0 | — / — / — | — / — / — |

### Historical regression check

The original draft report at `5fea8ce` recorded 9,173/14,904 matches, up from
8,790. Comparing those saved predictions shows why agreement alone is misleading.
Blunder recall fell from 70.10% to 48.80%, Miss recall held at 42.20%, and
Inaccuracy F1 fell from 38.12% to 35.12%. Of 210 Blunder → Mistake changes,
62 lost a correct Blunder. Of 294 Inaccuracy → Good changes, 63 lost a correct
Inaccuracy. None went from Inaccuracy to Best. For the 110 moves below 2300,
Blunder hits fell from 4/5 to 1/5, Miss stayed at 1/2, and Inaccuracy F1 fell
from 52.63% to 44.44% (7 reference Inaccuracies).

### Calibration and decision

The [calibration game](../spec/parity/kjsdiweh) has frozen Stockfish 19 lines at
depth 24, MultiPV 3, two threads and 512 MiB hash. Chess.com and grading-14 both
gave 5...exd4 Excellent. The root search scored it −92 cp against −91 for
5...Bd6. The second search gave −88. Promoting it to Best lowered agreement from
75.41% to 73.77%, below the [75% floor](../crates/openply-analysis/tests/chesscom_parity.rs).
14.Bc4 stayed Excellent because its root score was 40 cp behind, despite the
second search reaching +825 against +816 for the first choice.

The retained grader at `3f88928` reproduces all 15,061 reference/prediction pairs from
`fd6ecf5`. The external labels and the floor are unchanged. Reverting the draft
affects 2,561 predictions, including 210 Mistake → Blunder and 295 Good →
Inaccuracy across the full report (294 historical and 1 calibration). For example,
11...fxe4 in `obf-heldout-001` drops from −53 to −259 cp and returns to Blunder.
The 61-ply calibration game is part of the larger
published calibration sample. The [public report](grading-parity.md) keeps
that sample separate from the historical games.

## Reproduction

Use separate worktrees to preserve each ruleset. Run from the repository root
with Python 3.12 and the pinned Rust toolchain. The comparison scripts read the
local release example. Build it inside each tree with the default Cargo target
directory. The upstream checkout must include commit
`2b9ce539d27187beb23a8a7f785713da0e1e903f`. The script reads only data from that
revision. No engine search or random sampling is required.

```sh
python3 -m pip install -r tools/ci/requirements.txt
git worktree add --detach ../grading-draft c314fdf330cfbab0fb90386d1c406ee6716a1d59
git worktree add --detach ../grading-frozen 34988eb296f3099a53abaa50fdf451efa50a1bbb
git clone --filter=blob:none --no-checkout https://github.com/Dash1971/open-brilly-finder ../obf
(
  cd ../grading-draft || exit 1
  cargo build --locked --release -p openply-analysis --example parity_sweep
  python3 tools/openply-parity/tools/compare_grading.py --out target/draft.json
)
(
  cd ../grading-frozen || exit 1
  cargo build --locked --release -p openply-analysis --example parity_sweep
  python3 tools/openply-parity/tools/compare_grading.py --out target/development.json
  python3 tools/openply-parity/tools/disjoint_replay.py --obf ../obf --out target/disjoint.json
  python3 tools/openply-parity/tools/compare_grading.py --final spec/parity --out target/calibration.json
  python3 tools/openply-parity/tools/benchmark.py
)
cargo test --locked -p openply-analysis -p openply-coach -p openply-parity
python3 tools/openply-parity/tools/benchmark.py --check
bash tools/ci/test-python.sh python3
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui test -- --testTimeout=25000 --maxWorkers=2
npm --prefix apps/openply/ui run build
cargo test --locked -p openply-app --lib
cargo test --locked -p openply-app --test review_tools
```

The current branch can also reproduce the five original ablations.
`defaults` always identifies the checked-out grader. Use the draft worktree for
the original tolerance and the frozen tree for the two-search comparison.
Omit `--out` from the disjoint command to validate the input alone. Run the
desktop tests with the [native prerequisites](../CONTRIBUTING.md#development-prerequisites).
