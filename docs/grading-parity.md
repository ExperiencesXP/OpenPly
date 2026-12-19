# OpenPly move classification · Chess.com parity

**121/156 labels matched** on a selected calibration sample. Game replay contributed 47/62 matches and the Great/Best classifier test contributed 74/94. The latter deliberately oversamples rare moves. These figures describe this sample only.

## Per-class results

Over-calls count false positives per 1,000 labelled moves. A dash means the denominator is zero. Forced replies stay in the totals.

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

## Confusion matrix

Rows give Chess.com labels. Columns give OpenPly predictions.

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

Run `python tools/openply-parity/tools/benchmark.py --check` from the repository root. Grading commit `04076a8a5fd992d5a77c7b9dd5d09147f9891b97` (local grading input changes: no), rules `openply-grading-13`. Default options, stored ratings and frozen engine lines. No engine search or ML.

- **missed-brilliant-bxf7** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 512, "id": "stockfish", "protocolVersion": 1, "threads": 2, "version": "19", "weightsHash": "7cb8b1aa3503053484c9cc933a9df546"}`

- **chessigma-bf7-already-winning** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 256, "id": "stockfish", "protocolVersion": 1, "threads": 2, "version": "19", "weightsHash": "7cb8b1aa3503053484c9cc933a9df546"}`

- **brilliant-bg5-ignored-threat** · `{"backend": "desktop", "epCurveVersion": "1", "hashMb": 512, "id": "stockfish", "protocolVersion": 1, "threads": 2, "version": "19", "weightsHash": "7cb8b1aa3503053484c9cc933a9df546"}`

open-brilly-finder chess.com labels; 96 Great rows and 96 distinct eval-matched Best controls, local Stockfish depth 18 MultiPV 3, two threads. Only the 94 rows with a local best-to-second gap of at least 0.10 EP are included. This fixture omits FENs, engine version and weights.

| Fixture in spec/grading | SHA-256 |
| --- | --- |
| chesscom-reference-games.json | `15b44a7985d394b73694d95f4c6dfc9b3b2aa807f30ef1f1657db05da89f0d09` |
| real-brilliant-cases.json | `c4e572669d637568dbc7dde0c48db11e336eed9ca34833441fa87c28598f23a7` |
| great-only-move-corpus.json | `e0f932c51762a024f7edb2aaca8efcb1f7c9e2b61835cf467cb59f6a351cdfbd` |
| chesscom-parity-kjsdiweh.json | `4cb38753cad0f08e705f654b1d0ebeb6b800bfdf61d5f523191a8d2340d65402` |
| chesscom-reference-labels.json | `cbd95ff56061434bf5287e964b02ad13c7707516ba70d4bf3ffa89011731e2e2` |

## Position audit

263 moves graded. Only external labels for played moves enter the tables. Chessigma labels appear for context and are excluded from all scores. Differences appear first in each group. Depth and FEN refer to the position before the move.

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
| 25 · Bf7+ | chessigma | brilliant | brilliant | = | 20 | `rn1qk1nr/pb4bp/6p1/1pp1Pp2/8/1BN2NB1/PPP2PPP/R2QK2R w KQkq - 0 13` |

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
