# Grading-16: the loss curve, near ties, decided games and Book

On the 191 held-out games, agreement with Chess.com rises from 63.7% to 67.6%
(9,491 → 10,071 of 14,904 labels), scored once after the rules were frozen in
`feat(analysis): freeze the openply-grading-16 rules`. Resampling whole games puts
the gain between 3.3 and 4.5 points (95%). 152 games improve, 17 get worse.

| Class | F1, grading-15 | F1, grading-16 |
| --- | ---: | ---: |
| Brilliant | 82.2 | 81.7 |
| Great | 65.2 | 65.9 |
| Best | 75.8 | 78.6 |
| Excellent | 47.6 | 49.6 |
| Good | 34.5 | 36.6 |
| Book | 88.7 | 94.4 |
| Inaccuracy | 40.1 | 43.7 |
| Mistake | 59.2 | 61.1 |
| Miss | 66.0 | 68.4 |
| Blunder | 67.4 | 68.5 |
| Forced | 99.7 | 99.7 |

The gates from [grading-15](grading-15.md) hold: Blunder recall 62.5 → 64.6, Miss recall
61.0 → 65.1, Inaccuracy F1 40.1 → 43.7. Brilliant finds 190 of 239 instead of 192.

## What changed

**The curve steepens around ±115 cp.** The open-brilly-finder table carries Chess.com's own
evaluations, so the size of slip at which its labels switch can be read off directly:

| Best move's evaluation | Excellent ends | Good ends | Inaccuracy ends |
| --- | ---: | ---: | ---: |
| 0 to +50 cp | 12 cp lost | 29 | 59 |
| +100 to +150 | 10 | 23 | 48 |
| +200 to +250 | 21 | 40 | 83 |
| +300 to +350 | 40 | 98 | 141 |

A logistic is steepest at equality, so it cannot give this shape. Adding a small step at each
side of equality does: with Chess.com's evaluations, 98.5% of the labels fall on the right side of
the published 0.02 / 0.05 / 0.10 edges in the games left out of that fit, against 93.3% for the
grading-15 curve over all development games. (Mistakes from lost positions are left out: they follow the
material rule.) Local Stockfish lines are noisier and prefer a smaller
step: 12% of the curve, centred at 115 cp and 25 cp wide. The 125 cp core, the 3300 cp tail and the
published bands stay.

**Near ties are Best.** Two moves a few centipawns apart swap places between engines and depths.
A move now ties with the engine's choice when the search after it scores it at least as high, or
when it is within 10 cp both there and in the ranking search. Grading-15 rejected a similar 8 cp
rule although it raised agreement, because one move of the calibration game then dropped it to
45 of 61, below the floor. With the other changes that game scores 47.

**Excellent is wider in a decided game.** From 0.85 expected points up, or 0.15 down, Excellent ends
at 0.04 instead of 0.02.

**Book follows tournament practice.** `master-book.txt` adds 14,648 positions that at least 50
games in the [Lichess broadcasts dataset](https://huggingface.co/datasets/Lichess/tournament-chess-games)
reach, and the list learned from reviews now only corrects what is left. On the 354 check
games, with a list learned without them, Book recall rises from 81% to 94% while precision falls from 98% to 95%.
Opening names, the explorer and the end of the opening phase do not use this file.

**Smaller settings.** The rating slope is 0.05 (0.035). A decided position blocks Great when the
second move keeps 0.75 EP (0.70).

## What each part is worth

Removing one part from grading-16, on the 354 check games:

| Without | Agreement | Mostly affects |
| --- | ---: | --- |
| nothing (grading-16) | 65.56% | |
| near ties | 63.72% | Best |
| the wider Excellent | 64.87% | Excellent |
| the curve step | 65.15% | Mistake, Good, Excellent |
| the Great setting | 65.56% | nothing measurable |

## Samples

| Sample | Use | Labels | grading-15 | grading-16 |
| --- | --- | ---: | ---: | ---: |
| 120 development games, Stockfish 18 depth 18 | fitting | 8,908 | 66.8% | 70.1% |
| 339 development games, archived depth-12 lines | fitting | 26,614 | 64.0% | 66.6% |
| 354 development games, archived depth-12 lines | choosing and validation | 27,200 | 61.4% | 65.6% |
| 191 held-out games | scored once | 14,904 | 63.7% | 67.6% |
| Below 1500, development, 11 complete games | rating slope | 661 | 426 | 434 |
| Below 1500, development, highlights only | rating slope | 160 | 97 | 91 |
| Below 1500, reserved, 5 complete games | scored once | 617 | 406 | 417 |
| Below 1500, reserved, highlights only | scored once | 58 | 37 | 33 |
| Calibration game (763 / 670) | floor of 46 | 61 | 46 | 47 |

- The 354 check games use a Book list learned without them in both columns. They were looked at
  several times while the rules were developed, so only the held-out games are independent.
- Below 1500 the evidence is thin and mixed: complete games improve a little, games where only the
  highlights are labelled get worse, and slopes from 0.035 to 0.055 cannot be told apart. Do not read
  this as an improvement for beginners.
- The held-out games come from accounts that post Brilliants, and the players are strong.

## Tried and dropped

- Averaging the loss from the ranking search with the one after the move: no gain.
- About a dozen further thresholds tuned together: 0.2 points more on the fitting games, spread so thinly that
  it was more likely noise.
- A step of 20% instead of 12%: better on part of the strong players' fitting games, a few labels
  lower below 1500.
- Popularity in online games instead of tournament games for Book: a much weaker predictor.
- Removing rarely played named lines from Book: almost no effect.

A throwaway gradient-boosted model on the same inputs reached 67.9% on the check games, against 63.3%
for grading-15 and 66.4% for grading-16 with their full Book lists. It marks roughly how far rules on these inputs can go.

## Reproduction

```sh
python3 tools/openply-parity/tools/benchmark.py --check
python3 tools/openply-parity/tools/fit_bands.py score --set step_weight=0
python3 tools/openply-parity/tools/master_book.py --download ../broadcasts --games ../broadcasts
python3 tools/openply-parity/tools/grading_book.py --obf ../open-brilly-finder --validate
```
