# Grading 18: forced choices and what a mistake really cost

## Freeze

Written and committed before any fresh game was graded.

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
