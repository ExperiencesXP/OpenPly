# Brilliant detection in openply-grading-14

On the frozen 191-game sample, OpenPly found **190 of 239** Chess.com Brilliants
with **36 false positives** after the declined-decoy guard. The previous rules found 39 with 32 false positives.
The largest improvement came from recognizing exchanges across rating bands after
removing false offers. See the [current rules](review-spec.md#36-brilliant-moves-openply-grading-15)
and the [full benchmark](grading-parity.md).

## Development sample

Development used the [open-brilly-finder snapshot](https://github.com/Dash1971/open-brilly-finder/tree/2b9ce539d27187beb23a8a7f785713da0e1e903f)
and the label digest and Miss/Blunder mapping in
[`obf_heldout.py`](../tools/openply-parity/tools/obf_heldout.py). Selecting whole games by
`FNV-1a-64(game_id) % 5 != 0` gave 814 games and 62,792 labels. The upstream
`studies/brilliant-selective-2026-11-06` archives supplied complete evaluations for
813 games (62,722 labels, 1,014 Brilliants). The missing game accounts for 70 labels
and one Brilliant. No test game replaced it.

To replay development, join the PGN and review labels by game and ply. Resolve the
archive members through `SOURCE-MANIFEST.json`, verify their published SHA-256 values
and take the `initial[].current.lines` before any selective confirmation. These were
Stockfish 19 smallnet searches with two lines, depth 12 and a 500 ms cap. Convert
White scores to side-to-move scores and use the original player ratings. All 125,946
lines replayed legally. Run `grade_game` with default options on each whole game and
score every labelled ply with the benchmark's `metrics`. The development and test
engines differ, so compare changes within each sample.

The grading-13 diagnostic logged both searches, mover-relative EP, exact `MoveFacts`,
legal captures and exposure on both boards, the offered piece and idea, trapped status,
and the material balance through the PV. The following flags overlap.

- Of 851 misses, 784 fell short of the material requirement. Before exclusions, 463 had
  a net two-unit exchange and 172 a one-unit exchange. In 215 cases the PV discounted a
  sound offer with no immediate tactic. Total exposure fell in 127. The 0.02 loss limit
  excluded 159, the pre-existing threat rule affected 71 and 66 started above 0.95 EP.
- Of 125 over-calls, 88 had an immediate compensating capture, including recaptures on
  the same square. In 52 the piece was already loose, in 32 the PV inflated the price,
  and 30 involved pawn moves, including 17 promotions.

### Cumulative development results

| Rules added in order | TP | FP | Precision % | Recall % | F1 % | FP/1,000 | All matches / 62,722 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Grading-13 | 163 | 125 | 56.60 | 16.07 | 25.04 | 1.99 | 35,259 |
| Credit promotion and exclude pawn losses | 163 | 90 | 64.43 | 16.07 | 25.73 | 1.43 | 35,284 |
| Test the best remaining line, including on deflections | 170 | 80 | 68.00 | 16.77 | 26.90 | 1.28 | 35,298 |
| Use legal offers and filter offsets and repeated threats | 224 | 41 | 84.53 | 22.09 | 35.03 | 0.65 | 35,391 |
| Recognize two-unit exchanges and losing captures costing one | 649 | 108 | 85.73 | 64.00 | 73.29 | 1.72 | 35,780 |
| Trust first choice above the safety floor | 691 | 115 | 85.73 | 68.15 | 75.93 | 1.83 | 35,821 |
| Allow other offers through the Good edge without a mate transition | 729 | 128 | 85.06 | 71.89 | 77.93 | 2.04 | 35,858 |

### Isolated development checks

Each row changes one component of the same intermediate classifier. It uses a two-unit
minimum at all ratings, the alternative test and a 0.02 loss ceiling. The changes interact,
so their effects cannot be added.

| Variant | TP | FP | Precision % | Recall % | F1 % | FP/1,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Intermediate classifier | 537 | 93 | 85.24 | 52.96 | 65.33 | 1.48 |
| Require three units at 2000+ | 224 | 41 | 84.53 | 22.09 | 35.03 | 0.65 |
| Price `Idea::Sound` by PV again | 368 | 63 | 85.38 | 36.29 | 50.93 | 1.00 |
| Reject falling exposure on direct offers too | 486 | 86 | 84.97 | 47.93 | 61.29 | 1.37 |
| Omit both immediate offset checks | 564 | 167 | 77.15 | 55.62 | 64.64 | 2.66 |
| Omit only the direct offset check | 560 | 120 | 82.35 | 55.23 | 66.12 | 1.91 |
| Omit only the stationary offset check | 541 | 140 | 79.44 | 53.35 | 63.83 | 2.23 |
| Allow repeated offers | 546 | 103 | 84.13 | 53.85 | 65.66 | 1.64 |
| Restore the old trapped-piece test | 538 | 94 | 85.13 | 53.06 | 65.37 | 1.50 |
| Keep stale en passant rights on turn reversal | 537 | 93 | 85.24 | 52.96 | 65.33 | 1.48 |
| Allow a verified losing capture costing one unit | 649 | 108 | 85.73 | 64.00 | 73.29 | 1.72 |

The direct offset and repeat checks trade some recall for precision. They rule out
winning a larger piece outright and repeatedly collecting credit for the same danger.
The trapped-piece and en passant changes enforce legal exchange accounting. They do
not independently improve F1. All isolated variants passed the four calibration controls.

Among the 49 first choices admitted despite a search difference above 0.02, 46 were
also the review engine's first choice and 45 ranked first in the upstream shallow
Stockfish 18 candidate search (`studies/brilliant-exchange-2026-11-22/data/candidates.csv.gz`).
Of 51 additional non-first choices losing over 0.02 through 0.05, 40 were review first
choices but only six were shallow Stockfish 18 first choices. That group adds 38 true
and 13 false positives. Search disagreement is plausible, but a small loss alone
does not establish that the engines agree.

## Held-out validation

The following rows replay the saved milestones with fixed Stockfish 18 depth-18 MultiPV-3
evaluations. Rule selection and threshold comparisons used development games. The first-choice
row separates the two changes in the final analysis commit. Every row uses the same
14,904 labels, including 239 Brilliants.

| Milestone | TP | FP | FN | Precision % | Recall % | F1 % | FP/1,000 | Matches | Agreement % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Grading-13 | 39 | 32 | 200 | 54.93 | 16.32 | 25.16 | 2.15 | 8,641 | 57.98 |
| Promotions and pawns | 39 | 22 | 200 | 63.93 | 16.32 | 26.00 | 1.48 | 8,648 | 58.02 |
| Alternatives and decoys | 45 | 23 | 194 | 66.18 | 18.83 | 29.32 | 1.54 | 8,652 | 58.05 |
| Legal offers and guards | 52 | 9 | 187 | 85.25 | 21.76 | 34.67 | 0.60 | 8,669 | 58.17 |
| Exchanges | 178 | 32 | 61 | 84.76 | 74.48 | 79.29 | 2.15 | 8,779 | 58.90 |
| First choice | 182 | 33 | 57 | 84.65 | 76.15 | 80.18 | 2.21 | 8,782 | 58.92 |
| Near-best offers | 190 | 37 | 49 | 83.70 | 79.50 | 81.55 | 2.48 | 8,790 | 58.98 |
| Declined-decoy guard | 190 | 36 | 49 | 84.07 | 79.50 | 81.72 | 2.42 | 8,790 | 58.98 |

| Other F1 scores (%) | Great | Best | Excellent | Good | Book | Inaccuracy | Mistake | Miss | Blunder | Forced |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Grading-13 | 52.45 | 72.71 | 47.72 | 30.56 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| Promotions and pawns | 52.57 | 72.75 | 47.75 | 30.56 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| Alternatives and decoys | 52.65 | 72.75 | 47.74 | 30.56 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| Legal offers and guards | 52.86 | 72.86 | 47.73 | 30.56 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| Exchanges | 53.36 | 73.37 | 47.77 | 30.56 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| First choice | 53.36 | 73.38 | 47.77 | 30.56 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| Near-best offers | 53.36 | 73.38 | 47.77 | 30.69 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |
| Declined-decoy guard | 53.36 | 73.38 | 47.77 | 30.67 | 77.76 | 38.12 | 44.83 | 50.55 | 52.11 | 99.74 |

**Calibration.** `13.Bf7+` moved from Brilliant to Best (matching Chess.com's decisive-alternative
rule), and restoring the declined-decoy guard keeps unplayed `8.Bxf7+` at Best (matching Chess.com's
recorded label) while also removing one held-out false positive (`obf-heldout-057/51`, lifting
held-out precision from 83.70% to 84.07% and F1 from 81.55% to 81.72% with zero recall loss).
At every step 17...Bg5 was Brilliant, 10.e5 Excellent, 8.Qxd8+ Miss and 15.Bxf6+ Inaccuracy
with no material offered. The separate calibration sample matches 121/156 labels,
including 47/62 in game replay and 74/94 on Great/Best classifier inputs.

### Prediction audit

The original 200 misses included 190 below the material requirement, 47 discounted
sound offers, 27 with falling exposure, 22 over the loss limit and 13 above the old
before-move ceiling. Of 32 over-calls, 22 allowed immediate compensation, 17 involved
a previous threat, eight were pawn moves and seven showed PV inflation. These flags overlap.

The final diff changes 220 held-out predictions plus the separate Chessigma observation.
Replaying all 226 final calls confirmed legal acceptance and legal named continuations.
No expected label changed. Case numbers below abbreviate `obf-heldout-NNN` followed by ply.

- **188 new calls** include 173 direct offers, 13 ignored threats and two newly exposed
  stationary pieces. Of these calls, 156 match. Examples include 021/53 **Qxh5+** with
  a losing alternative, 003/36 **Nf4+** with no one-move payoff after gxf4, 177/23
  **Bxh7+** offering a bishop for a pawn, and 006/35 **Rxe6 Bxe6 Bxe6+** costing one unit.
  In 133/64 **Qe1** remains first choice despite a 0.03 EP difference and allows
  **Rxe1 Rxe1#**. In 031/29 **Bxg7** loses about 0.04 EP but **Qxg7 Qxe8+** shows the
  deflection.
- **32 removed calls** include nine pawn or promotion artifacts, ten immediate offsets,
  eight repeated threats, four trapped pieces and one decisive alternative. This removes
  27 false positives, including 011/90 **d1=Q** and 098/29 **Kb1** (only h4 was loose).
  It also loses five true positives, including 191/46 **Kh2** (the c4 bishop was already
  available) and 093/50 **Bc5** (the immediate offset **Rxa4 Bxb6**).
- **One other change** is 166/63 **Rf1** from Best to Great. A loose f4 pawn no longer
  vetoes Great and the alternative falls from 0.784 EP to equality.

Of the **49 remaining misses**, 25 have a different Stockfish first choice. For example,
in 042/59 **Nxh6+** was the review's first choice but Stockfish preferred g4e5 and
measured a loss of about 0.07 EP. The other 24 are also Stockfish first choices.
Checking the gates in order gives eight decisive alternatives, two unsafe outcomes,
five excessive losses, 14 non-first choices ignoring danger, six repeated offers, two
unqualified one-unit offers and 12 positions without an eligible offer.

Of **36 false positives** in the final grading-14 replay, 22 were first choice for both engines. In 001/31 **Rxg7+**
the review gave Best. In 016/44 **Rxd6**, Stockfish chose the move and the review
gave Inaccuracy. Ranking differences alone cannot identify the cause of an error.
At this sample size, two additional false positives would exceed 2.5 per 1,000.
Every game comes from a Brilliant gallery. These results do not estimate the
frequency or precision of Brilliant in an ordinary game archive.
