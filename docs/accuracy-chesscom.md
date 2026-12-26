# Chess.com-style accuracy: measured against real reviews

The Chess.com-style accuracy was far too high. On 112 held-out games it read **15.3 points** above the
accuracy Chess.com shows, and 30 points above it for poor games. The new formula is off by 2.4 points on
average, with a mean error of +0.4. It remains an approximation: Chess.com does not publish its formula.
The Lichess method, the default, is unchanged, and so is every move class.

## Results

Mean error / mean absolute error / correlation, in accuracy points per player and game:

| Sample | Players | Chess.com mean | Before | After | Lichess method |
| --- | ---: | ---: | ---: | ---: | ---: |
| Development, all ratings, 130 games | 260 | 74.5 | +15.5 / 15.6 / 0.81 | +0.7 / 2.5 / 0.97 | +3.8 / 7.2 / 0.75 |
| Development, mostly 2300+, 420 games | 840 | 78.2 | +12.5 / 12.6 / 0.71 | 0.0 / 2.3 / 0.96 | +2.9 / 6.6 / 0.75 |
| **Held out, 112 games** | 224 | 74.5 | +15.3 / 15.3 / 0.83 | **+0.4 / 2.4 / 0.97** | +4.4 / 7.2 / 0.82 |

Held out, 95% intervals from resampling whole games: the mean error goes from 13.6 to 17.1 before to
-0.1 to +0.9 after, the mean absolute error from 13.6 to 17.1 before to 2.1 to 2.7 after. 72% of the new
numbers are within 3 points of Chess.com's and 91% within 5. The largest miss is 10.7.

Held-out games by group, mean error / mean absolute error:

| Group | Players | Before | After |
| --- | ---: | ---: | ---: |
| Below 800 | 31 | +25.6 / 25.6 | +0.4 / 3.0 |
| 800 to 1099 | 31 | +16.6 / 16.6 | +0.4 / 2.3 |
| 1100 to 1399 | 34 | +17.6 / 17.6 | +0.5 / 2.2 |
| 1400 to 1699 | 30 | +15.8 / 15.8 | +0.5 / 2.1 |
| 1700 to 1999 | 33 | +13.2 / 13.2 | +1.3 / 3.0 |
| 2000 to 2299 | 31 | +10.1 / 10.1 | +0.6 / 2.1 |
| 2300 and up | 34 | +8.5 / 8.5 | -0.8 / 1.7 |
| Rapid | 98 | +16.6 / 16.6 | +0.7 / 2.1 |
| Blitz | 84 | +13.7 / 13.7 | +0.1 / 2.2 |
| Bullet | 42 | +15.3 / 15.3 | +0.5 / 3.2 |
| Won | 109 | +12.3 / 12.3 | +0.3 / 2.3 |
| Lost | 109 | +18.2 / 18.2 | +0.6 / 2.5 |
| Up to 20 own moves | 32 | +16.0 / 16.0 | +0.2 / 2.5 |
| 21 to 40 | 140 | +16.4 / 16.4 | +0.4 / 2.5 |
| More than 40 | 52 | +11.8 / 11.8 | +0.5 / 2.0 |
| No Blunder | 99 | +11.0 / 11.0 | +0.5 / 2.3 |
| One | 82 | +15.5 / 15.5 | +0.5 / 2.4 |
| Two | 26 | +22.9 / 22.9 | +0.6 / 2.2 |
| Three or more | 17 | +27.1 / 27.1 | -0.9 / 2.8 |
| Less than 15% Book | 179 | +15.1 / 15.1 | +0.3 / 2.3 |
| 15% Book or more | 45 | +15.8 / 15.8 | +0.8 / 2.6 |
| Chess.com says below 65 | 49 | +30.0 / 30.0 | +1.5 / 2.8 |
| Chess.com says 95 or more | 5 | +0.9 / 0.9 | 0.0 / 0.9 |

The six drawn results are left out of the table. Seven held-out games, picked by rank from the weakest to
the strongest pair of Chess.com accuracies (White / Black):

