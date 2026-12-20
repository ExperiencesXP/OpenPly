# OpenPly move classification · Chess.com parity

**8,790/14,904 Chess.com labels matched (59.0%)** on 191 complete held-out games, including 239 Brilliants (OpenPly recall 79.5%, precision 83.7%). These games were never used to fit grading. A smaller hand-picked calibration sample matched 121/156 (game replay 47/62, Great/Best classifier test 74/94). These figures describe these samples only.

## Held-out games

open-brilly-finder (https://github.com/Dash1971/open-brilly-finder, AGPL-3.0) Chess.com Game Review labels, chesscom-review-moves.csv.gz SHA-256 a8976aa660fe437ea7e47415bc94eaf17109865f755b3464d501ef5a805d33c0 (its miss and blunder codes exchanged, see obf_heldout.py). All 191 held-out games (FNV-1a-64(game_id) % 5 == 0, never used to fit grading), every labelled ply. The games come from Brilliant-gallery accounts, so every game contains a Chess.com Brilliant and the sample is strong and fast: Brilliant and Great are far more common here than in ordinary play. Every move of every game is graded and scored. Game Review labels come from Chess.com's own engine; OpenPly grades from local Stockfish lines, so part of every disagreement is engine difference rather than rule difference.

### Per-class results

Over-calls count false positives per 1,000 labelled moves. A dash means the denominator is zero. Forced replies stay in the totals.

| Class | Reference | Called | Precision | Recall | F1 | Over-calls / 1,000 |
| --- | --- | --- | --- | --- | --- | --- |
| Brilliant | 239 | 227 | 83.7% | 79.5% | 81.5% | 2.48 |
| Great | 667 | 611 | 55.8% | 51.1% | 53.4% | 18.12 |
| Best | 5,718 | 5,432 | 75.3% | 71.5% | 73.4% | 89.98 |
| Excellent | 2,670 | 3,032 | 44.9% | 51.0% | 47.8% | 112.05 |
| Good | 1,146 | 1,604 | 26.3% | 36.8% | 30.7% | 79.31 |
| Book | 1,429 | 1,035 | 92.6% | 67.0% | 77.8% | 5.17 |
| Inaccuracy | 916 | 1,324 | 32.3% | 46.6% | 38.1% | 60.19 |
| Mistake | 1,197 | 659 | 63.1% | 34.8% | 44.8% | 16.30 |
| Miss | 436 | 292 | 63.0% | 42.2% | 50.5% | 7.25 |
| Blunder | 291 | 492 | 41.5% | 70.1% | 52.1% | 19.32 |
| Forced | 195 | 196 | 99.5% | 100.0% | 99.7% | 0.07 |

### Confusion matrix

Rows give Chess.com labels. Columns give OpenPly predictions.

| Reference | Brilliant | Great | Best | Excellent | Good | Book | Inaccuracy | Mistake | Miss | Blunder | Forced |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brilliant | 190 | 6 | 19 | 14 | 5 | 0 | 4 | 1 | 0 | 0 | 0 |
| Great | 7 | 341 | 296 | 11 | 8 | 0 | 2 | 2 | 0 | 0 | 0 |
| Best | 16 | 248 | 4091 | 1065 | 226 | 22 | 49 | 0 | 1 | 0 | 0 |
| Excellent | 10 | 3 | 616 | 1362 | 512 | 6 | 158 | 2 | 1 | 0 | 0 |
| Good | 0 | 4 | 125 | 258 | 422 | 5 | 312 | 15 | 5 | 0 | 0 |
| Book | 1 | 8 | 244 | 118 | 67 | 958 | 29 | 2 | 0 | 1 | 1 |
| Inaccuracy | 3 | 1 | 25 | 67 | 241 | 7 | 427 | 110 | 33 | 2 | 0 |
| Mistake | 0 | 0 | 16 | 122 | 109 | 8 | 291 | 416 | 46 | 189 | 0 |
| Miss | 0 | 0 | 0 | 14 | 14 | 11 | 47 | 70 | 184 | 96 | 0 |
| Blunder | 0 | 0 | 0 | 1 | 0 | 18 | 5 | 41 | 22 | 204 | 0 |
| Forced | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 195 |

## Calibration sample

Hand-picked reference games and a Great/Best classifier test that deliberately oversamples rare moves. These cases informed the rules, so they are a regression check, not an independent estimate.

| Class | Reference | Called | Precision | Recall | F1 | Over-calls / 1,000 |
| --- | --- | --- | --- | --- | --- | --- |
| Brilliant | 1 | 1 | 100.0% | 100.0% | 100.0% | 0.00 |
| Great | 75 | 66 | 90.9% | 80.0% | 85.1% | 38.46 |
| Best | 44 | 54 | 66.7% | 81.8% | 73.5% | 115.38 |
| Excellent | 15 | 14 | 71.4% | 66.7% | 69.0% | 25.64 |
| Good | 4 | 6 | 16.7% | 25.0% | 20.0% | 32.05 |
| Book | 7 | 7 | 100.0% | 100.0% | 100.0% | 0.00 |
| Inaccuracy | 4 | 3 | 66.7% | 50.0% | 57.1% | 6.41 |
| Mistake | 3 | 3 | 66.7% | 66.7% | 66.7% | 6.41 |
| Miss | 1 | 1 | 100.0% | 100.0% | 100.0% | 0.00 |
| Blunder | 1 | 0 | — | 0.0% | 0.0% | 0.00 |
| Forced | 1 | 1 | 100.0% | 100.0% | 100.0% | 0.00 |

| Reference | Brilliant | Great | Best | Excellent | Good | Book | Inaccuracy | Mistake | Miss | Blunder | Forced |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brilliant | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Great | 0 | 60 | 15 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Best | 0 | 6 | 36 | 2 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Excellent | 0 | 0 | 2 | 10 | 2 | 0 | 1 | 0 | 0 | 0 | 0 |
| Good | 0 | 0 | 1 | 2 | 1 | 0 | 0 | 0 | 0 | 0 | 0 |
| Book | 0 | 0 | 0 | 0 | 0 | 7 | 0 | 0 | 0 | 0 | 0 |
| Inaccuracy | 0 | 0 | 0 | 0 | 2 | 0 | 2 | 0 | 0 | 0 | 0 |
| Mistake | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 2 | 0 | 0 | 0 |
| Miss | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 |
| Blunder | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 0 |
| Forced | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 |

## Reproduction

Run `python tools/openply-parity/tools/benchmark.py --check` from the repository root. Grading commit `705b554849ccf9e0bc5c3b923c1c9e7a41c37b82` (local grading input changes: no), rules `openply-grading-14`. Default options, stored ratings and frozen engine lines. No engine search or ML. `tools/openply-parity/tools/obf_heldout.py` rebuilds the held-out fixture from the open-brilly-finder checkout.

- **191 held-out games** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 512, "id": "stockfish", "protocolVersion": 1, "threads": 1, "version": "18", "weightsHash": "a7345ce8c706c7e72ed5726d82065339"}`

- **missed-brilliant-bxf7** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 512, "id": "stockfish", "protocolVersion": 1, "threads": 2, "version": "19", "weightsHash": "7cb8b1aa3503053484c9cc933a9df546"}`

- **chessigma-bf7-already-winning** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 256, "id": "stockfish", "protocolVersion": 1, "threads": 2, "version": "19", "weightsHash": "7cb8b1aa3503053484c9cc933a9df546"}`

- **brilliant-bg5-ignored-threat** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 512, "id": "stockfish", "protocolVersion": 1, "threads": 2, "version": "19", "weightsHash": "7cb8b1aa3503053484c9cc933a9df546"}`

open-brilly-finder chess.com labels; 96 Great rows and 96 distinct eval-matched Best controls, local Stockfish depth 18 MultiPV 3, two threads. Only the 94 rows with a local best-to-second gap of at least 0.10 EP are included. This fixture omits FENs, engine version and weights.

| Fixture in spec/grading | SHA-256 |
| --- | --- |
| chesscom-reference-games.json | `15b44a7985d394b73694d95f4c6dfc9b3b2aa807f30ef1f1657db05da89f0d09` |
| real-brilliant-cases.json | `c4e572669d637568dbc7dde0c48db11e336eed9ca34833441fa87c28598f23a7` |
| obf-heldout-games.json.gz | `be97ee657f479eeb33d50cd964ddaffe5bfb5bf74d55638da27bb800519aa2ba` |
| great-only-move-corpus.json | `70e015afc034615a91762fc2a3589651d8f6ad64209540966636fc656625115c` |
| chesscom-parity-kjsdiweh.json | `4cb38753cad0f08e705f654b1d0ebeb6b800bfdf61d5f523191a8d2340d65402` |
| chesscom-reference-labels.json | `7dda0fc5b90f013c83756f4e5b92fd478d833cd7f5b1c5b4e1fb011c6b1670a7` |

## Position audit

15,167 moves graded. Only external labels for played moves enter the tables. Chessigma labels appear for context and are excluded from all scores. Differences appear first in each group. Depth and FEN refer to the position before the move. For the held-out games only moves that either side calls Brilliant are listed here; `grading-parity.json` holds every row; the fixture holds every FEN.

### Held-out Brilliants

