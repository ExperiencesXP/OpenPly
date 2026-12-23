# Grading 17 move trials

## Freeze

Select on the 420 development games (32,623 labels) at `bd18b6c`. Keep the
191 benchmark games for regression only. Replay each change separately from
the same saved lines with the default settings. Leave the EP bands alone.

| Trial | Hypothesis | Development F1 (%) | Exact matches out of 32,623 |
| --- | --- | --- | ---: |
| Baseline | Grading 17 including #170 | | 22,914 |
| threat | Credit a near-best non-capture that ignores a newly attacked piece. Exclude promotions, repeat offers and declined decoys. | Brilliant 82.342 → 83.019 | 22,921 |
| shared | In an already lost position, skip the material penalty when the best line sheds at least as much. | Mistake 65.412 → 65.884 | 22,941 |
| damage | Remove the previous gift when the reply and answer leave a deficit that the best line avoids over those three plies. | Miss 67.125 → 67.205, Blunder 67.302 → 68.979 | 22,932 |

Require a strict F1 gain for the target on both development and fresh games,
with no other class losing more than 0.5 percentage points on either.
The smallest F1 change for another class in development was zero. Treat
absent classes and unchanged predictions as insufficient evidence of a gain.

Use the two historical ChessProfessor transcripts for a fresh all-class
check. Separately check Brilliant on the reviewed Master 19 sample games
and the covered classes on the two eloholic games below 1500. A partial
review cannot certify the other classes. Exclude overlap with prior games.
Use Stockfish 18 AVX2, one thread, MultiPV 3 and 128 MiB hash cleared per
game, 100,000 nodes per position on the small panels and 20,000 on the
larger binary panel. Score the frozen predictions once. Do not select
variants on these games.
