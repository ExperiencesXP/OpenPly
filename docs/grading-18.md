# Grading 18: forced choices and what a mistake really cost

Three rules ship. Two more passed in development, showed no gain on fresh games and were removed.

1. **Only safe escape.** A hanging piece, pawns included, moved to the only square where it loses
   nothing to a capture is never Great. The threat dictates the move, however bad the rest is.
2. **King choice in a won position.** With fewer than four legal replies, a king step out of check can be
   Great if it is the engine's first choice, another king move is legal and the runner-up loses more
   than 0.20. Grading 17 already allowed this outside won positions.
3. **Late pawn.** A loss above 0.20 that costs one pawn, after a quiet reply and a quiet answer, is a
   Mistake instead of a Blunder. The position got worse, but the move did not drop the pawn.

## Results

| F1 | Development, 420 games | Benchmark, 191 games | Second check, 394 games |
| --- | --- | --- | --- |
| Brilliant | 83.02 | 82.98 | 81.22 |
| Great | 69.88 → 72.96 | 67.76 → 70.92 | 70.76 → 73.77 |
| Best | 80.11 → 80.64 | 78.44 → 78.90 | 79.89 → 80.43 |
| Excellent | 54.72 | 51.94 | 55.29 |
| Good | 41.44 | 39.34 | 40.19 |
| Book | 99.98 | 94.86 | 100.00 |
| Inaccuracy | 49.99 | 45.51 | 46.06 |
| Mistake | 66.85 → 67.95 | 63.31 → 63.96 | 65.87 → 66.80 |
| Miss | 67.34 → 67.46 | 67.55 → 67.76 | 67.63 → 67.59 |
| Blunder | 67.21 → 69.08 | 70.94 → 72.01 | 70.53 → 72.01 |
| Forced | 99.84 | 99.74 | 100.00 |
| Exact matches | 23,064 → 23,226 of 32,623 | 10,247 → 10,307 of 14,904 | 21,432 → 21,575 of 30,169 |
| Same, movers below 1500 | 14 → 14 of 19 | 0 → 0 of 0 | 45 → 46 of 73 |

The benchmark is a regression check: only totals were read. The second check uses the 394 games grading 17
called fresh. They were not looked at for these rules, but earlier versions were fitted and
checked on them.

**Fresh games**, scored once after the freeze. Unmarked moves count as "other", so the
remaining classes cannot be scored.

| Hits / calls / labels, F1 | marked, 21 games, 1755 plies | exports, 9 games, 934 plies | exports below 1500, 5 games, 445 plies |
| --- | --- | --- | --- |
| Brilliant | 7 / 15 / 7, 63.64 | 3 / 3 / 3, 100.00 | 3 / 3 / 3, 100.00 |
| Great | 45 / 72 / 71, 62.94 → 47 / 71 / 71, 66.20 | 20 / 27 / 25, 76.92 → 20 / 25 / 25, 80.00 | 15 / 20 / 18, 78.95 → 15 / 19 / 18, 81.08 |
| Inaccuracy | 54 / 117 / 120, 45.57 | 14 / 26 / 35, 45.90 | 6 / 11 / 15, 46.15 |
| Mistake | 95 / 133 / 146, 68.10 → 100 / 139 / 146, 70.18 | 11 / 21 / 20, 53.66 → 11 / 22 / 20, 52.38 | 6 / 10 / 14, 50.00 |
| Miss | 24 / 33 / 42, 64.00 | 6 / 11 / 6, 70.59 | 4 / 9 / 4, 61.54 |
| Blunder | 18 / 31 / 18, 73.47 → 17 / 25 / 18, 79.07 | 9 / 12 / 10, 81.82 → 8 / 11 / 10, 76.19 | 7 / 10 / 8, 77.78 |

| Rule | Marked games, F1 | Moves changed there | Decision |
| --- | --- | --- | --- |
| king | Great 62.94 → 64.83 | 2, both right | ships |
| escape | Great 64.83 → 66.20 | 3 false Greats gone, none lost | ships |
| late pawn | Blunder 73.47 → 79.07, Mistake 68.10 → 70.18 | 6, five right, one Blunder lost | ships |
| fresh deficit | no change | 0 | removed |
| shared capture | no change | 0 | removed |