| Game | Ply | Expected | OpenPly | Diff | Depth | FEN |
| --- | --- | --- | --- | --- | --- | --- |
| obf-heldout-001 | 29 · Nxd5 | brilliant | excellent | **≠** | 18 | `r2q2k1/pb2nRb1/1pn3pp/2pp4/4p2Q/1BNP4/PPP3PP/R1B3K1 w - - 0 15` |
| obf-heldout-001 | 31 · Rxg7+ | best | brilliant | **≠** | 18 | `r2q2k1/pb3Rb1/1pn3pp/2pn4/4p2Q/1B1P4/PPP3PP/R1B3K1 w - - 0 16` |
| obf-heldout-004 | 24 · Nd5 | brilliant | excellent | **≠** | 18 | `r3r1k1/ppp2ppp/5n2/1B6/1b1P2b1/2N1B3/PPP2PqP/R1Q1KR2 b Q - 5 12` |
| obf-heldout-011 | 66 · Bxc2 | brilliant | excellent | **≠** | 18 | `5rk1/2p5/p3qBp1/2pp4/P3bQPP/1P6/2P2R2/6K1 b - - 0 33` |
| obf-heldout-011 | 68 · d4 | brilliant | best | **≠** | 18 | `5rk1/2p5/p3qBp1/2pp3P/P4QP1/1P6/2b2R2/6K1 b - - 0 34` |
| obf-heldout-016 | 44 · Rxd6 | inaccuracy | brilliant | **≠** | 18 | `3rr1k1/pp2q1pp/2pB1pb1/2P5/1P1N4/2QpP3/P4PPP/5RK1 b - - 1 22` |
| obf-heldout-017 | 39 · Rxf4 | great | brilliant | **≠** | 18 | `1r3rk1/Q1p3pp/P1p1bp2/4p3/4Pn1N/1P1P2qP/2PN2P1/R4RK1 w - - 3 20` |
| obf-heldout-017 | 98 · Rxf3 | best | brilliant | **≠** | 18 | `6k1/2p3pp/5r2/8/6K1/5Np1/6P1/8 b - - 7 49` |
| obf-heldout-018 | 53 · hxg5 | brilliant | excellent | **≠** | 18 | `1r1r2k1/4bppb/n1pq4/p1p1NPp1/P1PpP2P/1P1P4/4Q1B1/1RB2RK1 w - - 0 27` |
| obf-heldout-018 | 55 · Nxf7 | excellent | brilliant | **≠** | 18 | `1r1r2k1/5ppb/n1pq4/p1p1NPb1/P1PpP3/1P1P4/4Q1B1/1RB2RK1 w - - 0 28` |
| obf-heldout-019 | 50 · Re3 | brilliant | good | **≠** | 18 | `4r1k1/p1p1qppp/8/3P4/6b1/3r1P2/PPP1BRPP/R1B1K3 b - - 1 25` |
| obf-heldout-022 | 46 · Rhg8 | brilliant | excellent | **≠** | 18 | `4k2r/1p1b3p/6r1/p1bP4/P3p2q/4B3/1PP3PP/R2QR2K b k - 1 23` |
| obf-heldout-022 | 54 · Rxh2+ | brilliant | best | **≠** | 18 | `3k2r1/1p1b3p/3B4/p2P4/P2QR3/8/1PP2qrP/R6K b - - 2 27` |
| obf-heldout-023 | 46 · Bd6 | excellent | brilliant | **≠** | 18 | `2k2r2/pp2bNpp/2p2n2/5P2/2BP3q/8/PPP1KN2/3R4 b - - 2 23` |
| obf-heldout-041 | 64 · Bxh2 | best | brilliant | **≠** | 18 | `1q2Br1k/6p1/p3pr1p/1p2b3/2nP4/P2Q1N2/1P4PP/R3R2K b - - 0 32` |
| obf-heldout-042 | 59 · Nxh6+ | brilliant | inaccuracy | **≠** | 18 | `2r3k1/1p2r1p1/q1pbp2p/5p1Q/2PP2N1/1P1R3P/5PP1/3R2K1 w - - 0 30` |
| obf-heldout-043 | 50 · axb2 | brilliant | great | **≠** | 18 | `r4q1k/1bp2pb1/3pp2r/1B1nP1BP/1p1P4/p4N2/PPPQ4/1K1R2R1 b - - 3 25` |
| obf-heldout-045 | 81 · Rxf3 | excellent | brilliant | **≠** | 18 | `2r4r/pkN5/1p1P1R2/1P6/P5p1/4PnP1/5PK1/1R6 w - - 3 41` |
| obf-heldout-048 | 117 · Rxf5 | best | brilliant | **≠** | 18 | `8/5R2/3K2p1/3P1b2/p1k2P1P/8/1P6/8 w - - 1 59` |
| obf-heldout-051 | 71 · Rxh7 | brilliant | excellent | **≠** | 18 | `3r1k2/1R4Rp/pp1bp1p1/1P6/n7/B5PP/P1r2P2/5K2 w - - 1 36` |
| obf-heldout-057 | 40 · Nf3+ | great | brilliant | **≠** | 18 | `r2q1rk1/1p3ppp/p1bp1b2/4nP1Q/P2B1N2/1B6/1P4PP/2R1R1K1 b - - 4 20` |
| obf-heldout-057 | 51 · Bxf7+ | excellent | brilliant | **≠** | 18 | `2r2rk1/1pR2ppp/p2p1q2/3B1P1Q/P7/5P2/1b5P/4R2K w - - 2 26` |
| obf-heldout-057 | 53 · Bg6 | brilliant | good | **≠** | 18 | `2r2r1k/1pR2Bpp/p2p1q2/5P1Q/P7/5P2/1b5P/4R2K w - - 1 27` |
| obf-heldout-060 | 21 · Ng5 | best | brilliant | **≠** | 18 | `r1bq1rk1/p3bppp/1pn1p3/2ppP2n/3P4/2PB1NB1/PP1N1PPP/R2QK2R w KQ - 1 11` |
| obf-heldout-061 | 41 · Nxg6 | brilliant | best | **≠** | 18 | `r5k1/1bqnrp1N/1p1bpnpB/4N3/3P3P/3B2R1/Pp2QPP1/1K2R3 w - - 0 21` |
| obf-heldout-069 | 29 · Bxh6 | great | brilliant | **≠** | 18 | `r2q1rk1/pp3pp1/1b3n1p/2p1nP2/3p4/P1N1BP2/BPPQ2PP/2KR3R w - - 0 15` |
| obf-heldout-069 | 47 · Qxh7+ | brilliant | excellent | **≠** | 18 | `r3q1rk/pp2N2n/1b3p2/2p2P1Q/3p1P2/P2R4/BPP3PP/2K4R w - - 2 24` |
| obf-heldout-077 | 45 · Rxc5 | excellent | brilliant | **≠** | 18 | `2r1r1k1/n4ppp/b3p3/p1npB3/8/P3PP2/1P3KPP/2RQ3R w - - 8 23` |
| obf-heldout-084 | 47 · Bxf5 | brilliant | mistake | **≠** | 18 | `r5k1/ppnq1rp1/4b2p/3pPp2/2pP3N/2P1P1Q1/PPB4P/5RRK w - - 4 24` |
| obf-heldout-087 | 59 · Rxe7 | best | brilliant | **≠** | 18 | `5kn1/p3nq1Q/3BR2p/6p1/3p4/2PB1P2/P4P1P/6K1 w - - 1 30` |
| obf-heldout-092 | 22 · Rxh4 | inaccuracy | brilliant | **≠** | 18 | `r3kb1r/pppq1pp1/2np1n2/5b2/3Pp2N/2N1P1Pp/PPP1BP1P/R1BQR1K1 b kq - 1 11` |
| obf-heldout-093 | 50 · Bc5 | brilliant | best | **≠** | 18 | `5rk1/n4p2/1R2p1p1/3pP2p/r1pP1P2/b3BNP1/6P1/R5K1 b - - 2 25` |
| obf-heldout-095 | 15 · Ne5 | book | brilliant | **≠** | 18 | `r1bqkb1r/pp2pppp/2p2n2/8/2B1Q3/5N2/PPPP1PPP/R1B1K2R w KQkq - 3 8` |
| obf-heldout-095 | 58 · Nh5 | brilliant | best | **≠** | 18 | `8/1b2kp2/B3p3/4P3/5nNp/2P2P1P/1P1r2r1/R4R1K b - - 2 29` |
| obf-heldout-099 | 47 · Rxe5 | brilliant | best | **≠** | 18 | `r7/ppkn1Qp1/2p3p1/2P1nq2/3P1B2/7P/PP3PP1/R3R1K1 w - - 1 24` |
| obf-heldout-100 | 32 · Nd4 | brilliant | good | **≠** | 18 | `r2q1rk1/ppp3b1/2n4p/4pppb/8/BP1P2P1/P2NPPB1/R2Q1RK1 b - - 1 16` |
| obf-heldout-101 | 61 · Rxe4+ | great | brilliant | **≠** | 18 | `4k3/1p6/8/2b2p1q/p1P1bB2/3Q1n2/PP5P/R3RK2 w - - 1 31` |
| obf-heldout-104 | 94 · Nxh6 | brilliant | great | **≠** | 18 | `6n1/5p2/1p2p2P/3pP1K1/8/k4N2/8/8 b - - 0 47` |
| obf-heldout-106 | 59 · Rc4 | best | brilliant | **≠** | 18 | `r4k1r/4q1p1/2bN1pQp/p4P1B/3RP3/7P/PP4P1/6K1 w - - 3 30` |
| obf-heldout-106 | 61 · Rc7 | brilliant | excellent | **≠** | 18 | `r4k1r/3bq1p1/3N1pQp/p4P1B/2R1P3/7P/PP4P1/6K1 w - - 5 31` |
| obf-heldout-110 | 72 · Bb8 | brilliant | excellent | **≠** | 18 | `6k1/2b5/1P4b1/2Pp3p/p2Pp1pq/P4r2/1Q3PB1/R1R3K1 b - - 0 36` |
| obf-heldout-112 | 49 · Nxd5 | brilliant | best | **≠** | 18 | `r1b3k1/pp3rq1/2n3p1/3pp1P1/7Q/2NB3R/PPP3P1/4R1K1 w - - 0 25` |
| obf-heldout-115 | 23 · Bxh7+ | inaccuracy | brilliant | **≠** | 18 | `r2q1rk1/pbpnb1pp/1p2pp2/3pN3/3P1P1P/3BP3/PPPNQ1P1/R3K2R w KQ - 0 12` |
| obf-heldout-120 | 24 · Nd5 | brilliant | good | **≠** | 18 | `r1b2bkr/pp4p1/2n1pnNp/2p5/2Bq4/8/PPP1QPPP/R1B2RK1 b - - 3 12` |
| obf-heldout-120 | 51 · R1e7+ | brilliant | best | **≠** | 18 | `r3Rb1r/pp5k/2q3pp/5b2/3B1P2/3Q4/PP4PP/4R1K1 w - - 2 26` |
| obf-heldout-121 | 38 · Rb8 | brilliant | best | **≠** | 18 | `5rk1/p1p2ppp/2n2n2/q7/5B2/b1N1QPPB/P1P1N2P/K2R3b b - - 2 19` |
| obf-heldout-126 | 36 · Nfg4 | brilliant | best | **≠** | 18 | `r4rk1/1bq2p1p/pp1bpnpB/4n3/P7/1NNB3Q/1PP3PP/4RR1K b - - 3 18` |
| obf-heldout-126 | 98 · Bxg3 | excellent | brilliant | **≠** | 18 | `8/4r1kp/1p2q1p1/1R2b3/4N3/p1P2pPP/5N2/R6K b - - 1 49` |
| obf-heldout-127 | 60 · Bxe3 | brilliant | best | **≠** | 18 | `7r/q4pk1/2p1p1n1/prbpPpN1/P4P1p/1P2B2P/2Q3P1/1R3R1K b - - 0 30` |
| obf-heldout-130 | 37 · fxg6 | great | brilliant | **≠** | 18 | `r1br2k1/1p2npb1/p1n1p1pp/q3PP2/3p2P1/2NBB2N/PP3Q1P/3R1RK1 w - - 0 19` |
| obf-heldout-130 | 53 · fxg6 | brilliant | best | **≠** | 18 | `r1b3k1/1p3R2/p3p1pp/q3nPN1/3p4/2NBB3/PP5P/5RK1 w - - 0 27` |
| obf-heldout-131 | 76 · Qxe2+ | best | brilliant | **≠** | 18 | `8/R6p/6k1/5bN1/3p2qP/4P3/2pKNP2/8 b - - 1 38` |
| obf-heldout-135 | 130 · b2 | best | brilliant | **≠** | 18 | `6k1/1r6/8/N2P4/6P1/1p1K4/8/8 b - - 3 65` |
| obf-heldout-137 | 85 · Bxc3 | best | brilliant | **≠** | 18 | `5k2/3nb1p1/2r4p/P3p3/3pP1P1/2p4P/1BR3K1/3R4 w - - 0 43` |
| obf-heldout-139 | 18 · Ng4 | brilliant | excellent | **≠** | 18 | `r1b1k2r/pppp1p1p/5n2/2bPp3/1n2P2q/P1NB4/1PP2PPP/R1BQ1RK1 b kq - 0 9` |
| obf-heldout-140 | 38 · Bxg2+ | great | brilliant | **≠** | 18 | `r4rk1/pbQp2bp/1p2pq1B/5p2/8/1PNP4/1PP3PP/R4R1K b - - 0 19` |
| obf-heldout-142 | 94 · Rhxh3+ | brilliant | good | **≠** | 18 | `7r/3Q4/4p1k1/p2bPpq1/P1p1p3/1pPr3P/1P3RP1/4R2K b - - 16 47` |
| obf-heldout-145 | 23 · Qg4 | brilliant | inaccuracy | **≠** | 18 | `r1bq1rk1/pp1p2pR/2n3p1/2pN4/7b/3BP3/PPP2PP1/R2QK1N1 w Q - 1 12` |
| obf-heldout-148 | 38 · Rxd2+ | best | brilliant | **≠** | 18 | `2k1r3/pp3p1p/2pr1Pp1/2n1P3/8/2P2BP1/P1KN3P/R7 b - - 0 19` |
| obf-heldout-151 | 107 · Bxc4 | excellent | brilliant | **≠** | 18 | `8/8/pp1b4/1b1Pp1k1/2p1PpPp/2P2P2/3KB1P1/1R6 w - - 20 54` |
| obf-heldout-153 | 64 · gxh3 | best | brilliant | **≠** | 18 | `8/p4pk1/4p3/2N4p/6pP/1P3nP1/P3KP2/8 b - h3 0 32` |
| obf-heldout-153 | 85 · a6 | brilliant | great | **≠** | 18 | `8/8/1p6/P1N1k3/6p1/4p2p/7K/8 w - - 0 43` |
| obf-heldout-154 | 29 · Bxh6 | brilliant | best | **≠** | 18 | `r1bq1rk1/pp2bpp1/2p4p/3n4/4B3/4BN2/PP1Q1PPP/R4RK1 w - - 0 15` |
| obf-heldout-155 | 55 · gxf6 | brilliant | best | **≠** | 18 | `B4r1k/q5pp/5p2/p1p2PP1/NnPp3P/1P6/P5Q1/2Kb2R1 w - - 0 28` |
| obf-heldout-157 | 45 · Ng5 | brilliant | best | **≠** | 18 | `r2qr1k1/5p1N/3P2pQ/p3p2R/1p6/1b6/PP3PPP/R5K1 w - - 0 23` |
| obf-heldout-160 | 68 · Nb4 | brilliant | excellent | **≠** | 18 | `3r2k1/2qn1pb1/r3p1pp/2pn4/2N5/2PP2PP/2QB1PB1/R3R1K1 b - - 12 34` |
| obf-heldout-162 | 80 · Ba3 | brilliant | best | **≠** | 18 | `8/6p1/4P1k1/p7/1b4p1/6Pp/2p2P1P/R4K2 b - - 0 40` |
| obf-heldout-162 | 82 · Kf6 | brilliant | excellent | **≠** | 18 | `8/6p1/4P1k1/p7/6p1/b5Pp/2p1KP1P/R7 b - - 2 41` |
| obf-heldout-163 | 49 · bxa6 | brilliant | best | **≠** | 18 | `3qr1k1/1p1b1pb1/p2p1npp/1P2p3/3N4/2PQ3P/1P1BRPP1/R5K1 w - - 0 25` |
| obf-heldout-166 | 150 · Bc5+ | excellent | brilliant | **≠** | 18 | `4B3/8/3n4/p2N2k1/1b1K4/1P6/8/8 b - - 12 75` |
| obf-heldout-168 | 113 · Rc4+ | best | brilliant | **≠** | 18 | `8/2P5/2KNb2p/p1R5/5k2/P6P/3r4/8 w - - 4 57` |
| obf-heldout-174 | 69 · Rc6 | brilliant | inaccuracy | **≠** | 18 | `8/3b1kpp/5p2/3P4/2R1P3/2Q2P2/qr4PP/2R4K w - - 5 35` |
| obf-heldout-176 | 64 · Bf5 | excellent | brilliant | **≠** | 18 | `7k/pp1q1prp/n1pPbQ2/4P3/5R1R/P6P/1PP4K/6r1 b - - 3 32` |
| obf-heldout-179 | 31 · Rxd4 | excellent | brilliant | **≠** | 18 | `r4rk1/1pq2p2/p1n3p1/2pR2Np/P1Bb2bP/2N5/1PPP2P1/R1B2Q1K w - - 3 16` |
| obf-heldout-180 | 22 · Nxe4 | brilliant | great | **≠** | 18 | `r1bqr1k1/ppp2ppp/2np1n2/6B1/4P3/P1Q2P2/1PP3PP/2KR1BNR b - - 0 11` |
| obf-heldout-181 | 49 · Bxg7 | great | brilliant | **≠** | 18 | `r5k1/1p3rpp/2pb4/8/p2B2P1/5P2/1PP1RP1P/1K1R4 w - - 1 25` |
| obf-heldout-181 | 96 · Bxc3+ | best | brilliant | **≠** | 18 | `8/8/5bk1/1p6/1K6/B1P5/8/8 b - - 2 48` |
| obf-heldout-184 | 49 · e4 | brilliant | excellent | **≠** | 18 | `3r1rk1/5p1p/pp4q1/2pb2p1/2R3B1/1P1pP1P1/Pb1P1PNP/3QNRK1 w - - 4 25` |
| obf-heldout-185 | 41 · Bxg7+ | best | brilliant | **≠** | 18 | `r3bk2/ppq1r1p1/2p1p2B/3nP2Q/6R1/3P4/PP3PPP/R5K1 w - - 1 21` |
| obf-heldout-186 | 28 · Bd7 | brilliant | excellent | **≠** | 18 | `r1b1k2r/ppp2pp1/5n2/5q2/3n4/PPNN2b1/1BPPB2P/R2Q2KR b kq - 3 14` |
| obf-heldout-187 | 65 · Nxh6+ | brilliant | best | **≠** | 18 | `6k1/1b2r1q1/2p1p2p/p1P5/1p1rQ1NP/1Pb2R2/P1B2PP1/1K1R4 w - - 0 33` |
| obf-heldout-188 | 45 · hxg6 | brilliant | inaccuracy | **≠** | 18 | `r3r1k1/p2nqpp1/1p4p1/2pp2PP/3Pp3/2PB2Q1/P1P2PK1/1R5R w - - 0 23` |
| obf-heldout-189 | 37 · Rxg7+ | brilliant | best | **≠** | 18 | `r5k1/pppqn1bR/5rP1/3p1bNQ/2PP1N2/4P3/PP3PB1/n1B2K2 w - - 3 19` |
| obf-heldout-190 | 18 · Ne4 | best | brilliant | **≠** | 18 | `r1bq1rk1/ppp2pbp/2np1np1/8/2P5/1PN1PN2/PB3PPP/R2QKB1R b KQ - 4 9` |
| obf-heldout-191 | 39 · Kf2 | brilliant | great | **≠** | 18 | `r3q2r/pp2np1Q/2np2p1/2p1Pp2/2b2R1P/2NP2Pk/PPP5/R5K1 w - - 3 20` |
| obf-heldout-191 | 46 · Kh2 | brilliant | great | **≠** | 18 | `r3q3/pp2np1r/2np2p1/2p1Pp2/2b2R1P/2NP2Pk/PPP2K2/6R1 b - - 3 23` |
| obf-heldout-002 | 40 · Rxc3 | brilliant | brilliant | = | 18 | `2r2k1b/1p2q3/4p1p1/5p2/p7/P1PP1Q2/1P3PP1/R3KB2 b Q - 0 20` |
| obf-heldout-003 | 36 · Nf4+ | brilliant | brilliant | = | 18 | `r3r1k1/pp1q1pp1/2np3p/3np3/P7/1P1P1NP1/1BPQRPK1/R7 b - - 2 18` |
| obf-heldout-004 | 22 · Rfe8+ | brilliant | brilliant | = | 18 | `r4rk1/ppp2ppp/5n2/1B6/1b1P2b1/2N5/PPPB1PqP/R1Q1KR2 b Q - 3 11` |
| obf-heldout-005 | 47 · Rxe7 | brilliant | brilliant | = | 18 | `1q1r1k2/p1nRp1bp/bp2Ppp1/8/2N5/1P4P1/PB2QPBP/6K1 w - - 4 24` |
| obf-heldout-006 | 7 · Bc4 | brilliant | brilliant | = | 18 | `rnbqkbnr/pp2pppp/2p5/8/3pP3/2N2Q2/PPPP1PPP/R1B1KBNR w KQkq - 0 4` |
| obf-heldout-006 | 35 · Rxe6 | brilliant | brilliant | = | 18 | `r1b2rk1/pp5p/1n1bp1p1/2p5/3p2n1/1B1P1NN1/PPPB2PP/4RRK1 w - - 6 18` |
| obf-heldout-007 | 41 · Rxg7 | brilliant | brilliant | = | 18 | `r3k2r/pb3qb1/2np4/3Q3p/1p2P2P/5N2/PP2N3/R1B1K1R1 w Qkq - 0 21` |
| obf-heldout-007 | 45 · Qxd6 | brilliant | brilliant | = | 18 | `r3k2r/pb3q2/2np4/3Q2Bp/1p2P2P/5N2/PP2N3/R3K3 w Qkq - 2 23` |
| obf-heldout-007 | 47 · O-O-O | brilliant | brilliant | = | 18 | `r3k2r/pb6/2nQ4/6Bp/1p2P2P/5q2/PP2N3/R3K3 w Qkq - 0 24` |
| obf-heldout-008 | 51 · Naxb5 | brilliant | brilliant | = | 18 | `r3r1k1/1b1q4/p2N2p1/1pP2p1p/1P1b3P/N2B1PP1/P1Q4K/5R2 w - - 2 26` |
| obf-heldout-009 | 13 · Nxg6 | brilliant | brilliant | = | 18 | `r1bqkb1r/pppp3p/2n3pn/4N2Q/2B1pP2/8/PPPP2PP/RNB1K2R w KQkq - 0 7` |
| obf-heldout-010 | 45 · Nxe6 | brilliant | brilliant | = | 18 | `2r2rk1/6pp/1p2p3/2qb4/2pN4/4QP2/1PP3PP/R3R1K1 w - - 0 23` |
| obf-heldout-012 | 67 · Bxc6 | brilliant | brilliant | = | 18 | `2rr2k1/p2q2p1/2pPp3/4Qn1p/7P/5BP1/P4P2/2RR2K1 w - - 1 34` |
| obf-heldout-013 | 47 · Nxe6 | brilliant | brilliant | = | 18 | `2r1r1k1/pp2q1bp/2n1p1p1/2p2p2/2P2N1P/1P2P1P1/P3QPBK/2RR4 w - - 2 24` |
| obf-heldout-014 | 30 · Rxh1+ | brilliant | brilliant | = | 18 | `2kr2nr/pp2ppb1/2np2p1/5q2/Q2P2b1/2P2NP1/PP1N1P2/R1B1R1KB b - - 4 15` |
| obf-heldout-015 | 14 · Ne4 | brilliant | brilliant | = | 18 | `r1bqk2r/pppp1pp1/2n2n2/2b3Bp/7P/5NP1/PPP1PP2/RN1QKB1R b KQkq - 4 7` |
| obf-heldout-017 | 78 · Rc2 | brilliant | brilliant | = | 18 | `6k1/2p3pp/8/1PP1p3/2N5/2Pr2p1/4r1P1/2R3K1 b - - 0 39` |
| obf-heldout-018 | 51 · Nxe5 | brilliant | brilliant | = | 18 | `1r1r2k1/4bppb/n1pq3p/p1p1pPP1/P1PpP2P/1P1P1N2/4Q1B1/1RB2RK1 w - - 1 26` |
| obf-heldout-018 | 81 · Rxg6+ | brilliant | brilliant | = | 18 | `4q1k1/4rr1b/2p2Pp1/p1p1P3/P1Pp1Q2/1P1P2RB/7K/6R1 w - - 1 41` |
| obf-heldout-019 | 46 · Nd3+ | brilliant | brilliant | = | 18 | `4r1k1/p1p1qppp/8/1QnP4/3r2b1/5P2/PPP1B1PP/R1B1KR2 b - - 2 23` |
| obf-heldout-020 | 59 · Rxc6+ | brilliant | brilliant | = | 18 | `r1kr4/3p1Q2/qpnBp3/6p1/8/8/P4PPP/2R1R1K1 w - - 1 30` |
| obf-heldout-021 | 53 · Qxh5+ | brilliant | brilliant | = | 18 | `2r4k/1b1p1p2/p3pPp1/1p3qNp/3n1P1Q/1B4R1/PP4PP/7K w - - 0 27` |
| obf-heldout-023 | 17 · Rxf5 | brilliant | brilliant | = | 18 | `rn1qk2r/pp2bppp/2p1pn2/5bN1/2BP4/2N1P3/PPP3PP/R1BQ1RK1 w kq - 2 9` |
| obf-heldout-024 | 51 · Nxg6 | brilliant | brilliant | = | 18 | `3r2k1/1b3r1p/1q3ppB/pBnnp3/Pp3N2/6QP/1PP2PP1/3RR1K1 w - - 0 26` |
| obf-heldout-025 | 40 · Nd4 | brilliant | brilliant | = | 18 | `3rr1k1/ppp1q1pp/2n5/8/1P6/P1B2B2/1Q3PPP/2R3K1 b - - 0 20` |
| obf-heldout-026 | 45 · Nxf7 | brilliant | brilliant | = | 18 | `rq1r2k1/pp1P1pbp/2n3p1/2B2pN1/5P1P/8/PPQ3P1/3R1RK1 w - - 1 23` |
| obf-heldout-027 | 21 · Nxf7 | brilliant | brilliant | = | 18 | `r2qk2r/pp1n1pp1/2pbpnp1/6N1/2BP4/8/PPP1QPPP/R1B1K2R w KQkq - 0 11` |
| obf-heldout-028 | 49 · Be2 | brilliant | brilliant | = | 18 | `2r1r1k1/1R3pb1/3p1qpp/p1pP2nn/2N5/2NBP3/P1Q2PKB/7R w - - 6 25` |
| obf-heldout-029 | 17 · Bxh7+ | brilliant | brilliant | = | 18 | `r1bqr1k1/pppn1ppp/2nbp3/3pN3/3P1B2/2PBP3/PP1N1PPP/R2QK2R w KQ - 5 9` |
| obf-heldout-030 | 29 · Ne6 | brilliant | brilliant | = | 18 | `r2qrbk1/pppn1pp1/3p1n1p/3P4/3N1B2/P7/BPP2PPP/R2QR1K1 w - - 5 15` |
| obf-heldout-031 | 27 · Bxh6 | brilliant | brilliant | = | 18 | `r1bqr1k1/pp1n2p1/2p1p2p/3nP2Q/8/3B4/PPP2PPP/R1B1R1K1 w - - 3 14` |
| obf-heldout-031 | 29 · Bxg7 | brilliant | brilliant | = | 18 | `r1b1r1k1/pp1nq1p1/2p1p2B/3nP2Q/8/3B4/PPP2PPP/R3R1K1 w - - 1 15` |
| obf-heldout-032 | 28 · Rxg2+ | brilliant | brilliant | = | 18 | `2kr1br1/ppp2p1p/2n1qn2/8/4P3/2QB1N2/PPP2PPP/R1B2RK1 b - - 1 14` |
| obf-heldout-032 | 34 · Bc5 | brilliant | brilliant | = | 18 | `2kr1b2/ppp2p1p/2n2n2/8/4P3/2QB1q2/PPP2P1P/R1B2RK1 b - - 1 17` |
| obf-heldout-033 | 53 · Bf5 | brilliant | brilliant | = | 18 | `r4k2/pp3p1B/2n1qP1R/2p1p1r1/2Pp4/1P1Pb1P1/P6P/R1B2Q1K w - - 3 27` |
| obf-heldout-034 | 91 · a6 | brilliant | brilliant | = | 18 | `7k/1N2b3/4b2p/P1p3pP/4pp2/2P1N3/1P3PP1/6K1 w - - 0 46` |
| obf-heldout-035 | 38 · Nxc3 | brilliant | brilliant | = | 18 | `3r2k1/1bp2pbp/pp4p1/3n4/P7/2P4P/1PB2PP1/R1B1N1K1 b - - 0 19` |
| obf-heldout-036 | 26 · Bxa3 | brilliant | brilliant | = | 18 | `2kr1b1r/ppp2ppp/2n1b3/q3P3/2p5/P3P1B1/1PQN1PPP/2KR1B1R b - - 2 13` |
| obf-heldout-036 | 38 · Rd3 | brilliant | brilliant | = | 18 | `2kr4/ppp2ppp/4b3/2q1P3/1np5/2N1P1B1/1Q3PPP/2K2B1R b - - 4 19` |
| obf-heldout-036 | 40 · Rxc3 | brilliant | brilliant | = | 18 | `2k5/ppp2ppp/4b3/2q1P3/1np5/2NrP1B1/1Q3PPP/1K3B1R b - - 6 20` |
| obf-heldout-037 | 45 · Nf5 | brilliant | brilliant | = | 18 | `r4rk1/1p1b2p1/p2qpnQp/3p2p1/3P4/2P3N1/PP2RPBP/4R1K1 w - - 1 23` |
| obf-heldout-037 | 49 · Rxg7+ | brilliant | brilliant | = | 18 | `r3nrk1/1p1bR1p1/p2q2Qp/3p1pp1/3P4/2P5/PP3PBP/4R1K1 w - - 2 25` |
| obf-heldout-038 | 46 · Bxc4 | brilliant | brilliant | = | 18 | `2k3rr/ppp2p2/2p1bq2/8/1PP1P1p1/P5Pp/4QP1P/1B1R1RK1 b - - 0 23` |
| obf-heldout-039 | 58 · Rxc2 | brilliant | brilliant | = | 18 | `2r3k1/Q3pp2/p5pp/1p1P2P1/2r1P2P/q2N4/P1PR4/1K6 b - - 2 29` |
| obf-heldout-040 | 66 · Rxd8 | brilliant | brilliant | = | 18 | `2kBR1R1/1p1r4/2p4p/8/8/6P1/p4PKP/1r6 b - - 0 33` |
| obf-heldout-041 | 66 · Rxf3 | brilliant | brilliant | = | 18 | `1q3r1k/6p1/p3pr1p/1B6/2nP4/P2Q1N2/1P4Pb/R3R2K b - - 0 33` |
| obf-heldout-044 | 54 · Ne5 | brilliant | brilliant | = | 18 | `2rr2k1/1p3pp1/pQn1p1qp/2Pb4/8/4PN1P/4BPP1/R3R1K1 b - - 4 27` |
| obf-heldout-045 | 55 · Nxd5 | brilliant | brilliant | = | 18 | `3r3r/pk2bp2/Np2bp2/nP1p2p1/P2P4/2N1P1P1/2R2PB1/1R4K1 w - - 5 28` |
| obf-heldout-046 | 35 · Qg4 | brilliant | brilliant | = | 18 | `r4rk1/pR4p1/2n1p2p/3p4/8/P1qBP3/5PPP/3Q1RK1 w - - 0 18` |
| obf-heldout-046 | 37 · Rxg7+ | brilliant | brilliant | = | 18 | `r4rk1/pR4p1/2n1pq1p/3p4/6Q1/P2BP3/5PPP/5RK1 w - - 2 19` |
| obf-heldout-047 | 50 · Qxf1+ | brilliant | brilliant | = | 18 | `2r2rk1/4Rppp/p2p4/1pnQ4/3N1P2/P1Bq4/1P1p2PP/5RK1 b - - 0 25` |
| obf-heldout-048 | 31 · exd5 | brilliant | brilliant | = | 18 | `r2q1rk1/1b1nppb1/2p3pp/1p1p2B1/p2PP3/N1P3P1/PPQ2PBP/3RR1K1 w - - 0 16` |
| obf-heldout-049 | 62 · Nf3+ | brilliant | brilliant | = | 18 | `2r3k1/2q3pp/QB2p3/N2b1p2/8/7P/3n2P1/1R4K1 b - - 2 31` |
| obf-heldout-050 | 46 · Rxg5 | brilliant | brilliant | = | 18 | `2r1kbr1/2qnp2R/3p4/p2n1pP1/1p1B4/5PN1/PPPQ4/1NKR4 b - - 1 23` |
| obf-heldout-052 | 55 · Rxg7 | brilliant | brilliant | = | 18 | `2r1nk2/1bq3b1/pp2Pp2/4pN2/2p1p2Q/P1P3RP/1PBr1PP1/R5K1 w - - 4 28` |
| obf-heldout-053 | 47 · Rxh6+ | brilliant | brilliant | = | 18 | `r4r1k/4qpb1/2p1b1Pp/2n1p3/p1B1P3/2P2NN1/PP1Q2P1/2K2R1R w - - 1 24` |
| obf-heldout-054 | 25 · Bxh6 | brilliant | brilliant | = | 18 | `r2q1rk1/pp1bbpp1/2n1pn1p/6B1/3P4/2NB1N2/PP1Q1PPP/R3R1K1 w - - 0 13` |
| obf-heldout-055 | 29 · Ng5+ | brilliant | brilliant | = | 18 | `rn1q1b1r/pp4pk/5n1p/2p2b2/2B4P/5N2/PP2QPP1/R1B1K2R w KQ - 1 15` |
| obf-heldout-056 | 93 · Bxa6 | brilliant | brilliant | = | 18 | `8/1p1rr3/pRp1bk2/P1Pp1p1p/3P2pP/2KBP1P1/1R3P2/8 w - - 23 47` |
| obf-heldout-058 | 23 · Bxh6 | brilliant | brilliant | = | 18 | `r1bq1rk1/1p2bpp1/p1nppn1p/6B1/2B1P3/2N2N2/PP1Q1PPP/3RR1K1 w - - 0 12` |
| obf-heldout-058 | 57 · Rxf6 | brilliant | brilliant | = | 18 | `r2r4/1pn2pk1/pN3bp1/1qB1pR2/8/1BR3Q1/PP4PP/6K1 w - - 1 29` |
| obf-heldout-059 | 37 · Bxh6 | brilliant | brilliant | = | 18 | `r1bq1r1k/1p1nb1p1/p3p2p/3pPp1Q/7P/P2BBN2/1P3PP1/2R2RK1 w - f6 0 19` |
| obf-heldout-060 | 23 · Nxh7 | brilliant | brilliant | = | 18 | `r1bq1rk1/p3bp1p/1pn1p1p1/2ppP1Nn/3P4/2PB2B1/PP1N1PPP/R2QK2R w KQ - 0 12` |
| obf-heldout-060 | 33 · Bxg6 | brilliant | brilliant | = | 18 | `r1bq2kr/p3bp1N/1pn1p1pQ/2ppP3/3P4/2PB2P1/PP1N1PP1/R3K2R w KQ - 7 17` |
| obf-heldout-061 | 35 · Nxh7 | brilliant | brilliant | = | 18 | `r5k1/1bqnrppp/1p1bpn2/2p1N1N1/3P3P/p1PB2R1/PP1BQPP1/1K2R3 w - - 0 18` |
| obf-heldout-062 | 17 · Bxh7+ | brilliant | brilliant | = | 18 | `r1bqr1k1/pppn1ppp/2nbp3/3pN3/3P1B2/3BP3/PPPN1PPP/R2Q1RK1 w - - 11 9` |
| obf-heldout-063 | 17 · Bxb5 | brilliant | brilliant | = | 18 | `r2qkb1r/1b1pnppp/p1n1p3/1p6/4PB2/2N1QN2/PPP2PPP/2KR1B1R w kq - 6 9` |
| obf-heldout-064 | 72 · Rxf6 | brilliant | brilliant | = | 18 | `2k2r2/1p6/2p1RPB1/p5p1/3R4/2n4r/P1P5/2K5 b - - 0 36` |
| obf-heldout-065 | 48 · Bxe5 | brilliant | brilliant | = | 18 | `2r1k2r/3n1pb1/pq2p1p1/1p1pP3/3N1P1p/P2Q1KP1/1PP1N2P/3R3R b k - 7 24` |
| obf-heldout-065 | 78 · Rc3+ | brilliant | brilliant | = | 18 | `2r5/8/p3pk2/1p1p4/3Nn2q/P2KQ3/1PP2r2/3R2R1 b - - 8 39` |
| obf-heldout-066 | 36 · Rxf3 | brilliant | brilliant | = | 18 | `r4rk1/p2p2p1/1pn1p2p/2p1P3/2P5/3P1B2/P4PPP/R4RK1 b - - 0 18` |
| obf-heldout-067 | 21 · Qh5 | brilliant | brilliant | = | 18 | `rnb2rk1/pp1n2pp/3qpp2/2ppN3/3P1P2/2PBP3/PP1N2PP/R2QK2R w KQ - 0 11` |
| obf-heldout-068 | 19 · Rh5 | brilliant | brilliant | = | 18 | `rnb2b1r/pppp1kpp/8/4pnR1/5P2/2N2N1q/PPPP3P/R1BQK3 w Q - 0 10` |
| obf-heldout-070 | 39 · Bxg6 | brilliant | brilliant | = | 18 | `r4rk1/pp4np/1n1q2p1/4p3/6bN/1P1BP3/PBQP1P2/R3K2R w KQ - 0 20` |
| obf-heldout-071 | 83 · Rxe5+ | brilliant | brilliant | = | 18 | `3r4/8/1ppPN2p/2Pknpp1/1P6/4R1PP/3K4/8 w - - 6 42` |
| obf-heldout-072 | 22 · Bxg3 | brilliant | brilliant | = | 18 | `2kr3r/ppp2ppp/2nb4/7q/6n1/5NP1/PPPPBP2/RNBQR1K1 b - - 0 11` |
| obf-heldout-073 | 34 · Rxe3 | brilliant | brilliant | = | 18 | `3rr1k1/ppp3pp/1b6/3q1p2/3n1Q2/3PBP2/PPP4P/2RK2NR b - - 2 17` |
| obf-heldout-074 | 21 · Bxh6 | brilliant | brilliant | = | 18 | `r1bq1rk1/pp1nbpp1/2p1pn1p/8/3P3Q/2NB1N2/PPP3PP/R1B2RK1 w - - 0 11` |
| obf-heldout-074 | 23 · Bxg7 | brilliant | brilliant | = | 18 | `r1bqr1k1/pp1nbpp1/2p1pn1B/8/3P3Q/2NB1N2/PPP3PP/R4RK1 w - - 1 12` |
| obf-heldout-075 | 72 · Rxe3 | brilliant | brilliant | = | 18 | `r3rbk1/3q1p2/1pN3p1/pPpP3p/P1P4P/3BB1P1/2Q2PK1/8 b - - 1 36` |
| obf-heldout-076 | 45 · Bxh6 | brilliant | brilliant | = | 18 | `2rq1rk1/1p2bpp1/7p/pNPpNp2/P2P1B2/1P6/3Q1PPP/4R1K1 w - - 0 23` |
| obf-heldout-077 | 47 · Bxg7 | brilliant | brilliant | = | 18 | `4r1k1/n4ppp/b3p3/p1rpB3/8/P3PP2/1P3KPP/3Q3R w - - 0 24` |
| obf-heldout-078 | 46 · Rxe3 | brilliant | brilliant | = | 18 | `4r1k1/1p1q1pp1/3b1nbp/3P1n2/1pPNp3/r3B1PP/1R1NQPBK/5R2 b - - 2 23` |
| obf-heldout-079 | 7 · Bc4 | brilliant | brilliant | = | 18 | `rnbqkbnr/pp2pppp/2p5/8/3pP3/2N2Q2/PPPP1PPP/R1B1KBNR w KQkq - 0 4` |
| obf-heldout-079 | 66 · Rxh3 | brilliant | brilliant | = | 18 | `5k1r/1b2rp2/1p3Nn1/p3n1Q1/3p4/PB1P3P/1PP3P1/6K1 b - - 1 33` |
| obf-heldout-080 | 50 · Rxb2 | brilliant | brilliant | = | 18 | `1r4k1/3bbppp/3p1n2/q3pP2/Np6/1P1B3Q/PBr3PP/3R1R1K b - - 5 25` |
| obf-heldout-081 | 71 · Bxd5 | brilliant | brilliant | = | 18 | `6r1/1prn1p2/p2npk1p/P2p1p2/3P1N1P/R1P2BP1/1P3P2/1R3K2 w - - 16 36` |
| obf-heldout-083 | 41 · Rxf6 | brilliant | brilliant | = | 18 | `1r2kb1r/3b2p1/p2Ppn2/q1p1p1Bp/1pP4P/5R2/PP1QB1P1/1NKR4 w k - 0 21` |
| obf-heldout-084 | 51 · Nxh6 | brilliant | brilliant | = | 18 | `r4k2/ppnq1rp1/7p/3pPN2/2pP4/2P1P1Q1/PP5P/5RRK w - - 1 26` |
| obf-heldout-084 | 63 · Qe7 | brilliant | brilliant | = | 18 | `r1k1n3/pp3R2/4q2N/3pP1Q1/2pP4/2P1P3/PP5P/7K w - - 3 32` |
| obf-heldout-085 | 63 · Rxa6 | brilliant | brilliant | = | 18 | `r5k1/2r2p1p/p2R2pB/b7/8/8/5PPP/1R4K1 w - - 0 32` |
| obf-heldout-086 | 35 · Rxd7 | brilliant | brilliant | = | 18 | `r3k1r1/pppb1p2/4pBqp/2p5/4P2Q/5N2/P1P2PP1/2KR1B2 w q - 0 18` |
| obf-heldout-087 | 31 · Qa6 | brilliant | brilliant | = | 18 | `2kr3r/pppqn3/2n1p2p/6p1/Q2p2b1/2PB1NB1/P4PPP/1R3RK1 w - - 0 16` |
| obf-heldout-088 | 56 · Rxb3+ | brilliant | brilliant | = | 18 | `1r4k1/2p2ppb/7p/7P/1rpq2P1/pPQP4/P2R1P2/1KR2B2 b - - 1 28` |
| obf-heldout-089 | 36 · Qxc6 | brilliant | brilliant | = | 18 | `1k1r2nr/2pq4/2Np4/4p3/6bb/3Pp3/PPP1PPB1/R2QK2R b KQ - 0 18` |
| obf-heldout-090 | 74 · Kc6 | brilliant | brilliant | = | 18 | `r6r/2nk1NpP/4p3/1p2P3/p1pP4/7R/5P2/1R4K1 b - - 0 37` |
| obf-heldout-091 | 48 · Rxh2 | brilliant | brilliant | = | 18 | `1nkr3r/ppp5/4p1q1/1PP2pb1/3P2R1/4P3/P3N1PN/RQ4K1 b - - 0 24` |
| obf-heldout-094 | 27 · Bxh6 | brilliant | brilliant | = | 18 | `r1bq1rk1/p3npp1/1p2pn1p/8/1b1P1B2/2NB1N2/PP1Q1PPP/R3R1K1 w - - 2 14` |
| obf-heldout-096 | 33 · Bxh6 | brilliant | brilliant | = | 18 | `r1bq1rk1/pp2bpp1/1n2p2p/4P2Q/3p4/1BP3P1/P1P2PK1/R1B4R w - - 0 17` |
| obf-heldout-097 | 104 · Rxd2 | brilliant | brilliant | = | 18 | `3R4/5qbk/6p1/3pP2p/3Pp1bP/2N1Q1K1/1r1B4/8 b - - 13 52` |
| obf-heldout-098 | 50 · Rxd6 | brilliant | brilliant | = | 18 | `3r1rk1/1b2qp2/pNpN1n1p/2P3n1/1p1Pp1Pp/1P4b1/PBQ1B3/1K1R3R b - - 6 25` |
| obf-heldout-101 | 30 · Rxh4 | brilliant | brilliant | = | 18 | `rn1qkb1r/1p3p2/8/2pp4/p2Pb2N/2P1P1P1/PP2P1BP/R1BQK2R b KQkq - 0 15` |
| obf-heldout-101 | 38 · Rxf3+ | brilliant | brilliant | = | 18 | `1n2kb2/1p3p2/5r2/2pp4/p2Pb2q/2P1PB2/PP2P2P/R1B1QK1R b - - 5 19` |
| obf-heldout-102 | 21 · Nxd4 | brilliant | brilliant | = | 18 | `r2q1k1r/ppp1pPbp/5n2/8/3n1Bb1/2NB1N2/PPP2PP1/R2QK2R w KQ - 7 11` |
| obf-heldout-103 | 25 · Bxh6 | brilliant | brilliant | = | 18 | `rn1q1rk1/ppp1b1p1/4b2p/3nPp2/7P/2PB1N2/PP1B2P1/RNQ2RK1 w - f6 0 13` |
| obf-heldout-103 | 43 · Qxh7+ | brilliant | brilliant | = | 18 | `rn2q1rk/ppp1b2b/4P2Q/3n1R2/3N3P/2PB4/PP4P1/RN4K1 w - - 1 22` |
| obf-heldout-105 | 46 · Bxh3 | brilliant | brilliant | = | 18 | `r1b3r1/pp3p1k/2pp3p/4b1n1/3NPp1q/2P4P/PP1QBPPB/3R1R1K b - - 8 23` |
| obf-heldout-106 | 51 · Rxd4 | brilliant | brilliant | = | 18 | `r4k1r/1bq3p1/p4pQp/1pp2P1B/3bP3/2N4P/PP1R2P1/3R2K1 w - - 2 26` |
| obf-heldout-107 | 29 · Bxh6 | brilliant | brilliant | = | 18 | `r1bqr1k1/pp4p1/2n1p2p/2pnP2Q/8/2PB4/PP3PPP/R1B1R1K1 w - - 3 15` |
| obf-heldout-108 | 23 · Nf6+ | brilliant | brilliant | = | 18 | `r2q1rk1/1b1pnppp/p1n1p3/1pbN2B1/4P3/1B3N2/PP3PPP/R2QR1K1 w - - 8 12` |
| obf-heldout-109 | 50 · Qh4 | brilliant | brilliant | = | 18 | `r6r/p3qpk1/1p2p1p1/2ppPn2/3P1QP1/2PN1R2/PP3P2/R5K1 b - - 0 25` |
| obf-heldout-110 | 62 · Nxf4 | brilliant | brilliant | = | 18 | `5rk1/2b1qr2/4n1b1/2Pp3p/pP1PpPpP/P5P1/1Q1B1P2/R1R2BK1 b - - 0 31` |
| obf-heldout-110 | 64 · Rxf4 | brilliant | brilliant | = | 18 | `5rk1/2b1qr2/6b1/2Pp3p/pP1PpBpP/P5P1/1Q3P2/R1R2BK1 b - - 0 32` |
| obf-heldout-110 | 70 · Rf3 | brilliant | brilliant | = | 18 | `6k1/2b5/6b1/1PPp3p/p2Pprpq/P7/1Q3PB1/R1R3K1 b - - 0 35` |
| obf-heldout-111 | 48 · Nxe4 | brilliant | brilliant | = | 18 | `6k1/1bp3b1/1p1pp1pp/p1n5/2P1B1q1/1P3P2/PB2QP1P/3N1R1K b - - 4 24` |
| obf-heldout-113 | 29 · Ng5 | brilliant | brilliant | = | 18 | `r4k1r/1pq1bPpp/p1n5/2p5/P1PpPNb1/5N2/1PP3PP/R1BQ1RK1 w - - 3 15` |
| obf-heldout-114 | 42 · Rxf3 | brilliant | brilliant | = | 18 | `r4rk1/pq4p1/1p2p1pp/1Pp1P3/P2p4/2nP1N1P/2PQ1PP1/R3R1K1 b - - 0 21` |
| obf-heldout-116 | 18 · Ng4 | brilliant | brilliant | = | 18 | `rnbq1rk1/ppp1b1p1/3p1n1p/8/2PPp2B/4N3/PP3PPP/RN1QKB1R b KQ - 1 9` |
| obf-heldout-118 | 82 · Rxb3 | brilliant | brilliant | = | 18 | `1q6/1r2ppk1/3p2p1/p1pPP2p/PrBbQP1P/1P4P1/2R3K1/4R3 b - - 2 41` |
| obf-heldout-119 | 68 · Rxb3 | brilliant | brilliant | = | 18 | `8/4kp2/5q1p/1r1p1P2/4pP2/1N2P2P/p1P1Q2K/1n4R1 b - - 1 34` |
| obf-heldout-121 | 34 · Rxb2 | brilliant | brilliant | = | 18 | `1r3rk1/p1p1bppp/2n2n2/q7/5B2/2N1QPPB/PPP1N2P/2KR3b b - - 4 17` |
| obf-heldout-122 | 21 · Nxe5 | brilliant | brilliant | = | 18 | `r2qr1k1/pb1p1pp1/n1p2n1p/2b1p3/B3P2B/2NP1N2/PPP2PPP/R2Q1RK1 w - - 2 11` |
| obf-heldout-122 | 62 · Nxg4 | brilliant | brilliant | = | 18 | `3R4/pb3p1k/5npp/4qr2/1P4P1/5P2/P1Q4P/5RK1 b - - 0 31` |
| obf-heldout-123 | 59 · Qxe4 | brilliant | brilliant | = | 18 | `3rr2k/pp4pp/5p2/4qn2/4p3/P3Q2P/1P3PK1/3RRBN1 w - - 4 30` |
| obf-heldout-124 | 41 · Nxg6 | brilliant | brilliant | = | 18 | `3r1r2/ppqnb1k1/2p2ppp/8/3pP2N/P1PB3Q/1P4PP/R4RK1 w - - 0 21` |
| obf-heldout-125 | 32 · Nxe4 | brilliant | brilliant | = | 18 | `2r2rk1/p3p1bp/3ppnp1/q7/1n2P3/2N1BP2/1PPQ2PP/1K2RB1R b - - 1 16` |
| obf-heldout-126 | 100 · Qe1+ | brilliant | brilliant | = | 18 | `8/4r1kp/1p2q1p1/1R6/8/p1P2pNP/5N2/R6K b - - 0 50` |
| obf-heldout-128 | 54 · Nxf2 | brilliant | brilliant | = | 18 | `4r3/1p3pk1/pb3qp1/3pr2p/4n3/P2RPN1P/BPQ2PP1/3R2K1 b - - 1 27` |
| obf-heldout-129 | 42 · Rxf2 | brilliant | brilliant | = | 18 | `1r1qk3/2pn2p1/3b4/QbNp1p1p/3Pp3/1P2P2P/PB2NPr1/2R1K2R b K - 4 21` |
| obf-heldout-130 | 50 · Nf5 | brilliant | brilliant | = | 18 | `r1b3k1/1p2nR2/p1n1p1pp/q3P1N1/3p2P1/2NBB3/PP5P/5RK1 b - - 4 25` |
| obf-heldout-131 | 50 · Rxf3 | brilliant | brilliant | = | 18 | `5rk1/7p/2pqb3/2np2p1/3N4/2N1PB1P/3K1P2/Q6R b - - 0 25` |
| obf-heldout-131 | 82 · Bd3+ | brilliant | brilliant | = | 18 | `8/7p/R7/5bNk/3P3P/8/4KP2/2q5 b - - 0 41` |
| obf-heldout-132 | 49 · Rxe6 | brilliant | brilliant | = | 18 | `r4rk1/1p1PQp1p/4n1p1/8/p7/P6P/1qB2PP1/3RR1K1 w - - 1 25` |
| obf-heldout-133 | 64 · Qe1 | brilliant | brilliant | = | 18 | `4r2k/pp4p1/2b4p/2P2p2/6nN/1Bq3QR/P3rPPP/5RK1 b - - 4 32` |
| obf-heldout-133 | 86 · Bxf3+ | brilliant | brilliant | = | 18 | `8/pp5k/2b4p/2P3pB/5pN1/5P2/P2rr2P/5R1K b - - 3 43` |
| obf-heldout-134 | 29 · Nxg5 | brilliant | brilliant | = | 18 | `r1bq1rk1/1p3pb1/p1np1n1p/2p2Pp1/2P1PB2/2NB1N2/PP1Q2PP/R4RK1 w - - 0 15` |
| obf-heldout-135 | 103 · Rxe4 | brilliant | brilliant | = | 18 | `6k1/5r2/8/1p1p2r1/p2Pn3/2PNR1P1/1P4K1/4R3 w - - 8 52` |
| obf-heldout-136 | 21 · Nxe5 | brilliant | brilliant | = | 18 | `r3kb1r/ppqn2p1/2p1bn1p/4pp2/8/3P1NP1/PPPN1PBP/R1BQR1K1 w kq - 0 11` |
| obf-heldout-137 | 80 · Rcxc6 | brilliant | brilliant | = | 18 | `2r2k2/3nb1p1/1rN4p/1P2p3/P1ppP1P1/7P/1BR3K1/3R4 b - - 0 40` |
| obf-heldout-137 | 134 · Bc3 | brilliant | brilliant | = | 18 | `8/8/8/4b1p1/5pP1/R3k2P/3p4/5K2 b - - 1 67` |
| obf-heldout-138 | 38 · Bf3 | brilliant | brilliant | = | 18 | `r4r1k/ppp3pp/5n2/5q1b/1BQPp3/7P/PP3PP1/R4RK1 b - - 1 19` |
| obf-heldout-138 | 51 · Qxf4 | brilliant | brilliant | = | 18 | `5r1k/pp4pp/8/7q/3P1n2/5pQP/PP3P2/2R2RK1 w - - 2 26` |
| obf-heldout-140 | 52 · Bxh2 | brilliant | brilliant | = | 18 | `6rk/p4Q1p/1p2p2q/4bp2/3r4/1PN5/1PP2R1P/4R2K b - - 1 26` |
| obf-heldout-140 | 54 · Qxh2+ | brilliant | brilliant | = | 18 | `6rk/p4Q1p/1p2p2q/5p2/3r4/1PN5/1PP4R/4R2K b - - 0 27` |
| obf-heldout-141 | 35 · Nxb5 | brilliant | brilliant | = | 18 | `r2qk1rb/2pn1p1p/p2p4/1p1PpQn1/B3P3/2N1B3/PPP2P2/2KR3R w q - 0 18` |
| obf-heldout-143 | 33 · Rxb5 | brilliant | brilliant | = | 18 | `2kr1b1r/1R2p1pp/p2p2p1/qbpP4/4P3/P4N2/2PN1PP1/3QK2R w K - 1 17` |
| obf-heldout-144 | 30 · Nc3+ | brilliant | brilliant | = | 18 | `r3k2r/1b1np1bp/p1ppp3/q2n3p/1p1P4/3BBNN1/PPPQ1PP1/1K1R3R b kq - 3 15` |
| obf-heldout-144 | 46 · Rxb3 | brilliant | brilliant | = | 18 | `1r2k2r/3np2p/p3pb2/q2p3N/2pP1B2/1Bp2P2/P1P2P2/K1QR3R b k - 2 23` |
| obf-heldout-145 | 21 · Rxh7 | brilliant | brilliant | = | 18 | `r1bq1rk1/pp1pb1pp/2n3p1/2pN4/8/3BP3/PPP2PP1/R2QK1NR w KQ - 1 11` |
| obf-heldout-146 | 33 · Rxd5 | brilliant | brilliant | = | 18 | `r4bkr/pp1b2p1/2n1p1Np/2pn4/2B2B2/8/PPP2PPP/3RR1K1 w - - 6 17` |
| obf-heldout-147 | 52 · Rxa3 | brilliant | brilliant | = | 18 | `rr6/2pk4/8/2b1p1p1/1PPpP2p/P2PpP2/2K3P1/1R3B1R b - - 0 26` |
| obf-heldout-148 | 32 · Bxb2 | brilliant | brilliant | = | 18 | `2krr3/pp3p1p/2p2Pp1/2n5/4P3/2P2BP1/PPK4P/RNb1R3 b - - 0 16` |
| obf-heldout-149 | 35 · Rxh7 | brilliant | brilliant | = | 18 | `r4rk1/pp1b1p1p/4p1p1/2P1Q3/4B3/2P2PP1/qP3P2/2KR3R w - - 2 18` |
| obf-heldout-150 | 48 · Rxc3 | brilliant | brilliant | = | 18 | `2rr2k1/1b1pbppp/p3p3/4q3/4P1QP/2NB1PP1/PP6/1K1R3R b - - 0 24` |
| obf-heldout-152 | 37 · Qg6+ | brilliant | brilliant | = | 18 | `rnbqk2r/ppp1p2p/5n1Q/3PN3/8/8/P1P2PP1/1R2K2R w K - 2 19` |
| obf-heldout-154 | 18 · Nxe4 | brilliant | brilliant | = | 18 | `r1bq1rk1/ppp1bpp1/2np1n1p/8/2BPP3/2N1BN2/PP3PPP/R2Q1RK1 b - - 4 9` |
| obf-heldout-154 | 39 · Rxe6 | brilliant | brilliant | = | 18 | `r2qr2k/pp3p1B/2p1bb1Q/3n4/8/5N2/PP3PPP/3RR1K1 w - - 3 20` |
| obf-heldout-156 | 48 · gxf4 | brilliant | brilliant | = | 18 | `3r2k1/pp2Bp1p/8/4b1p1/2b2N2/2Pp1RP1/P2P3P/7K b - - 1 24` |
| obf-heldout-156 | 54 · Bxc3 | brilliant | brilliant | = | 18 | `3B2k1/pp3p1p/8/3bb3/8/2Pp1RP1/P2P2K1/8 b - - 0 27` |
| obf-heldout-157 | 43 · Rxh5 | brilliant | brilliant | = | 18 | `r2qr1k1/5p1N/3Pb1pQ/p3p2n/1p5R/1B6/PP3PPP/R5K1 w - - 1 22` |
| obf-heldout-158 | 47 · Rh8+ | brilliant | brilliant | = | 18 | `r1b2k2/pp3Pb1/4p1Q1/5n2/2p2P2/P6R/1Pn1K3/2B5 w - - 1 24` |
| obf-heldout-159 | 37 · Qh7 | brilliant | brilliant | = | 18 | `r2k1b1r/ppp1p3/4P1Qp/3qn3/3p4/6N1/PPPP2PP/R1B2RK1 w - - 1 19` |
| obf-heldout-160 | 90 · Rxc6 | brilliant | brilliant | = | 18 | `6k1/q4p2/1rB3p1/1Pp1p1Bp/3b3P/3P2P1/2Q2PK1/8 b - - 1 45` |
| obf-heldout-161 | 19 · Nxd5 | brilliant | brilliant | = | 18 | `r2q1rk1/pp1n1pp1/2p1bn1p/3pp3/1b2P3/1BNP3P/PPPBNPP1/R2Q1RK1 w - - 1 10` |
| obf-heldout-162 | 78 · Rxa1 | brilliant | brilliant | = | 18 | `8/6p1/4P1k1/p7/1b4p1/r5Pp/2p2P1P/B1R2K2 b - - 1 39` |
| obf-heldout-164 | 73 · f4 | brilliant | brilliant | = | 18 | `4R3/4Pppk/6b1/1p1Nr1Pp/2p4P/5PK1/8/8 w - - 3 37` |
| obf-heldout-165 | 61 · Qxe8 | brilliant | brilliant | = | 18 | `2q1rn1k/p1N3p1/1p1p1p1p/4r2Q/2PNb2P/1P2R3/P1P3P1/4R1K1 w - - 1 31` |
| obf-heldout-166 | 27 · Nxe6 | brilliant | brilliant | = | 18 | `r3kb1r/ppp2ppb/4pn1p/8/2Bq1NPP/2N2P2/PPP1Q3/R3K2R w KQkq - 0 14` |
| obf-heldout-167 | 19 · Nd5 | brilliant | brilliant | = | 18 | `rn2kb1r/1bqp1ppp/pp2pn2/8/2P1P3/2NB1N2/PP3PPP/R1BQR1K1 w kq - 2 10` |
| obf-heldout-167 | 37 · Qxf7 | brilliant | brilliant | = | 18 | `rn1k1r2/1bqp1pN1/1p1b1p1p/p2P3Q/2P5/3B4/PP3PP1/R3R2K w - - 0 19` |
| obf-heldout-167 | 58 · Rxf5 | brilliant | brilliant | = | 18 | `5rr1/kb1p4/1pqP4/p1n2N2/2P5/3BQP2/PP4Pb/R3RK2 b - - 0 29` |
| obf-heldout-169 | 28 · Bxh3 | brilliant | brilliant | = | 18 | `5rk1/p1pq1p1p/2ppbp2/2b5/4P2N/2PB3P/Pr3PP1/R2Q1RK1 b - - 1 14` |
| obf-heldout-170 | 66 · Raf8 | brilliant | brilliant | = | 18 | `r7/pp6/3pkr2/4p3/1nP5/PP4R1/1B3PK1/R7 b - - 0 33` |
| obf-heldout-170 | 102 · Rb2+ | brilliant | brilliant | = | 18 | `8/pr6/8/2p1r3/2kp4/P2R1P2/2K3R1/8 b - - 15 51` |
| obf-heldout-171 | 48 · Ng3+ | brilliant | brilliant | = | 18 | `3qk2r/1b3p2/pb2p1p1/1p2PnN1/1PpP1P1p/P7/4Q1PP/R4RBK b k - 1 24` |
| obf-heldout-172 | 33 · Bxe6+ | brilliant | brilliant | = | 18 | `rn1r2k1/pb4pp/1p2pq2/5N2/2B5/2P1P2P/P4PP1/R2Q1RK1 w - - 1 17` |
| obf-heldout-173 | 108 · Bxh6 | brilliant | brilliant | = | 18 | `5k2/8/5BKP/p7/5b2/8/8/8 b - - 0 54` |
| obf-heldout-175 | 36 · Nxb4 | brilliant | brilliant | = | 18 | `2k4r/1pp1qpb1/2n1b2p/1r2p3/pP1pP1nN/P2P2PN/1BPQ1PB1/1K1R3R b - - 0 18` |
| obf-heldout-175 | 46 · Rb2 | brilliant | brilliant | = | 18 | `2k4r/1pp2pb1/4b2p/2q1p3/1r2P1nN/p1pP2PN/2Q2PB1/K1BR3R b - - 1 23` |
| obf-heldout-176 | 45 · Nf6+ | brilliant | brilliant | = | 18 | `r4rk1/pp1q1ppp/n1pPb2n/4P1N1/4NQ2/P6P/1PP3P1/R4R1K w - - 1 23` |
| obf-heldout-177 | 23 · Bxh7+ | brilliant | brilliant | = | 18 | `r1bq1rk1/p1bn1ppp/2p1p3/3pP3/8/3B1N2/PPP1QPPP/R1B2RK1 w - - 3 12` |
| obf-heldout-178 | 58 · Nxg4 | brilliant | brilliant | = | 18 | `4r1k1/4qp2/p4npp/1p1pr3/5QP1/2P5/PPBR1PKP/3R4 b - - 5 29` |
| obf-heldout-179 | 23 · Rxf5 | brilliant | brilliant | = | 18 | `r1bq1rk1/1p1p1pb1/p1n3p1/2p2nNp/P1B4P/2N5/1PPP2P1/R1BQ1RK1 w - - 0 12` |
| obf-heldout-181 | 31 · Bxd5 | brilliant | brilliant | = | 18 | `r1b2rk1/1p2bppp/2p5/p1np4/Pq4P1/1BN1BP2/1PPQ1P1P/1K1RR3 w - - 3 16` |
| obf-heldout-182 | 45 · Bxh7+ | brilliant | brilliant | = | 18 | `r2q1rk1/pp3ppp/2pbp3/8/3PB2n/2P2QB1/PP3PP1/3RR1K1 w - - 0 23` |
| obf-heldout-183 | 18 · Nxd4 | brilliant | brilliant | = | 18 | `r2qkb1r/ppp1pppp/2n5/8/1n1P4/2N2P2/PPP1N1PP/R1BQK2R b KQkq - 4 9` |
| obf-heldout-184 | 69 · Bxh7+ | brilliant | brilliant | = | 18 | `3r2k1/4rpqp/p7/2p1PBp1/1pP3N1/4P1P1/P1QP3P/5RK1 w - - 4 35` |
| obf-heldout-185 | 39 · Bxh6 | brilliant | brilliant | = | 18 | `r4k2/ppqbr1p1/2p1p2p/3nP2Q/6R1/3P4/PP1B1PPP/R5K1 w - - 3 20` |
| obf-heldout-188 | 47 · Rh8+ | brilliant | brilliant | = | 18 | `r3r1k1/p2nqpp1/1p4P1/2pp2P1/3P4/2Pp2Q1/P1P2PK1/1R5R w - - 0 24` |
| obf-heldout-190 | 52 · Rxd3 | brilliant | brilliant | = | 18 | `8/2p2pkp/3pnqp1/5r2/2P5/3NP2P/1R1r1PP1/1Q3RK1 b - - 5 26` |