| Rating | Time control | Moves | Chess.com | Before | After | Lichess method |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1600 | blitz | 22 | 55.9 / 41.6 | 87.9 / 81.9 | 57.0 / 42.8 | 65.7 / 60.0 |
| 1300 | rapid | 37 | 62.2 / 68.9 | 85.6 / 89.5 | 60.9 / 67.8 | 49.4 / 59.3 |
| 1000 | rapid | 39 | 69.9 / 73.6 | 87.5 / 89.4 | 69.3 / 72.2 | 50.4 / 73.8 |
| 2200 | blitz | 77 | 77.8 / 76.1 | 91.3 / 92.0 | 85.0 / 81.1 | 88.2 / 86.1 |
| 2500 | rapid | 35 | 85.7 / 77.4 | 93.6 / 88.8 | 83.6 / 75.6 | 92.9 / 86.4 |
| 2400 | blitz | 31 | 90.1 / 80.4 | 92.6 / 91.8 | 87.9 / 81.4 | 92.4 / 81.5 |
| 1800 | rapid | 25 | 96.6 / 81.5 | 97.0 / 89.2 | 94.5 / 81.5 | 95.4 / 85.1 |

## Why it was too high

The scores per loss band (100 / 95 / 88 / 75 / 55 / 25) were a guess that was never compared with a real
accuracy. Development games, one change at a time to the old method:

| Change | All ratings | 2300+ |
| --- | ---: | ---: |
| Old method | +15.5 / 15.6 / 0.81 | +12.5 / 12.6 / 0.71 |
| **Fitted penalty** instead of the band scores | -3.1 / 5.4 / 0.88 | -5.6 / 7.6 / 0.82 |
| **Logistic win curve** instead of the class curve, same band scores | +16.0 / 16.0 / 0.90 | +13.4 / 13.4 / 0.92 |
| No discount for repeated Blunders | +13.5 / 13.6 / 0.88 | +10.2 / 10.3 / 0.84 |
| Score by the shown class, Miss as Mistake | +14.5 / 14.6 / 0.86 | +11.1 / 11.3 / 0.83 |
| Book left out | +13.9 / 14.1 / 0.74 | +11.3 / 11.6 / 0.65 |
| Fitted penalty and logistic curve | -0.9 / 2.7 / 0.97 | -1.4 / 2.6 / 0.97 |

1. **Bad moves cost far too little.** This is nearly all of the bias. Fitted freely, the band scores want a
   Blunder at about -180, which no scale from 0 to 100 can hold.
2. **The wrong curve.** This adds little bias but most of the scatter. Chess.com's accuracy does not follow
   the expected points its move classes follow. The class curve is nearly flat beyond +6, while accuracy
   still charges for a drop from +10 to +6. A rating term makes it worse as well: with it the error below
   2300 doubles. Accuracies compare on one scale for everyone.
3. **The discount for repeated Blunders** was worth about 2 points and is not visible in the data.
4. **Labels and bands differ**, but it barely matters. Of 369 development Misses, 212 scored as a Blunder,
   133 as a Mistake and 24 as better than that. Of 727 Mistakes, 94 scored better than a Mistake and 199 as
   a Blunder. The new formula reads the evaluations, so the label no longer sets the price.
5. **Book as perfect and Forced left out are right.** Leaving Book out of the new formula raises the error
   from 2.5 to 4.2, counting Forced as perfect to 2.7.

**The engine is not the cause.** The 420 stronger games also carry Chess.com's own labels and evaluations. The
old method reads +11.2 there with Chess.com's evidence and +12.5 with ours. The new formula has a mean absolute
error of 1.8 with Chess.com's evidence and 2.3 with ours, so different engines and depths account for about
half a point of the error that is left.

The **class bands and the class curve are not in question**. They still reproduce Chess.com's labels
([grading 16](grading-16.md)). Chess.com simply does not use the same curve for both.

## The formula

Per move, from the mover's side, with the stored evaluations converted to Chess.com's centipawns
(`chesscom.rs`):

```text
W(cp)    = 1 / (1 + exp(-0.003 * cp))          mate = 1 or 0
penalty  = 200 * (1 - exp(-5 * max(0, W(before) - W(after))))
accuracy = max(0, 100 - mean(penalty))
```

Book, Best, Great and Brilliant cost 0 and Forced moves are left out. From a level position a move that
drops 25 Stockfish centipawns costs 14 points, one that drops 100 costs 64, and walking into mate costs 184. The
mean spreads that over the game.

The shape came first, from Chess.com's own evaluations of 814 development games: with the constants and
the intercept free, the fit gives 0.0026, 5.9, 202 and an accuracy of 100.3 for a game without losses, with a
correlation of 0.985. A penalty above 100 is what makes one collapse weigh on the whole game; capping it at 100
doubles the error. The constants were then fitted on both development samples with our Stockfish
evaluations (0.0027, 5.0, 208) and rounded, which costs 0.05 points of error at most. The optimum is flat, so more digits
would mean nothing.

