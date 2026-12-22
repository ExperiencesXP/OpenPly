# Grading 17 — Critical replies and checkmate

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

## The king's only legal move

The rule above still left Great open to a king with a single legal square when fewer than
four replies were legal, or from 0.90 EP. In the 611 public games in this repository the
king's only legal move was played out of check 228 times with a block or capture also legal.
Chess.com calls none of them Great: 165 are Best and 63 are weaker classes. Grading 17
called 22 of them Great, all labeled Best (16 in development games, six on the benchmark).
By contrast, 121 of 1,704 king moves with a second legal square are labeled Great.

Such a move is therefore never Great, whatever the evaluation or the number of replies.
On the benchmark this corrects six labels and breaks none, for an expected 10,211 of 14,904.
Great precision rises from 69.8% to 70.5% and F1 from 67.4% to 67.8%.

These games suggested the rule, so the figures are in-sample and need a check on fresh games.
They come from a separate replay of the frozen lines that matched all 885 comparable in-check
and mating predictions of the committed baseline.

## When the best move ends the game

After the check-evasion change, the benchmark had 204 Great moves graded Best
and 181 Best moves graded Great. Six of the latter delivered checkmate. Across
all 1,005 previously reviewed games, all 251 moves delivering checkmate had
explicit Best labels. Excluding checkmate from Great fixed seven development
moves, six benchmark moves and eight in the previous 394 games. No other grade
changed. The board decides whether the move mates. A move that sets up mate
can still earn Great, and earlier rules such as Forced and Brilliant still apply.

### Independent check before implementation

We froze two exclusions against commit `aec554f` before scoring additional
games. The second covered a pawn that takes the pawn that just advanced,
outside check, without giving check, promoting or capturing en passant.
We required better exact agreement and Great F1 in development and on the
benchmark. On fresh games we required at least five changes, at least twice
as many unmarked moves as Great markers removed, and higher Great-marker F1
at both search budgets.

We used the [collector-a and collector-b PGNs](https://github.com/Dash1971/open-brilly-finder/tree/2b9ce539d27187beb23a8a7f785713da0e1e903f/archive/research/brilliants-training-overnight-2026-11-03)
from the same source. We kept annotated games, excluding known game IDs and
duplicate first 30 plies (origin and destination). This left 339 games and
27,996 plies. Filtering previously seen and repeated positions by the first
four FEN fields left 24,857 plies with 1,171 Great markers.

The exports use `$1` for Great and omit many ordinary grades. On excluded
overlapping games, 221 of 307 previously labeled Great moves had this marker.
An unmarked move cannot establish Best. This check measures agreement with
the markers, and the players may overlap with earlier samples.

Stockfish 18 used one thread, MultiPV 3 and 128 MiB hash cleared per game.
The second pass replaced evaluations around both candidate types (before,
after and one position earlier) with 125,000-node searches. Each comparison
used identical lines for the two classifiers.

| Search | Exclusion | Unmarked removed | Great markers removed | Great-marker F1 before → after |
| --- | --- | ---: | ---: | ---: |
| 20,000 nodes | Checkmate | 6 | 0 | 61.63% → 61.79% |
| Targeted 125,000 | Checkmate | 6 | 0 | 62.33% → 62.48% |
| 20,000 nodes | Pawn capture | 20 | 13 | 61.63% → 61.39% |
| Targeted 125,000 | Pawn capture | 20 | 21 | 62.33% → 61.63% |

Both searches changed the same six checkmates. None of the 69 checkmates
in the fresh games carried a Great marker. The small number of changes limits
confidence in the size of the gain. The pawn rule fixed ten benchmark errors
but lost five correct Great labels and failed both fresh checks. We dropped it.

To isolate checkmate in the replay CSV, compare `evasion` with `refined`.
Exact benchmark matches rise from 10,199 to 10,205 of 14,904. Great F1 rises
from 67.13% to 67.44%. Before the only-king-move rule, the remaining 379 Great/Best disagreements include
204 missed Greats and 175 extra Greats.
