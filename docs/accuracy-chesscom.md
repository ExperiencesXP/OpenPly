# Chess.com-style accuracy: measured against real reviews

## Freeze

Written before any held-out game was selected or evaluated.

Per move, from the mover's side, with the stored evaluations converted to Chess.com's centipawns:

```text
W(cp)    = 1 / (1 + exp(-0.003 * cp))          mate = 1 or 0
penalty  = 200 * (1 - exp(-5 * max(0, W(before) - W(after))))
accuracy = max(0, 100 - mean(penalty))
```

Book, Best, Great and Brilliant cost 0. Forced moves are left out. No repeated-blunder discount and no
rating term.

The three constants were fitted on development games only and rounded. The check: rated live games
from December 2026 between players who appear in no development game, about equal numbers per rating
band, scored once. The change ships if it lowers both the mean absolute error and the size of the
mean error against the present method, overall and in every rating band.