On the 14 counted games the distance between called and reviewed counts stays at 228 for all 28
players and at 192 for the 23 below 1500: two fewer extra Greats and two fewer extra Blunders
against two more extra Bests and two more extra Mistakes.

## What it means for existing games

Grades are recomputed from the stored engine lines, without a new search. The update dialog offers it for
all games at once. In development 198 of 32,623 moves change, about 6 in
1,000, spread over 156 of the 420 games. Only Great, Best, Mistake, Miss and Blunder are involved. Accuracy and the stored loss
stay the same.

## Freeze

Written and committed (`e2b45ce`) before any fresh game was graded. Unchanged since.

Five candidate rules, chosen on the 420 development games (32,623 labels) only. The code is the
parent of the commit that adds this file. The benchmark had been run once by then to have its file
ready, and nobody had looked at the result.

| Candidate | Rule | Target | Development F1 | Changed moves |
| --- | --- | --- | --- | ---: |
| escape | Moving a hanging piece to its only safe square is never Great. | Great | 70.274 → 72.963 | 109 |
| king | In a won position with fewer than four replies, a king step out of check can be Great if it is the first choice, another king move is legal and the runner-up loses more than 0.20. | Great | 69.878 → 70.274 | 9 |
| late pawn | A loss of Blunder size that costs a single pawn is no Blunder when the reply and the answer to it are both quiet (no capture, check or promotion). | Blunder | 67.213 → 69.075 | 80 |
| fresh deficit | Not a Miss when the move is behind in material after the reply and the answer while the best line is exactly level after the same three plies. | Miss | 67.459 → 68.286 | 47 |
| shared capture | Without a chance to miss, a loss of Blunder size is no Blunder when both lines start with an answered capture and the best line sheds at least as much. | Mistake | 68.004 → 68.444 | 28 |

Each row starts from the rows measured before it, in the order king, escape, late pawn, fresh deficit,
shared capture. No two rules change the same development move, and no class loses F1 to any of them.

**Fresh games.** All 1,005 games of the usual label table have been used, 394 of them as the fresh
games of grading 17. The new ones are pinned in
[fresh_reviews.py](../tools/openply-parity/tools/fresh_reviews.py), which refuses a game that shares
its first 30 plies with an earlier source:

- **marked**, 21 games (1,755 plies, players rated 2480 to 3358) with every Brilliant, Great, Inaccuracy,
  Mistake, Miss and Blunder marked. **This panel decides.**
- **exports**, 9 games (934 plies) with review glyphs. An unmarked move is not certain to be ordinary, so
  this panel is reported and decides nothing. Four of the games are below 1500.
- **counted**, 14 games (759 plies, about 1100 to 1700) with the number of moves per class and player.
  Reported, decides nothing.

Stockfish 18, one thread, MultiPV 3, 128 MiB hash cleared per game, 250,000 nodes per position, as in
the larger development set.

**Decision.** A rule ships only if the F1 of its target rises strictly on the marked panel and no other
covered class loses more than 0.5 points there. A rule that changes nothing there has shown no gain
and does not ship. Scored once, with no variant chosen afterwards.

**Second check, not fresh.** The 394 table games that grading 17 used as fresh have complete labels and
were not looked at for these rules, but earlier versions were fitted and checked on them. They are
reported next to the fresh games and cannot rescue a rule that fails there.

## Dropped after the fresh check

**fresh deficit** and **shared capture** changed no move on the marked games and none on the exports, so
they have shown no gain and do not ship. On the counted games fresh deficit moved one Miss and one
Blunder in the right direction (distance 228 to 226), which decides nothing. Both may be right. In
development they were worth 26 and 16 matches, and a larger set of fresh reviews could settle it.
Shared capture also has the weaker reason: in only 7 of its 28 moves do both lines capture on the same square.

## Dropped before the freeze

