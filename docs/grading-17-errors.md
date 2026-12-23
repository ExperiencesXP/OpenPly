# Grading 17: Mistakes and Inaccuracies

A second round on the two classes that are confused most often with their neighbors.
Three rules were kept. Two shifted loss bands scored higher in development and were dropped.

## Method

Rules were chosen on the 420 development games (32,623 labels) and checked once on the
191 benchmark games (14,904 labels), all from saved engine lines. A rule stays if the F1 of its
class rises on both sets and no other class loses more than 0.5 points on either.
The benchmark games had informed earlier grading 17 rules, but not these.

## What the errors look like

In development, the largest confusions around these classes were Good graded Inaccuracy (594),
Inaccuracy graded Mistake (397), Inaccuracy graded Good (357) and Mistake graded Inaccuracy (250).
Nearly all are losses measured close to a band edge. Two engines rarely agree to 0.02 expected
points, so such a move can land on either side.

A second group is specific to Mistake: 199 Excellent moves graded Mistake and 170 the other way.
They come from positions that are already lost, where the expected-points curve is flat.

To estimate how much the saved lines could still give, a gradient-boosted model was
cross-validated by game on everything stored for a move (28 inputs). It reached an F1 of 50.6 for
Inaccuracy and 67.9 for Mistake, against 48.1 and 65.9 before this round. That leaves
little for further rules. More would need evaluations closer to Chess.com's.

## Kept

**A second look after the reply.** When the opponent answers with the engine's first choice, the
position after that reply is worth what the graded move was worth, and it was searched
two plies later. The loss is the mean of both measurements. Any other reply, a forced mate and
the engine's own move keep the first measurement. So does the opponent's error that a Miss is
judged by. Unlike averaging with the search directly after the move, which grading 16 tried
without gain, this uses new evidence. No engine search is added.

**An earlier look at the starting position.** The search that ranked the opponent's previous move
often scored that move, and so the position the graded move started from. It counts
for 20% of the starting value. From 30% on, Blunder lost up to 0.6 points in development.

**Centipawns in lost positions.** Below 0.05 expected points, shedding two units of material is a
Mistake only if the engine's score also falls by at least 60 centipawns. Otherwise the piece was
already lost.

| F1 | Development before → after | Benchmark before → after |
| --- | --- | --- |
| Mistake | 65.88 → 66.85 | 62.86 → 63.31 |
| Inaccuracy | 48.11 → 49.99 | 45.41 → 45.51 |
| Good | 40.43 → 41.44 | 38.86 → 39.34 |
| Excellent | 54.15 → 54.72 | 51.64 → 51.94 |
| Miss | 67.12 → 67.34 | 67.55 → 67.55 |
| Blunder | 67.30 → 67.21 | 70.49 → 70.94 |
| Exact matches | 22,948 → 23,064 | 10,229 → 10,247 |

The gains are small, and Inaccuracy barely moves on the benchmark. The earlier look was added
after the other two had been scored there. By itself it adds 0.13 points of Inaccuracy and costs
Miss 0.29. Only 129 of the development
moves come from players below 2200, so the gain for other players is not known.

## Dropped

Each row adds one shift to the first and third rule above, on the benchmark.

| Shift | Gain | Cost |
| --- | --- | --- |
| Inaccuracy up to 0.11 instead of 0.10 | Inaccuracy +2.26 | Mistake −0.79 |
| Mistake up to 0.25 instead of 0.20, with 0.11 | Mistake +0.80 | Blunder −0.87 |

Nested cross-validation picked both shifts in almost every fold, so they do fit the
development games. They are left out because each trades one class for another, and because the
bands are the ones Chess.com publishes.

Also tried in development without a gain over the kept rules:

- following up to four engine replies instead of one, or counting tied replies;
- a Mistake in a lost position for a large centipawn loss without shed material.

## Reproduction

```sh
cargo build --locked --release -p openply-analysis --example parity_sweep
python3 tools/openply-parity/tools/fit_bands.py score
python3 tools/openply-parity/tools/fit_bands.py score --set inaccuracy_max_ep=0.11
python3 tools/openply-parity/tools/benchmark.py --check
```
