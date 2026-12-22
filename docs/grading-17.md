# Grading-17: Chess.com's own scale, measured

On the 191 held-out games, agreement with Chess.com rises from 67.6% to **68.4%** (10,079 → 10,190 of
14,904 labels), scored once, after a commit that froze the rules. Resampling whole games puts the
gain between 0.3 and 1.1 points (95%). 87 games improve, 59 get worse. **There is no gain below
1500**: the reserved low-rated games get worse ([samples](#samples)).

Grading-16 fitted its curve to OpenPly's mistakes. This revision asks why moves were misplaced and
takes the answer from Chess.com's own numbers.

## Why moves were misplaced

The open-brilly-finder table lists Chess.com's evaluation of each move and of its best move beside
the label. So the grader can be run on Chess.com's evidence instead of ours, which separates the two
sources of disagreement (120 development games, 8,908 labels):

| Evidence given to the rules | grading-16 | grading-17 |
| --- | ---: | ---: |
| Local Stockfish 18 | 70.2% | 70.5% |
| + Chess.com's best move | 75.4% | 75.7% |
| + Chess.com's evaluations | 81.9% | 87.1% |
| both | 85.7% | 91.8% |

**Most of the disagreement is the engine.** Chess.com [announced][torch] that Game Review moved from
Stockfish to its own engine, Torch Human. That fits what the numbers show: Stockfish 16, 17.1, 18 and
19-lite all pick its best move in about 70% of positions, and ten times the nodes hardly helps. The
edges between two neighbouring labels are 10 to 30 cp apart, about the size of the difference between
the engines. No rule can recover that.

**The rest was the rules**, and there the confusion matrix has four causes:

1. *Mistake, Miss and Inaccuracy one band too soft around a clear advantage, Excellent and Good too
   strict in won positions*: the curve had the wrong shape and read scores in the wrong unit.
2. *Good graded Inaccuracy or Mistake when the move was not among the three stored lines*: a rule of
   ours, a least loss that Chess.com does not have.
3. *Mistake graded Excellent in lost positions*: a dropped piece that costs no expected points was
   skipped.
4. *Good graded Inaccuracy when a lost side allows a long mate*: limits read off Chess.com's scores
   were compared with Stockfish's.

[torch]: https://www.chess.com/announcements/view/update-game-review-now-more-human

## What changed

**The curve is measured.** Chess.com publishes the bands (0.02 / 0.05 / 0.10) but not the curve. Each
Excellent, Good, Inaccuracy or larger loss says how far the curve must fall between two of its
evaluations. A linear program finds the rising, symmetric curve that breaks the fewest of these
17,331 bounds. Fitted on half of the games, it puts **98.9%** of the moves in the other half in the
right band, in both directions. The grading-16 curve manages 93.7% on the same evaluations. The
measured one is close to straight up to ±75 cp, steeper from there to ±150 and flat from about ±600.

**Scores are converted first.** On the same positions Chess.com's evaluations follow Stockfish's
closely, but not on the same scale:

| Stockfish 18 | 50 | 100 | 150 | 200 | 250 | 300 | 400 | 600 | 1000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Chess.com (median) | 43 | 104 | 183 | 294 | 438 | 583 | 786 | 966 | 1123 |

The relation is the same for White and Black, for the better and the worse side, and for Stockfish 16,
17.1 and 18. The ±115 cp step of grading-16 was mostly a stand-in for it.

Both tables come from `tools/openply-parity/tools/chesscom_curve.py`, which never sees an OpenPly
grade. Changing them does not help: Stockfish's scores stretched or shrunk by 10% before the
conversion cost 0.4 to 0.7 points on the new games. With them the fitted extras go: the step, the
tail and the wider Excellent of a decided game. Limits that mark a position (decided, winning, lost)
keep their place on the board, at the new curve's value.

**The rating acts before the conversion.** The slope stays 0.05. Dividing Stockfish's score, instead
of the converted one, moves the bend of the curve with the player. It was chosen on the
development games below 1500 and did not hold up on the reserved ones ([samples](#samples)).

**No least loss for unlisted moves.** A move outside the stored lines was charged at least the loss of
the last one. On Chess.com's evidence that rule alone held Good at 79 F1 instead of 95. On ours it
changes next to nothing.

**A piece dropped in a lost position is a Mistake even at no cost.** Of the moves that lose two units
at no loss by the curve, Chess.com calls 95 of 154 a Mistake; with a small loss it is 49 of 87.

**The mate limits use Chess.com's centipawns.** −150 and −900 there are about −130 and −520 for
Stockfish.

**Great needs the engine's move.** All 3,019 Greats and all 1,015 Brilliants in the development table
are Chess.com's own first choice. Brilliant keeps its 0.05 of room, because our first choice is often
not theirs.

## Result by class

The held-out games, precision / recall / F1 in %. Book and Forced did not change.

| Class | grading-16 | grading-17 | F1 |
| --- | ---: | ---: | ---: |
| Good | 35.4 / 38.0 / 36.6 | 38.2 / 39.2 / 38.7 | +2.1 |
| Blunder | 72.9 / 64.6 / 68.5 | 67.4 / 73.9 / 70.5 | +2.0 |
| Excellent | 54.7 / 45.4 / 49.6 | 57.5 / 46.1 / 51.2 | +1.6 |
| Inaccuracy | 39.1 / 49.9 / 43.9 | 45.2 / 45.6 / 45.4 | +1.5 |
| Mistake | 64.7 / 57.8 / 61.0 | 59.8 / 65.1 / 62.3 | +1.3 |
| Brilliant | 84.1 / 79.5 / 81.7 | 84.5 / 79.9 / 82.2 | +0.5 |
| Great | 73.7 / 59.7 / 65.9 | 68.8 / 63.6 / 66.1 | +0.2 |
| Best | 75.7 / 81.7 / 78.6 | 75.8 / 80.9 / 78.3 | −0.3 |
| Miss | 71.9 / 65.1 / 68.4 | 64.9 / 70.4 / 67.5 | −0.9 |

The three gates hold: Blunder recall 64.6 → 73.9, Miss recall 65.1 → 70.4, Inaccuracy F1 43.9 → 45.4.
The price is precision: Mistake, Miss, Blunder and Great are called more often. Some misses are also
larger: moves Chess.com calls Best and OpenPly a Mistake go from 24 to 70, Excellent and Mistake from
82 to 126. Most of the new ones were Excellent before, so they come from the material rule in lost
positions, where nothing we have separates the two classes well (below).

The curve alone, on Chess.com's own evaluations of the held-out games (3,961 moves), puts 98.7% in the
right band. The grading-16 curve puts 93.5% there.

## Samples

| Sample | Use | Labels | grading-16 | grading-17 |
| --- | --- | ---: | ---: | ---: |
| 300 new development games | measuring and choosing | 23,715 | 68.8% | 70.0% |
| 120 development games | measuring and choosing | 8,908 | 70.2% | 70.5% |
| 191 held-out games | scored once | 14,904 | 67.6% | 68.4% |
| Below 1500, development, 23 games | order of the rating step | 821 | 522 | 543 |
| Below 1500, reserved, 11 games | scored once | 675 | 470 | **452** |
| Calibration game (763 / 670) | floor of 46 | 61 | 47 | 46 |

- The 300 new development games (`obf-dev-more-games.json.gz`) were evaluated for this revision.
  Their Chess.com and Stockfish evaluations help measure the conversion, and their labels were looked
  at while the rules were chosen. Only the held-out games are independent.
- **Below 1500** the development games gain 21 labels and the reserved ones lose 18, so together it is a
  tie (992 → 995 of 1,496) and the development gain was partly luck. The losses are spread over
  Inaccuracy, Excellent and Mistake. Nothing was changed after seeing them. The public reviews of
  these games carry no evaluations, so the curve cannot be measured there, only assumed to be the
  strong players' curve made flatter.
- Both columns below 1500 use fresh Stockfish 18 lines (250,000 nodes), so they differ from the counts
  in the grading-16 report.
- The held-out games come from strong players on accounts that post Brilliants.

## Tried and dropped

- **Best for a move the previous search already expected.** Chess.com carries its line over (98% of
  its best evaluations equal the one after the previous move), and such moves are Best more often.
  Worth 0.13 points on the new games (0.00 to 0.27) and three labels fewer below 1500: too little for a rule.
- **Miss for leaving a winning capture on the board.** 111 of 170 such moves are Misses, but 33 come from
  the same opening trap; without them it is little better than a coin toss.
- **Excellent up to 0.03 or 0.04 in decided positions.** Within the noise on ours and wrong on
  Chess.com's evidence, where 0.02 holds everywhere.
- **Separating Mistake from Excellent in lost positions.** Dropped material is right about 55% of the
  time. Evaluation, loss, piece count, hanging pieces and mobility do not do better.
- **A smaller step kept on top of the conversion.** As good on our evidence as the measured curve, but
  fitted.
- **Rewriting Great** (about five labels), averaging searches, carrying evaluations over, other
  Stockfish versions, more nodes.

## Reproduction

```sh
python3 tools/openply-parity/tools/benchmark.py --check
python3 tools/openply-parity/tools/chesscom_curve.py --moves chesscom-review-moves.csv.gz
python3 tools/openply-parity/tools/dev_games.py --help
python3 tools/openply-parity/tools/fit_bands.py score
```
