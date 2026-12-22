# Grading-15 below 1500

**Keep the grading-14 loss bands.** The subsequent [mating sacrifice rule](review-spec.md#36-brilliant-moves-openply-grading-15)
changed no grades in the 16 complete games. The frozen 0.045 Good cutoff improved Inaccuracy F1 on
the five new complete test games, but it lowered that metric on the calibration
game and failed its 75% agreement floor. The candidate-explanation curve
correction and the Bxd5 regression remain in place.

The full draft failed all three gates on the new development games. It caught
four fewer Blunders, missed two more opportunities and lowered Inaccuracy F1.
It found nine more correct Best moves.

The [later rules for the weak classes](grading-15-weak-classes.md) supersede the figures here. They
keep these bands and halve the rating slope.

## Evidence

The [input manifest and attribution](../tools/openply-parity/colab/README.md)
describe 34 public games, disjoint by game ID and full sequence of moves. Both
players were below 1500. The sample is clustered. One player appears in 13 of
the 16 completely transcribed games. Complete development games cover 390–830
Elo and complete test games cover 783–830. Interpret changes at game level
with caution.

The returned Colab archive was generated at `e34c702` using Stockfish 18 AVX2,
depth 18, MultiPV 3, one thread and 512 MiB hash per game. The local replay
verified the input and result hashes, ratings, games, labels, splits and 2,419
positions against the pinned source and settings. The local Rust replay of
all nine development entries matched the Colab report exactly. For the 11
reserved games the ZIP contained only engine evaluations and anonymous game
records. The replay joined their labels after the freeze at `63fb286`.

## Development

The 11 complete games have 661 reference plies. The gate columns show hits on
21 Blunders and 29 Misses, and F1 on 64 Inaccuracies. Reject a drop on any
gate before considering overall agreement. The final column counts matches on
160 marked moves from 12 other games (368–1207 Elo). Unmarked moves are unknown,
so the partial panel contributes no precision, F1 or gate decisions.

| Grading-14 with the indicated change | Matches / 661 | Blunder / 21 | Miss / 29 | Inaccuracy F1 | Marked / 160 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline | 404 | 15 | 13 | 36.92% | 67 |
| Best within 8 cp | 404 | 15 | 13 | 36.92% | 67 |
| Curve core 110 cp | 412 | 16 | 11 | 43.28% | 75 |
| Excellent through 0.03 | 390 | 15 | 13 | 36.92% | 67 |
| Good through 0.06 | 400 | 15 | 13 | 29.82% | 56 |
| Mistake through 0.32 | 401 | 11 | 13 | 36.92% | 61 |
| 110 cp and 8 cp | 412 | 16 | 11 | 43.28% | 75 |
| Original draft | 390 | 11 | 11 | 36.36% | 60 |

### Selected label transitions on complete development games

| Change | Excellent → Best | Good → Excellent | Blunder → Mistake | Inaccuracy → Good | Inaccuracy → Best | Miss → Inaccuracy |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 cp | 21 | 0 | 0 | 0 | 0 | 0 |
| 110 cp | 0 | 1 | 0 | 4 | 0 | 2 |
| Excellent 0.03 | 0 | 41 | 0 | 0 | 0 | 0 |
| Good 0.06 | 0 | 0 | 0 | 16 | 0 | 0 |
| Mistake 0.32 | 0 | 0 | 5 | 0 | 0 | 0 |
| 110 cp and 8 cp | 21 | 1 | 0 | 4 | 0 | 2 |
| Original draft | 21 | 38 | 4 | 10 | 0 | 2 |

- The draft changed four Blunders to Mistakes. All four were true Blunders.
  Ten Inaccuracies became Good, including two true Inaccuracies. Zero became
  Best. In the partial panel six Blunders became Mistakes and seven Inaccuracies
  became Good, costing five and four correct labels respectively.
- The 8 cp rule alone promoted 21 Excellents to Best. Seven were Best, seven
  were Excellent, five were Good, one was Great and one was a Mistake.
- Widening Good alone changed 16 Inaccuracies to Good and lost seven correct
  Inaccuracies. Widening Mistake alone changed five Blunders to Mistakes and
  lost four correct Blunders.

### Why the curve lost Misses

Both correct Misses became Inaccuracies. The narrower core assigns a higher
value to a large remaining advantage. Giving up mate then costs less than the
0.10 EP required for Miss. These are mover-view before/after scores used by
the classifier. A played MultiPV score can give a different stored loss.

| Game hash prefix | Move | Before → after | Loss at 125 cp | Loss at 110 cp |
| --- | --- | --- | ---: | ---: |
| `129313c1f2` | 28.R1e6 | Mate in 2 → +823 cp | 0.1051 | 0.0851 |
| `ce79e362b8` | 27.Bh4+ | Mate in 1 → +796 cp | 0.1031 | 0.0834 |

### Additional single changes

We checked two intermediate cores, a smaller rating slope and a narrower Good
band. Each comparison starts from grading-14. The [earlier development set](grading-15.md)
has 8,908 labels in 120 games. Its three gate denominators are 194, 291 and
588. The sets are assessed separately.

| Single change | New matches | New Blunder / Miss hits | New Inaccuracy F1 | Earlier matches | Earlier Blunder / Miss hits | Earlier Inaccuracy F1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Baseline | 404 | 15 / 13 | 36.92% | 5,333 | 147 / 115 | 42.76% |
| Core 120 cp | 406 | 15 / 11 | 37.31% | 5,329 | 147 / 119 | 43.18% |
| Core 115 cp | 412 | 16 / 11 | 41.48% | 5,360 | 152 / 126 | 44.40% |
| Rating slope 0.065 | 412 | 16 / 11 | 40.88% | 5,333 | 147 / 115 | 42.73% |
| Good through 0.045 | 406 | 15 / 13 | 42.55% | 5,337 | 147 / 115 | 44.31% |

Narrowing Good changed 11 Goods to Inaccuracies in the new games. Six matched
true Inaccuracies, four lost correct Goods and one was a Mistake. Three games
gained a match, one lost a match and seven were unchanged in total. Inaccuracy
hits rose from 24 to 30. Good F1 fell from 43.88% to 42.16%. In the marked
panel Inaccuracy hits rose from 29 to 37 out of 66.

In the earlier games, 132 Goods became Inaccuracies, gaining 40 correct
Inaccuracies and losing 36 correct Goods. Good F1 fell from 31.56% to 29.64%
and macro-F1 from 59.63% to 59.60%. No Blunder or Miss predictions changed
in either sample with this adjustment.

## Frozen comparison

Commit `63fb286` froze one alternative for the five complete test games and
six additional marked games. It changed only the inclusive Good cutoff from
0.050 to 0.045 EP. Brilliant eligibility stayed at 0.050, the core at 125 cp
and Best restricted to the engine choice or an identical score in the same
search. All other grading-14 settings and special rules stayed fixed. Among
the changes tested, only this one improved agreement in both development
samples while preserving all three gates in each.

## Reserved results

Only the frozen pair ran on the new test games. Keep these games out of future
tuning. They have now been used for evaluation.

| Sample | Games | Matches | Blunder hits | Miss hits | Inaccuracy F1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Complete under 1500 | 5 | 400 → 404 / 617 | 9 → 9 / 14 | 9 → 9 / 22 | 48.84% → 56.84% |
| Historical regression | 191 | 8,790 → 8,784 / 14,904 | 204 → 204 / 291 | 184 → 184 / 436 | 38.12% → 39.09% |
| Calibration | 1 | 46 → 45 / 61 | 0 → 0 / 1 | 1 → 1 / 1 | 57.14% → 44.44% |

All changes were **Good → Inaccuracy**. There were zero Blunder → Mistake,
Inaccuracy → Good or Inaccuracy → Best changes on every frozen comparison.

- Nine complete test plies changed. Six gained a correct Inaccuracy, two lost
  a correct Good, and one remained wrong against a reference Mistake. Two
  games each gained two matches. The other three had no net change. Macro-F1
  rose from 59.03% to 59.78%. Five clustered games provide limited evidence.
- The six partially marked test games (240–1019 Elo) were unchanged on all
  58 labels. The 24 hits comprised 2/8 Blunders, 0/8 Misses, 14/21 Inaccuracies,
  5/15 Mistakes and 3/6 Great moves. These results remain separate.
- On the historical games 221 predictions changed, gaining 54 correct
  Inaccuracies and losing 60 correct Goods. Good F1 fell from 30.68% to 28.62%.
- The [calibration game](../spec/parity/kjsdiweh) failed the existing
  [75% floor](../crates/openply-analysis/tests/chesscom_parity.rs). Agreement
  fell from 75.41% to 73.77%. At Black's rating of 670, **4...a6** went from
  0 to −85 cp, a loss of 0.04630 EP. The reference says Good. **12...gxf6**
  went from −651 to −850 cp, a loss of 0.04917 EP. The reference says Mistake.
  Both became false Inaccuracies and neither added a hit. No further tuning
  used the test or calibration games.

The 0.045 edge is worth studying on independent, more diverse games. It
preserved both recall gates and recovered six true Inaccuracies on the fresh
test. Do not ship it based on this evidence. The 8 cp tolerance gave no net gain on the new
development games, and all three wider bands reduced agreement.

## Per-class results

Each triple gives precision / recall / F1 in percent. A dash means the
denominator was zero. Support counts explicit reference labels.

| Complete development | Support | Grading-14 | Original draft | Frozen 0.045 |
| --- | ---: | ---: | ---: | ---: |
| Brilliant | 2 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 |
| Great | 24 | 57.14 / 50.00 / 53.33 | 63.16 / 50.00 / 55.81 | 57.14 / 50.00 / 53.33 |
| Best | 198 | 76.21 / 79.29 / 77.72 | 72.49 / 83.84 / 77.75 | 76.21 / 79.29 / 77.72 |
| Excellent | 97 | 39.86 / 56.70 / 46.81 | 37.42 / 59.79 / 46.03 | 39.86 / 56.70 / 46.81 |
| Good | 97 | 43.43 / 44.33 / 43.88 | 33.80 / 24.74 / 28.57 | 44.32 / 40.21 / 42.16 |
| Book | 68 | 100.00 / 91.18 / 95.38 | 100.00 / 91.18 / 95.38 | 100.00 / 91.18 / 95.38 |
| Inaccuracy | 64 | 36.36 / 37.50 / 36.92 | 38.60 / 34.38 / 36.36 | 38.96 / 46.88 / 42.55 |
| Mistake | 55 | 55.56 / 27.27 / 36.59 | 50.00 / 29.09 / 36.78 | 55.56 / 27.27 / 36.59 |
| Miss | 29 | 76.47 / 44.83 / 56.52 | 73.33 / 37.93 / 50.00 | 76.47 / 44.83 / 56.52 |
| Blunder | 21 | 88.24 / 71.43 / 78.95 | 84.62 / 52.38 / 64.71 | 88.24 / 71.43 / 78.95 |
| Forced | 6 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 |

| Complete test | Support | Grading-14 | Frozen 0.045 |
| --- | ---: | ---: | ---: |
| Brilliant | 1 | 0.00 / 0.00 / 0.00 | 0.00 / 0.00 / 0.00 |
| Great | 15 | 56.25 / 60.00 / 58.06 | 56.25 / 60.00 / 58.06 |
| Best | 211 | 74.88 / 73.46 / 74.16 | 74.88 / 73.46 / 74.16 |
| Excellent | 163 | 55.98 / 71.78 / 62.90 | 55.98 / 71.78 / 62.90 |
| Good | 78 | 54.69 / 44.87 / 49.30 | 60.00 / 42.31 / 49.62 |
| Book | 26 | 100.00 / 80.77 / 89.36 | 100.00 / 80.77 / 89.36 |
| Inaccuracy | 42 | 47.73 / 50.00 / 48.84 | 50.94 / 64.29 / 56.84 |
| Mistake | 33 | 66.67 / 36.36 / 47.06 | 66.67 / 36.36 / 47.06 |
| Miss | 22 | 75.00 / 40.91 / 52.94 | 75.00 / 40.91 / 52.94 |
| Blunder | 14 | 69.23 / 64.29 / 66.67 | 69.23 / 64.29 / 66.67 |
| Forced | 12 | 100.00 / 100.00 / 100.00 | 100.00 / 100.00 / 100.00 |

## Reproduction

Use the original `openply-under1500-v1.zip` from the [pinned Colab
run](../tools/openply-parity/colab/under1500.ipynb). The ZIP stays out of
Git. Its SHA-256 is `6c8925842ebe51d7ef08893bfcf7f7535ba61f863bf73eca1dbc6c5162230436`.
The replay checks individual member hashes, so recompressing the same files
is harmless. It downloads missing public sources to the cache and starts no
engine. Use a checkout of `63fb28671ce1f866ed5d345d9f91d1c5f5a5b7a8` or the
report revision with grading-14 defaults. Run in a Python virtual environment
from the repository root with the ZIP in the parent directory.

```sh
python -m pip install chess==1.11.2
cargo build --locked --release -p openply-parity --bin openply-parity
cargo build --locked --release -p openply-analysis --example parity_sweep
replay=tools/openply-parity/tools/under1500_replay.py
archive=../openply-under1500-v1.zip
cache="$HOME/.cache/openply/under1500"
python "$replay" "$archive" --cache "$cache" --out target/under1500-dev.json
python "$replay" "$archive" --cache "$cache" --final --out target/under1500-final.json
cargo test --locked -p openply-analysis --test chesscom_parity -- --nocapture
```

The development output includes all five isolated changes, combinations,
extra probes and earlier development controls. The final output includes the
reserved comparison, historical replay and calibration. Both record source
and engine metadata. Complete panels include confusion matrices, per-class
metrics, gate comparisons and transition counts by reference label. Partial
panels report only marked counts and transitions.