### missed-brilliant-bxf7

| Ply | Source | Expected | OpenPly | Diff | Depth | FEN |
| --- | --- | --- | --- | --- | --- | --- |
| 12 · b5 | chesscom | blunder | mistake | **≠** | 24 | `r1bqkb1r/1ppp1ppp/p1n2n2/8/2BNP3/2N5/PPP2PPP/R1BQK2R b KQkq - 0 6` |
| 20 · bxc3 | chesscom | inaccuracy | good | **≠** | 24 | `r1bk1b1r/2p2Bpp/p1p2n2/4P3/1p6/2N5/PPP2PPP/R1B1K2R b KQ - 0 10` |
| 24 · gxf6 | chesscom | mistake | good | **≠** | 24 | `r1bk1b1r/2p2Bpp/p1p2P2/8/8/8/PBP2PPP/R3K2R b KQ - 0 12` |
| 27 · Bc4 | chesscom | best | excellent | **≠** | 24 | `r1b2b1r/2p1kB1p/p1p2p2/8/8/8/PBP2PPP/2KR3R w - - 2 14` |
| 30 · Bg4 | chesscom | excellent | good | **≠** | 24 | `r1b4r/2p1k2p/p1p2p1b/8/2B5/8/PBP2PPP/1K1R3R b - - 5 15` |
| 31 · Rhe1+ | chesscom | excellent | good | **≠** | 24 | `r6r/2p1k2p/p1p2p1b/8/2B3b1/8/PBP2PPP/1K1R3R w - - 6 16` |
| 36 · Bg4 | chesscom | good | excellent | **≠** | 24 | `r4k1B/2p4p/p1p4b/8/2B5/8/P1P2PPP/1K1bR3 b - - 0 18` |
| 37 · Re4 | chesscom | inaccuracy | good | **≠** | 24 | `r4k1B/2p4p/p1p4b/8/2B3b1/8/P1P2PPP/1K2R3 w - - 1 19` |
| 41 · Rxf5+ | chesscom | great | best | **≠** | 24 | `r4k1B/2p3bp/p1p5/4Rb2/2B5/8/P1P2PPP/1K6 w - - 5 21` |
| 42 · Ke7 | chesscom | excellent | best | **≠** | 24 | `r4k1B/2p3bp/p1p5/5R2/2B5/8/P1P2PPP/1K6 b - - 0 21` |
| 43 · Bxg7 | chesscom | excellent | best | **≠** | 24 | `r6B/2p1k1bp/p1p5/5R2/2B5/8/P1P2PPP/1K6 w - - 1 22` |
| 44 · Rg8 | chesscom | excellent | inaccuracy | **≠** | 24 | `r7/2p1k1Bp/p1p5/5R2/2B5/8/P1P2PPP/1K6 b - - 0 22` |
| 46 · Ke8 | chesscom | good | excellent | **≠** | 24 | `6B1/2p1k1Bp/p1p5/5R2/8/8/P1P2PPP/1K6 b - - 0 23` |
| 51 · h4 | chesscom | best | excellent | **≠** | 24 | `5RB1/2p1k1B1/p1p5/7p/5P2/8/P1P3PP/1K6 w - - 0 26` |
| 52 · c5 | chesscom | good | best | **≠** | 24 | `5RB1/2p1k1B1/p1p5/7p/5P1P/8/P1P3P1/1K6 b - - 0 26` |
| 1 · e4 | chesscom | book | book | = | 24 | `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1` |
| 2 · e5 | chesscom | book | book | = | 24 | `rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1` |
| 3 · Nf3 | chesscom | book | book | = | 24 | `rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2` |
| 4 · Nc6 | chesscom | book | book | = | 24 | `rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2` |
| 5 · Nc3 | chesscom | book | book | = | 24 | `r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3` |
| 6 · Nf6 | chesscom | book | book | = | 24 | `r1bqkbnr/pppp1ppp/2n5/4p3/4P3/2N2N2/PPPP1PPP/R1BQKB1R b KQkq - 3 3` |
| 7 · Bc4 | chesscom | book | book | = | 24 | `r1bqkb1r/pppp1ppp/2n2n2/4p3/4P3/2N2N2/PPPP1PPP/R1BQKB1R w KQkq - 4 4` |
| 8 · a6 | chesscom | good | good | = | 24 | `r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R b KQkq - 5 4` |
| 9 · d4 | chesscom | best | best | = | 24 | `r1bqkb1r/1ppp1ppp/p1n2n2/4p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R w KQkq - 0 5` |
| 10 · exd4 | chesscom | excellent | excellent | = | 24 | `r1bqkb1r/1ppp1ppp/p1n2n2/4p3/2BPP3/2N2N2/PPP2PPP/R1BQK2R b KQkq - 0 5` |
| 11 · Nxd4 | chesscom | best | best | = | 24 | `r1bqkb1r/1ppp1ppp/p1n2n2/8/2BpP3/2N2N2/PPP2PPP/R1BQK2R w KQkq - 0 6` |
| 13 · Nxc6 | chesscom | great | great | = | 24 | `r1bqkb1r/2pp1ppp/p1n2n2/1p6/2BNP3/2N5/PPP2PPP/R1BQK2R w KQkq - 0 7` |
| 14 · dxc6 | chesscom | best | best | = | 24 | `r1bqkb1r/2pp1ppp/p1N2n2/1p6/2B1P3/2N5/PPP2PPP/R1BQK2R b KQkq - 0 7` |
| 15 · Qxd8+ | chesscom | miss | miss | = | 24 | `r1bqkb1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1BQK2R w KQkq - 0 8` |
| 16 · Kxd8 | chesscom | forced | forced | = | 24 | `r1bQkb1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1B1K2R b KQkq - 0 8` |
| 17 · Bxf7 | chesscom | best | best | = | 24 | `r1bk1b1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1B1K2R w KQ - 0 9` |
| 18 · b4 | chesscom | best | best | = | 24 | `r1bk1b1r/2p2Bpp/p1p2n2/1p6/4P3/2N5/PPP2PPP/R1B1K2R b KQ - 0 9` |
| 19 · e5 | chesscom | excellent | excellent | = | 24 | `r1bk1b1r/2p2Bpp/p1p2n2/8/1p2P3/2N5/PPP2PPP/R1B1K2R w KQ - 0 10` |
| 21 · exf6 | chesscom | great | great | = | 24 | `r1bk1b1r/2p2Bpp/p1p2n2/4P3/8/2p5/PPP2PPP/R1B1K2R w KQ - 0 11` |
| 22 · cxb2 | chesscom | mistake | mistake | = | 24 | `r1bk1b1r/2p2Bpp/p1p2P2/8/8/2p5/PPP2PPP/R1B1K2R b KQ - 0 11` |
| 23 · Bxb2 | chesscom | best | best | = | 24 | `r1bk1b1r/2p2Bpp/p1p2P2/8/8/8/PpP2PPP/R1B1K2R w KQ - 0 12` |
| 25 · O-O-O+ | chesscom | excellent | excellent | = | 24 | `r1bk1b1r/2p2B1p/p1p2p2/8/8/8/PBP2PPP/R3K2R w KQ - 0 13` |
| 26 · Ke7 | chesscom | excellent | excellent | = | 24 | `r1bk1b1r/2p2B1p/p1p2p2/8/8/8/PBP2PPP/2KR3R b - - 1 13` |
| 28 · Bh6+ | chesscom | best | best | = | 24 | `r1b2b1r/2p1k2p/p1p2p2/8/2B5/8/PBP2PPP/2KR3R b - - 3 14` |
| 29 · Kb1 | chesscom | best | best | = | 24 | `r1b4r/2p1k2p/p1p2p1b/8/2B5/8/PBP2PPP/2KR3R w - - 4 15` |
| 32 · Kf8 | chesscom | best | best | = | 24 | `r6r/2p1k2p/p1p2p1b/8/2B3b1/8/PBP2PPP/1K1RR3 b - - 7 16` |
| 33 · Bxf6 | chesscom | inaccuracy | inaccuracy | = | 24 | `r4k1r/2p4p/p1p2p1b/8/2B3b1/8/PBP2PPP/1K1RR3 w - - 8 17` |
| 34 · Bxd1 | chesscom | best | best | = | 24 | `r4k1r/2p4p/p1p2B1b/8/2B3b1/8/P1P2PPP/1K1RR3 b - - 0 17` |
| 35 · Bxh8 | chesscom | great | great | = | 24 | `r4k1r/2p4p/p1p2B1b/8/2B5/8/P1P2PPP/1K1bR3 w - - 0 18` |
| 38 · Bf5 | chesscom | best | best | = | 24 | `r4k1B/2p4p/p1p4b/8/2B1R1b1/8/P1P2PPP/1K6 b - - 2 19` |
| 39 · Re5 | chesscom | best | best | = | 24 | `r4k1B/2p4p/p1p4b/5b2/2B1R3/8/P1P2PPP/1K6 w - - 3 20` |
| 40 · Bg7 | chesscom | mistake | mistake | = | 24 | `r4k1B/2p4p/p1p4b/4Rb2/2B5/8/P1P2PPP/1K6 b - - 4 20` |
| 45 · Bxg8 | chesscom | excellent | excellent | = | 24 | `6r1/2p1k1Bp/p1p5/5R2/2B5/8/P1P2PPP/1K6 w - - 1 23` |
| 47 · Rf8+ | chesscom | excellent | excellent | = | 24 | `4k1B1/2p3Bp/p1p5/5R2/8/8/P1P2PPP/1K6 w - - 1 24` |
| 48 · Ke7 | chesscom | excellent | excellent | = | 24 | `4kRB1/2p3Bp/p1p5/8/8/8/P1P2PPP/1K6 b - - 2 24` |
| 49 · f4 | chesscom | best | best | = | 24 | `5RB1/2p1k1Bp/p1p5/8/8/8/P1P2PPP/1K6 w - - 3 25` |
| 50 · h5 | chesscom | excellent | excellent | = | 24 | `5RB1/2p1k1Bp/p1p5/8/5P2/8/P1P3PP/1K6 b - - 0 25` |
| 53 · f5 | chesscom | best | best | = | 24 | `5RB1/2p1k1B1/p7/2p4p/5P1P/8/P1P3P1/1K6 w - - 0 27` |
| 54 · c4 | chesscom | excellent | excellent | = | 24 | `5RB1/2p1k1B1/p7/2p2P1p/7P/8/P1P3P1/1K6 b - - 0 27` |
| 55 · f6+ | chesscom | best | best | = | 24 | `5RB1/2p1k1B1/p7/5P1p/2p4P/8/P1P3P1/1K6 w - - 0 28` |
| 56 · Kd6 | chesscom | best | best | = | 24 | `5RB1/2p1k1B1/p4P2/7p/2p4P/8/P1P3P1/1K6 b - - 0 28` |
| 57 · Rd8+ | chesscom | excellent | excellent | = | 24 | `5RB1/2p3B1/p2k1P2/7p/2p4P/8/P1P3P1/1K6 w - - 1 29` |
| 58 · Ke5 | chesscom | best | best | = | 24 | `3R2B1/2p3B1/p2k1P2/7p/2p4P/8/P1P3P1/1K6 b - - 2 29` |
| 59 · f7+ | chesscom | best | best | = | 24 | `3R2B1/2p3B1/p4P2/4k2p/2p4P/8/P1P3P1/1K6 w - - 3 30` |
| 60 · Ke6 | chesscom | inaccuracy | inaccuracy | = | 24 | `3R2B1/2p2PB1/p7/4k2p/2p4P/8/P1P3P1/1K6 b - - 0 30` |
| 61 · f8=Q# | chesscom | best | best | = | 24 | `3R2B1/2p2PB1/p3k3/7p/2p4P/8/P1P3P1/1K6 w - - 1 31` |