**Ties in decided positions.** A move that no stored line contains, in a position above 0.90 or below
0.10, would be Excellent instead of a tie for Best. In development it corrects 54 moves and breaks 32
(Excellent +0.547). But the grade then depends on how many lines were stored: cut to two
lines, it corrects 97 and breaks 85, and Best loses F1. No fresh source marks Excellent
either.

**Other trials**, all on the development games, as changes in F1 points. They were replayed outside the
grader from its stored facts, and several pass the bar with a worse reason or a smaller gain than the
rule that was kept.

| Trial | Changed moves | Exact matches | Target |
| --- | ---: | ---: | --- |
| Any safe rescue of a hanging piece is not Great | 391 | −36 | Great −5.738 |
| The only safe move, without checking that the piece hangs | 274 | +4 | Great −2.812 |
| A hanging piece with one legal move that is also safe | 57 | +56 | Great +1.381 |
| Only safe escape without pawns | 49 | +49 | Great +1.181 |
| No condition on won positions with few replies | 10 | +10 | Great +0.447 |
| First choice with check after a 0.20 gift, smaller gap | 14 | +11 | Great +0.480 |
| The search after the move also clears the 0.10 gap | 29 | +9 | Great +0.596 |
| Late pawn, only the reply quiet | 98 | +42 | Blunder +1.455 |
| Late pawn, the move itself quiet too | 75 | +39 | Blunder +1.613 |
| Quiet reply and answer, any size of material loss | 154 | +15 | Blunder −1.717 |
| `damage` of grading 17, unchanged | 77 | +18 | Miss +0.088 |
| Material shed by both lines ignored on every Blunder | 81 | +22 | Blunder −0.113 |
| Same, only on the same capture square | 8 | +4 | Mistake +0.120 |
| An earlier material Mistake counts as a gift | 16 | +4 | Miss +0.329 |
| No limit on the harm when the best line wins material | 46 | 0 | Miss +0.495 |
| A quiet move that passes up a winning capture | 16 | +9 | Miss +0.601 |
| A tie is refused when the best reply shows a deficit | 102 | −8 | Excellent +0.077 |
| A move the previous line expected ties more easily | 72 | +24 | Best +0.118 |
| Two later searches within 10 cp make a tie | 172 | −13 | Best −0.061 |

The last two Miss trials give up the limit that keeps a collapse from being called a missed chance. No
rule was found for Good or Inaccuracy, and the published loss bands stay as they are.

## How much is left

A gradient-boosted model, cross-validated by game on 40 stored inputs per move, reaches 23,229
development matches, 3 more than these rules. In no class is it more than about 1.6 F1
points better. Rules on the saved lines have little left to gain. Of 1,863 Excellent moves graded Best in
grading 17, 1,083 are the engine's own first choice, so the two engines simply prefer different moves.

## Limits

- The fresh evidence is thin. On the marked games the rules change 2, 3 and 6 moves, and the 95%
  intervals of the king choice, the escape and Blunder all reach down to zero.
- On the exports the late pawn changes one move and is wrong there. That costs Blunder 5.6 and Mistake
  1.3 points on ten and twenty labels. The exports do not decide, as frozen, but this is the rule to
  watch. A quiet line can still win a pawn by force, and then the move was a Blunder: 14 of the 80 in
  development.
- Static exchange looks at one square. An escape that is hard to see for another reason
  loses Great as well. None of the 733 development moves with the fact is labelled Great.
- Players below 1500 are barely covered: 19 labels in development without a change, 73 in the second check
  with one more match, and five export games where one false Great goes.
- The late pawn counts as a loss without material, so such a move may also be a Miss up to 0.20 beyond the
  opponent's gift instead of 0.10. In development this decides five moves, three of them right.

## Reproduction

```sh
cargo build --locked --release -p openply-analysis --example parity_sweep
python3 tools/openply-parity/tools/rule_trials.py save after.json
python3 tools/openply-parity/tools/rule_trials.py diff before.json after.json --target great
python3 tools/openply-parity/tools/benchmark.py --check
```

`before.json` comes from the same commands on grading 17. `fresh_reviews.py` lists the steps for the fresh
games. Its inputs carry player names and stay outside the repository.
