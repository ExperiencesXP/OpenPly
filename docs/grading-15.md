# Grading-15 development experiments

The starting point is grading-14. Change one parameter at a time, then compare combinations.
Reject any drop in Blunder recall, Miss recall or Inaccuracy F1 before considering agreement.
The public benchmark has already been inspected for the original draft. Keep it out of selection.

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
  Test requiring both searches to support a promotion.

### Lower ratings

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