### chessigma-bf7-already-winning

| Ply | Source | Expected | OpenPly | Diff | Depth | FEN |
| --- | --- | --- | --- | --- | --- | --- |
| 25 · Bf7+ | chessigma | brilliant | best | **≠** | 20 | `rn1qk1nr/pb4bp/6p1/1pp1Pp2/8/1BN2NB1/PPP2PPP/R2QK2R w KQkq - 0 13` |

### brilliant-bg5-ignored-threat

| Ply | Source | Expected | OpenPly | Diff | Depth | FEN |
| --- | --- | --- | --- | --- | --- | --- |
| 34 · Bg5 | chesscom | brilliant | brilliant | = | 24 | `r4rk1/4qppp/p1p2b2/2Pp1b2/1P1P4/P1N1P3/3QB1PP/R4RK1 b - - 0 17` |

### Great/Best classifier inputs

| Case | Source | Expected | OpenPly | Diff |
| --- | --- | --- | --- | --- |
| unique-003-Bxd4 | chesscom | great | best | **≠** |
| unique-005-Rc1+ | chesscom | best | great | **≠** |
| unique-006-bxc6 | chesscom | best | great | **≠** |
| unique-013-cxd5 | chesscom | best | great | **≠** |
| unique-018-Qh6+ | chesscom | great | best | **≠** |
| unique-020-Bxf7+ | chesscom | great | best | **≠** |
| unique-032-Rd7+ | chesscom | great | best | **≠** |
| unique-035-Qd2+ | chesscom | great | best | **≠** |
| unique-038-Kd2 | chesscom | great | best | **≠** |
| unique-041-Rf7 | chesscom | great | best | **≠** |
| unique-051-Qc1+ | chesscom | great | best | **≠** |
| unique-053-Rxa6 | chesscom | great | best | **≠** |
| unique-055-Ke2 | chesscom | great | best | **≠** |
| unique-059-Nxg6 | chesscom | great | best | **≠** |
| unique-061-Nd5 | chesscom | best | great | **≠** |
| unique-075-Bxd3 | chesscom | great | best | **≠** |
| unique-078-Rxd1 | chesscom | best | great | **≠** |
| unique-080-Nd5 | chesscom | great | best | **≠** |
| unique-081-Nxd4 | chesscom | best | great | **≠** |
| unique-087-Bg7 | chesscom | great | best | **≠** |
| unique-001-cxd5 | chesscom | best | best | = |
| unique-002-O-O-O | chesscom | great | great | = |
| unique-004-Nxe5 | chesscom | great | great | = |
| unique-007-Nxd3 | chesscom | great | great | = |
| unique-008-Kd6 | chesscom | great | great | = |
| unique-009-Rd3 | chesscom | great | great | = |
| unique-010-Bxc3 | chesscom | great | great | = |
| unique-011-Qxe4+ | chesscom | great | great | = |
| unique-012-Kg8 | chesscom | great | great | = |
| unique-014-Nxg6+ | chesscom | best | best | = |
| unique-015-Bxf3 | chesscom | great | great | = |
| unique-016-Rd1 | chesscom | great | great | = |
| unique-017-Rh4 | chesscom | great | great | = |
| unique-019-Bxe5 | chesscom | best | best | = |
| unique-021-Ng3+ | chesscom | great | great | = |
| unique-022-Qe3+ | chesscom | great | great | = |
| unique-023-a5 | chesscom | great | great | = |
| unique-024-Bh7+ | chesscom | great | great | = |
| unique-025-gxh4 | chesscom | best | best | = |
| unique-026-e6 | chesscom | great | great | = |
| unique-027-Bf4+ | chesscom | great | great | = |
| unique-028-fxe6+ | chesscom | great | great | = |
| unique-029-Bxg7 | chesscom | best | best | = |
| unique-030-Qe2 | chesscom | great | great | = |
| unique-031-Qe1+ | chesscom | great | great | = |
| unique-033-Rc8 | chesscom | great | great | = |
| unique-034-d6+ | chesscom | great | great | = |
| unique-036-Ne5+ | chesscom | great | great | = |
| unique-037-Nf7 | chesscom | great | great | = |
| unique-039-b4 | chesscom | great | great | = |
| unique-040-O-O | chesscom | great | great | = |
| unique-042-Qe2 | chesscom | great | great | = |
| unique-043-Kb1 | chesscom | great | great | = |
| unique-044-Ka7 | chesscom | great | great | = |
| unique-045-Qxf6 | chesscom | best | best | = |
| unique-046-c2 | chesscom | great | great | = |
| unique-047-Na5 | chesscom | great | great | = |
| unique-048-d5 | chesscom | great | great | = |
| unique-049-e6 | chesscom | great | great | = |
| unique-050-Kxf2 | chesscom | best | best | = |
| unique-052-Rh4 | chesscom | great | great | = |
| unique-054-Rxd8 | chesscom | best | best | = |
| unique-056-Nxc3 | chesscom | great | great | = |
| unique-057-Rc2+ | chesscom | great | great | = |
| unique-058-Kxg7 | chesscom | great | great | = |
| unique-060-Nf8 | chesscom | great | great | = |
| unique-062-Qxh4 | chesscom | best | best | = |
| unique-063-Nf5 | chesscom | great | great | = |
| unique-064-Ka3 | chesscom | great | great | = |
| unique-065-Re7+ | chesscom | great | great | = |
| unique-066-Rg8 | chesscom | great | great | = |
| unique-067-Qxd5 | chesscom | great | great | = |
| unique-068-Bxb5 | chesscom | best | best | = |
| unique-069-Rxd3 | chesscom | best | best | = |
| unique-070-Be4 | chesscom | great | great | = |
| unique-071-Ne3 | chesscom | great | great | = |
| unique-072-Nxe4 | chesscom | best | best | = |
| unique-073-Ke8 | chesscom | great | great | = |
| unique-074-Qxb7 | chesscom | best | best | = |
| unique-076-Bd4 | chesscom | great | great | = |
| unique-077-Ne6 | chesscom | great | great | = |
| unique-079-Ke6 | chesscom | great | great | = |
| unique-082-Qf7+ | chesscom | great | great | = |
| unique-083-bxc4 | chesscom | best | best | = |
| unique-084-Nd5+ | chesscom | great | great | = |
| unique-085-Nxe6 | chesscom | great | great | = |
| unique-086-Bf4+ | chesscom | great | great | = |
| unique-088-Bxd6 | chesscom | great | great | = |
| unique-089-Qa5+ | chesscom | great | great | = |
| unique-090-cxd6 | chesscom | great | great | = |
| unique-091-Rc8 | chesscom | best | best | = |
| unique-092-Bxc3 | chesscom | best | best | = |
| unique-093-Qxc5+ | chesscom | best | best | = |
| unique-094-g5 | chesscom | great | great | = |