A move never costs less when it gets worse. Each phase uses the same penalties, so the whole game is the
average of its phases weighted by moves, except where the floor at 0 cuts in.

## Depth and date

Both were checked after the held-out score and changed nothing. Mean error / mean absolute error:

| Search | Games | This search | 250,000 nodes, same games |
| --- | ---: | ---: | ---: |
| Depth 18, the standard pass of the app | 23 | -0.5 / 2.1 | -1.4 / 2.6 |
| 60,000 nodes | 108 | +0.5 / 3.0 | +0.7 / 2.5 |

The number moves by 1.1 points on average between depth 18 and 250,000 nodes, so a quick pass gives a
usable accuracy.

| Games from | Players | Before | After |
| --- | ---: | ---: | ---: |
| December 2023 | 28 | +17.4 / 17.4 | +1.8 / 3.9 |
| January 2025 | 22 | +18.5 / 18.5 | +2.9 / 5.0 |
| December 2025 | 30 | +13.4 / 13.4 | +0.3 / 2.8 |

On Chess.com's own evaluations the mean error is steady from November 2025 to November 2026 (between +0.9 and
+1.9 in every month). Older games fit less well. The samples are small, but it suggests that Chess.com
changed its engine or formula during 2025. The formula describes current reviews.

## What changes for users

- Nearly every Chess.com-style number drops, in the held-out games by 12.5 points at the median and by 32 in
  the worst twentieth. In 96% of those games it names the same player as Chess.com as the more accurate
  one, up from 88%.
- **Own version, `openply-grading-19`.** Stored accuracies are only recomputed when the rules version changes.
  Grading 18 is unreleased, but builds of `main` have already stored games under it, and those would have kept
  the old numbers next to new ones. No move class changes, and nothing is searched again.
- Insights reads the stored numbers. Regrading a game gives it a new revision, which retires its cached facts, so
  `FACTS_RULES_VERSION` stays. Until a game is regraded it keeps its old number, as with every version.
- With the Chess.com-style method selected, the peer comparison and skill profile in Insights now get numbers on the
  scale of their reference table (61 below 800 to 91 above 2200). Before, nearly everyone looked far above their
  peers. Accuracies also spread more, so findings that compare phases by a fixed 4 points can appear more often.
- The game rating estimate uses centipawn loss, not accuracy, and does not change.
- The accuracy after a retry was computed by a third formula in the interface. It now uses this one.

## Data

Chess.com's public game archive lists `accuracies` for reviewed games. No page was scraped, nothing was requested
in an account, and players, links and game ids stay out of the repository.

- **All ratings.** Rated live games of December 2026 with an accuracy and at least 10 moves each, found through the
  public member list of one large club and then opponents of opponents. Seven rating bands, rapid, blitz and
  bullet mixed, and **no player twice**, so development and held-out games share nobody.
- **2300+.** The [open-brilly-finder](https://github.com/Dash1971/open-brilly-finder) games of the grading
  fixtures, joined with their public accuracies. The 191 benchmark games were not looked at.

Stockfish 18, one thread, MultiPV 3, 250,000 nodes per position, as in the grading fixtures.

## Freeze

Committed as `dd80f0e` before any held-out game was selected or evaluated. The formula is the one above.

The three constants were fitted on development games only and rounded. The check: rated live games
from December 2026 between players who appear in no development game, about equal numbers per rating
band, scored once. The change ships if it lowers both the mean absolute error and the size of the
mean error against the present method, overall and in every rating band.

Both conditions held.

## Limits

- The true formula is unknown. This one fits well, but it is not Chess.com's.
- Players choose which games they review, so very short or uninteresting games may be rare here.
- Below 65 the new number is still about 1.5 points too high, and near perfect games 1 to 2 points too low in
  development.
- Chess.com also charges a little for slower mates. The formula does not, because our mate distances differ.
- Accuracies Chess.com gave before late 2025 can differ more.
- Daily games, variants and games from a set position were not tested.

## Reproduction

`fetch.py` and `sample_low_rated.py` in [tools/openply-accuracy](../tools/openply-accuracy/README.md)
collect a corpus, `evaluate.py` runs the engine and `reference.py` compares the accuracies and refits the constants.
