# Grading-16: Chess.com's own scale, near ties and Book

On the 191 held-out games, agreement with Chess.com rises from 63.7% to **68.4%** (9,491 → 10,190 of
14,904 labels). Resampling whole games puts the gain between 4.0 and 5.4 points (95%). 151 games
improve, 24 get worse. **Do not read this as an improvement below 1500** ([samples](#samples)).

The held-out games were scored three times, each time after a commit that froze the rules: twice for a
first version with a fitted curve (10,071, then 10,079 with the last Book change), once after the
curve was replaced by a measured one (10,190, 0.3 to 1.1 points more). No score was used to choose a
setting.

Precision / recall / F1 in %:

| Class | grading-15 | grading-16 | F1 |
| --- | ---: | ---: | ---: |
| Brilliant | 84.2 / 80.3 / 82.2 | 84.5 / 79.9 / 82.2 | 0.0 |
| Great | 73.4 / 58.6 / 65.2 | 68.8 / 63.6 / 66.1 | +0.9 |
| Best | 78.0 / 73.7 / 75.8 | 75.8 / 80.9 / 78.3 | +2.5 |
| Excellent | 45.7 / 49.6 / 47.6 | 57.5 / 46.1 / 51.2 | +3.6 |
| Good | 30.2 / 40.3 / 34.5 | 38.2 / 39.2 / 38.7 | +4.2 |
| Book | 98.1 / 81.0 / 88.7 | 94.8 / 95.0 / 94.9 | +6.2 |
| Inaccuracy | 35.1 / 46.8 / 40.1 | 45.2 / 45.6 / 45.4 | +5.3 |
| Mistake | 62.1 / 56.6 / 59.2 | 59.8 / 65.1 / 62.3 | +3.1 |
| Miss | 71.9 / 61.0 / 66.0 | 64.9 / 70.4 / 67.5 | +1.5 |
| Blunder | 73.1 / 62.5 / 67.4 | 67.4 / 73.9 / 70.5 | +3.1 |

The gates from [grading-15](grading-15.md) hold: Blunder recall 62.5 → 73.9, Miss recall 61.0 → 70.4,
Inaccuracy F1 40.1 → 45.4. The price is precision: Mistake, Miss, Blunder and Great are called more
often. Some misses are also larger. With the measured curve and its rules, moves Chess.com calls Best
and OpenPly a Mistake go from 24 to 70, Excellent and Mistake from 82 to 126. Most of the new ones were
Excellent before, so they come from the material rule in lost positions, where nothing we have
separates the two classes well (below).

The curve alone, on Chess.com's own evaluations of the held-out games (3,961 moves), puts 98.7% in the
right band. The fitted curve puts 93.5% there.

## Why moves were misplaced

The open-brilly-finder table lists Chess.com's evaluation of each move and of its best move beside
the label. So the grader can be run on Chess.com's evidence instead of ours, which separates the two
sources of disagreement (120 development games, 8,908 labels). *Fitted curve* is the first version of
grading-16, described [below](#the-first-version-a-fitted-curve):

| Evidence given to the rules | fitted curve | grading-16 |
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
right band, in both directions. The fitted curve manages 93.7% on the same evaluations. The
measured one is close to straight up to ±75 cp, steeper from there to ±150 and flat from about ±600.

**Scores are converted first.** On the same positions Chess.com's evaluations follow Stockfish's
closely, but not on the same scale:

| Stockfish 18 | 50 | 100 | 150 | 200 | 250 | 300 | 400 | 600 | 1000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Chess.com (median) | 43 | 104 | 183 | 294 | 438 | 583 | 786 | 966 | 1123 |

The relation is the same for White and Black, for the better and the worse side, and for Stockfish 16,
17.1 and 18. The ±115 cp step of the fitted curve was mostly a stand-in for it.

Both tables come from `tools/openply-parity/tools/chesscom_curve.py`, which never sees an OpenPly
grade. Changing them does not help: Stockfish's scores stretched or shrunk by 10% before the
conversion cost 0.4 to 0.7 points on the new games. With them the fitted extras go: the step, the
tail and the wider Excellent of a decided game. Limits that mark a position (decided, winning, lost)
keep their place on the board, at the new curve's value.

**The rating acts before the conversion.** The slope is 0.05 (0.035). Dividing Stockfish's score, instead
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

**Near ties are Best.** Two moves a few centipawns apart swap places between engines and depths.
A move now ties with the engine's choice when the search after it scores it at least as high, or
when it is within 10 cp both there and in the ranking search. Grading-15 rejected a similar 8 cp
rule although it raised agreement, because one move of the calibration game then dropped it to
45 of 61, below the floor. With the other changes that game scores 47.

**Book is a move between two theory positions.** Chess.com labels a move Book only when the positions
before and after it are both in its book. When a game transposes back into theory, the move that lands
there gets an ordinary label and the next one is Book: in 814 development games none returns to Book
after a single other move. Of 84 labels on positions reached from a move that was not Book, 25 are
Book; of 108 on the same positions reached from a Book move, 91 are. Grading-15 looked at the
position after the move alone.

**Book follows tournament practice.** `master-book.txt` adds 21,535 positions that at least 35
games in the [Lichess broadcasts dataset](https://huggingface.co/datasets/Lichess/tournament-chess-games)
reach, and the list learned from reviews now only corrects what is left. Opening names, the explorer
and the end of the opening phase do not use this file. On the check games, with a list learned without
them:

| Book on the check games | Precision | Recall | F1 |
| --- | ---: | ---: | ---: |
| grading-15 | 97.9% | 81.0% | 88.6 |
| 50 games, position after the move only | 95.2% | 94.1% | 94.6 |
| 50 games, both positions | 97.1% | 93.6% | 95.3 |
| **35 games, both positions** | 95.3% | 95.4% | 95.4 |
| 25 games, both positions | 93.8% | 96.9% | 95.3 |

## The first version: a fitted curve

The first version kept grading-15's logistic and added a step at ±115 cp, fitted to OpenPly's own
mistakes, and let Excellent run to 0.04 in decided positions. It was never released. Removing one part
from it, on the 354 check games, shows what the parts were worth:

| Without | Agreement | Mostly affects |
| --- | ---: | --- |
| nothing | 65.70% | |
| near ties (kept) | 63.85% | Best |
| the wider Excellent (replaced) | 65.01% | Excellent |
| the curve step (replaced) | 65.29% | Mistake, Good, Excellent |

By class on the held-out games, precision / recall / F1 in %:

| Class | fitted curve | grading-16 | F1 |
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

## Samples

| Sample | Use | Labels | grading-15 | fitted curve | grading-16 |
| --- | --- | ---: | ---: | ---: | ---: |
| 191 held-out games | scored three times | 14,904 | 63.7% | 67.6% | 68.4% |
| 300 new development games | measuring and choosing | 23,715 | | 68.8% | 70.0% |
| 120 development games | measuring and choosing | 8,908 | 66.8% | 70.2% | 70.5% |
| 339 development games, archived depth-12 lines | fitting | 26,614 | 64.0% | 66.6% | |
| 354 development games, archived depth-12 lines | choosing and validation | 27,200 | 61.4% | 65.7% | |
| Below 1500, development, 23 games | rating step | 821 | | 522 | 543 |
| Below 1500, reserved, 11 games | see below | 675 | | 470 | **452** |
| Calibration game (763 / 670) | floor of 46 | 61 | 46 | 47 | 46 |

- The 300 new development games (`obf-dev-more-games.json.gz`) were evaluated for the measured curve.
  Their Chess.com and Stockfish evaluations help measure the conversion, and their labels were looked
  at while the rules were chosen. Only the held-out games are independent.
- **Below 1500** the development games gain 21 labels and the reserved ones lose 18, so together it is a
  tie (992 → 995 of 1,496) and the development gain was partly luck. The losses are spread over
  Inaccuracy, Excellent and Mistake. Nothing was changed after seeing them. The reviews of these games
  carry no evaluations; a review found later does ([below](#more-reviews-found-afterwards)).
- The counts below 1500 use fresh Stockfish 18 lines (250,000 nodes). On the original depth-18 lines the
  fitted version scored 434 + 91 (development) and 418 + 33 (reserved), against 426 + 97 and 406 + 37
  for grading-15. The reserved games were scored twice for that version and once for this one.
- The held-out games come from strong players on accounts that post Brilliants.
- The 354 check games use a Book list learned without them. They were looked at several times while the
  rules were developed. An empty cell was not measured.

## More reviews found afterwards

A second search of public repositories, after the rules were frozen, found 27 games that none of the
samples above contain ([list](../tools/openply-parity/colab/later-reviews.csv)). No rule was changed for them.

| Group | Games | Labels | grading-15 | grading-16 |
| --- | ---: | ---: | ---: | ---: |
| One complete review, 475 / 455 | 1 | 111 | 67 | 66 |
| Marked moves, both players below 1500 | 16 | 93 | 50 | 48 |
| Marked moves, a player at 1500 or above | 10 | 202 | 117 | 118 |
| Together | 27 | 406 | 234 | 232 |

That is a tie (−0.5 points, 95% interval −4.0 to +3.2). All 51 games below 1500, counting the ones the
slope was chosen on, go from 1,088 to 1,109 of 1,700 (+1.2, −0.6 to +3.1): **no proven gain below 1500.**
Except in the complete review only highlighted moves carry a label, so these counts say nothing about
Best, Excellent and Good, or about moves we mark and Chess.com does not.

**The rating slope holds.** The complete review comes from
[SecondBoard](https://github.com/jonasyr/SecondBoard) and lists Chess.com's own loss for every move, the first we have
found for weaker players. With those losses slopes from 0.045 to 0.06 fit about equally well (95% interval 0.036 to
0.061) over its 55 ordinary moves. The 16 marked games agree: 48 of 93 labels at 0.045 and 0.05, 41 at 0.036, 43 at
0.055. It is one game, so 0.05 stays an estimate.

**Chess.com's scores changed scale.** That review was made by its newer Torch Human engine. Over 84
positions its scores are about as large as Stockfish 18's (median ratio 1.0 from 1.5 to 6 pawns), while
the scores in the big table are 1.2 to 2 times larger there. The conversion to Chess.com's centipawns still
applies, because it is part of how the curve was measured, but scores from a new review must be read
as Stockfish's, not as the table's.

```sh
python3 tools/openply-parity/tools/later_reviews.py --cache ~/.cache/openply/later --out ../later --curve
```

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
- Averaging the loss from the ranking search with the one after the move: no gain.
- About a dozen further thresholds tuned together: 0.2 points more on the fitting games, spread so thinly that
  it was more likely noise.
- Popularity in online games instead of tournament games for Book: a much weaker predictor.
- Counting only games between players above 2300, or only games up to 2022, or weighting them more:
  no fewer Book errors in five-fold cross-validation.
- Growing Book as a tree from each move's share of its position: as good as the plain cutoff (about
  525 against 515 to 532 errors), with much more machinery.
- Removing rarely played named lines from Book: almost no effect.

A throwaway gradient-boosted model on the same inputs reached 67.9% on the check games, against 63.3%
for grading-15 and 66.4% for the fitted version with their full Book lists. It marks roughly how far rules on these inputs can go.

## Reproduction

```sh
python3 tools/openply-parity/tools/benchmark.py --check
python3 tools/openply-parity/tools/chesscom_curve.py --moves chesscom-review-moves.csv.gz
python3 tools/openply-parity/tools/dev_games.py --help
python3 tools/openply-parity/tools/fit_bands.py score
python3 tools/openply-parity/tools/master_book.py --download ../broadcasts --games ../broadcasts
python3 tools/openply-parity/tools/grading_book.py --obf ../open-brilly-finder --validate
```
