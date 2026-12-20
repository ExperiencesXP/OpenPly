# Grading-15 below 1500

The full draft failed all three gates on the new development games. It caught
four fewer Blunders, missed two more opportunities and lowered Inaccuracy F1.
It found nine more correct Best moves.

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
all nine development settings matched the Colab report exactly. The 11 reserved
games have engine evaluations only at this stage.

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

Select one alternative for the five complete test games and six additional
marked games. Change only the inclusive Good cutoff from 0.050 to 0.045 EP.
Leave Brilliant eligibility at 0.050, the core at 125 cp and Best restricted
to the engine choice or an identical score in the same search. Retain all
other grading-14 settings and special rules. This change moves the Good
boundary toward stricter detection, the opposite direction from the original
0.060 proposal. It is the only development improvement in the follow-up
that keeps all three gates in both samples.

Compare the frozen pair on the reserved games once. Check Blunder and Miss
recall and Inaccuracy F1 on complete labels separately from the historical
regression replay. Check the existing 75% agreement floor on the calibration
game. Keep grading-14 if a gate falls. No tuning on any of these samples.
