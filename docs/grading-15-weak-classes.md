# Grading-15: the weak classes

Grading-14 fixed Brilliant. The rest of the table stayed weak: on the 191 held-out games Mistake
recall was 34.8%, Miss recall 42.2%, Blunder precision 41.5% and Great F1 53.4%. Moving the
bands does not fix that ([earlier experiments](grading-15.md)): evaluation alone does not carry the
information these labels depend on. This revision adds the missing inputs instead.

## Result on the held-out games

191 games, 14,904 Chess.com labels, never used for fitting or selection and scored once, after the
rules were frozen. *Before* is grading-15 with only the mating-sacrifice rule. Precision / recall / F1, %.

| Class | Before | After | F1 |
| --- | ---: | ---: | ---: |
| Mistake | 63.1 / 34.8 / 44.8 | 62.1 / 56.6 / 59.2 | **+14.4** |
| Miss | 63.0 / 42.2 / 50.5 | 71.9 / 61.0 / 66.0 | **+15.5** |
| Blunder | 41.5 / 70.1 / 52.1 | 73.1 / 62.5 / 67.4 | **+15.3** |
| Great | 55.8 / 51.1 / 53.4 | 73.4 / 58.6 / 65.2 | **+11.8** |
| Book | 92.6 / 67.0 / 77.8 | 98.1 / 81.0 / 88.7 | **+10.9** |
| Good | 26.3 / 36.8 / 30.7 | 30.2 / 40.3 / 34.5 | +3.8 |
| Best | 75.3 / 71.5 / 73.4 | 78.0 / 73.7 / 75.8 | +2.4 |
| Inaccuracy | 32.3 / 46.6 / 38.1 | 35.1 / 46.8 / 40.1 | +2.0 |
| Excellent | 44.9 / 51.0 / 47.8 | 45.7 / 49.6 / 47.6 | −0.2 |
| Brilliant | 84.2 / 80.3 / 82.2 | 84.2 / 80.3 / 82.2 | 0.0 |
| **All labels** | **8,792 (59.0%)** | **9,491 (63.7%)** | **+699 moves** |

**The cost:** Blunder recall falls from 70.1% to 62.5%. The old rule called 492 Blunders to find 204
of 291; the new one calls 249 and finds 182. Most of the 22 lost ones are now Mistakes. The earlier
experiments rejected any drop in Blunder recall. This revision accepts one because false Blunders
fall from 288 to 67.

Good and Inaccuracy remain weak. They sit between two loss cutoffs, and the evaluations behind the
labels come from Chess.com's engine, not from the Stockfish search used here.

## What changed

**1. Material separates a Blunder from a Mistake.** The grader now follows the engine's reply for up
to seven plies and counts what the mover is really down once the exchanges settle
(`openply-analysis/src/material.rs`). A loss above 0.20 with the material still level is a Mistake.
The mirror case is a lost position, where expected points have no room left to fall. Two or more
units shed there is a Mistake even if the loss reads as 0.01 (EP below 0.15), or above 0.05 in a losing
position (EP below 0.35). Below 1000 the second rule is off: only 7 of 27 such moves are Mistakes.

**2. Forced mates follow a table, not the curve.** Letting go of a mate in three or less is a Miss
whatever remains. A longer one is a Miss if the win went with it and Good if not. Dawdling with a
short mate, walking into a mate and shortening one have fixed classes too. See
[Review §3.5](review-spec.md#35-forced-mates-and-decided-positions-rules-openply-grading-15).

**3. Great can punish a mistake.** The engine's first choice right after the opponent gave away 0.20
is Great when it reaches an advantage and beats the runner-up by 0.02. Captures that plainly win
material are not Great, except below 1000, where taking what was left hanging is a find. Won
positions are excluded only if the alternative also keeps the win (above 0.70, was 0.50).

**4. Miss drops the 50% give-back rule.** Any Mistake-sized loss after an opponent's 0.10 error counts
if the mover was not lost, and if the move costs no more than the gift plus 0.10 (0.20 when no
material goes).

**5. Book is a property of the position.** Transpositions back into the opening count, so Book is no
longer one unbroken run. A generated list, `grading-book.txt`, adds 1,299 positions Chess.com
labels Book and removes 107 it does not. It comes from the 814 development games.

**6. The loss comes from one search.** The best and the played move are compared in the search that
ranked them. The later search decides only when it finds the move more than 0.10 worse, or when a
mate changed hands. The stored loss is the graded one.

**7. The rating slope is 0.035, not 0.07.** The old value was an assumption. With every other rule
equal, 23 reviewed games between players rated 368 to 1207 match 458, 503, 523, 523 and 494 of 821
labels at slopes of 0, 0.02, 0.035, 0.05 and 0.07. They cannot separate 0.035 from 0.05. The calibration
game broke the tie (46 of 61 against 44). Players below 2300 are therefore graded more strictly
than before, the more so the lower the rating.

## How it was tested

| Sample | Use | Labels | Before | After |
| --- | --- | ---: | ---: | ---: |
| open-brilly-finder, 120 + 339 games | fitting | 35,522 | 57.7% | 64.7% |
| Public reviews below 1500, 11 complete and 12 partial games | fitting | 821 | 57.4% | 63.7% |
| open-brilly-finder, 354 games | validation | 27,200 | 57.3% | 61.4% |
| Public reviews below 1500, 5 complete games | scored once | 617 | 64.8% | 65.8% |
| Public reviews below 1500, 6 partial games | scored once | 58 | 41.4% | 63.8% |
| open-brilly-finder, 191 games | scored once | 14,904 | 59.0% | 63.7% |
| kjsdiweh calibration game (763 / 670) | regression floor of 75% | 61 | 46 | 46 |

The fitting row flatters Book, whose list was built from those games. The validation row used a list
built without its own games, but earlier versions of the rules had been checked on it, so the
191 held-out games are the independent estimate.

- The five complete low-rated games improve by only six moves. Miss F1 rises from 53 to 79, but Good falls
  from 49 to 44 and Inaccuracy from 49 to 48. This sample is too small to call an improvement.
- The calibration game was looked at while developing. The king-step rule (stepping out of check in
  a won position with under four legal moves is Best) was found there, then checked on the
  development games: 11 of 27 such moves are Great, against 6 of 7 by other pieces.
- One recorded label is now missed: 10...e5 in the `missed-brilliant-bxf7` game has a loss of 0.0207
  and reads Good where Chess.com says Excellent. The review marks it as a boundary call.
- Most labelled games come from accounts that post Brilliants, and the held-out players are strong.
  The evidence between 1200 and 2300 is thin.

## Reproduction

```sh
python3 tools/openply-parity/tools/benchmark.py --check
python3 tools/openply-parity/tools/grading_book.py --obf ../open-brilly-finder --validate
cargo test --locked -p openply-analysis -p openply-coach -p openply-parity
```
