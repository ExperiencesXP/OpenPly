# Grading 17 — Critical replies to check

In a position with at least four legal replies, the king may have only one safe
square even when several pieces can block. Count a king escape as a choice only
when a *different* king move is legal. For a block or capture by another piece,
one legal king move suffices.

This lifts the routine check-evasion exclusion only for the engine's first choice,
below 0.90 expected points (EP), when the runner-up trails by more than 0.20 EP.
The existing gates for recaptures, obvious captures, loss and position quality
remain. A missing second line cannot trigger the exception.

## Why the rule changed

Of the eight false positives from the initial Save experiment on the 191-game
benchmark, five had a single king destination and used it (Kb8, Kh7, Kc8, Kf1,
Kh8). Nbd2 had no king escape. The refined rule leaves those six as Best. Ke4
in game 135 at ply 117 and Bf5 in game 145 at ply 34 remain false positives.
All eleven correct changes survive, including a repeated Kd8 position in game
42. These games informed the rule, so they serve as regression cases.

| Sample | Original fixes | Original false positives | Refined fixes | Refined false positives |
| --- | ---: | ---: | ---: | ---: |
| 420 development games | 29 | 10 | 28 | 7 |
| 191 benchmark games | 11 | 8 | 11 | 2 |
| 394 additional games, excluding overlapping positions | 27 | 13 | 26 | 8 |

## Fresh validation

Before implementing the change, we froze the extra king-move requirement and
tested the remaining 394 games from the same open-brilly-finder source. We
excluded games sharing a first-30-ply sequence with the 611 replay games.
Of 30,169 plies, 26,841 remained after excluding positions matching any prior
board, turn, castling rights and en passant field. One of the initial Save
changes was excluded this way. The sample comes from the same Brilliant-gallery
accounts and is fresh for this comparison only.

Stockfish 18 used one thread, MultiPV 3 and 128 MiB hash cleared between games.
We searched checks with at least four replies and the positions immediately
after them at 100,000 nodes, using 3,000 nodes elsewhere. The comparison used
the same lines for all three classifiers. A separate python-chess legal move
check predicted the refined labels. The Rust implementation reproduced those
predictions across all 26,841 included plies.

Among the 40 affected fresh positions, the refinement prevented five false
positives but lost one correct Be7 (game 260, ply 26). It gained four exact
matches over Save and 18 over grading 16. The small number of changes limits
how precisely we can estimate the gain in other games.

Run `python tools/openply-parity/tools/great_best.py --heldout --changes changes.csv`
for the 191-game regression, or omit `--heldout` for development games.
