# openply-cloud

Opt-in lookups in Lichess's cloud evaluation database, used to seed local analysis.

## What it is, and what it is not

`GET https://lichess.org/api/cloud-eval?fen=<FEN>&multiPv=<n>` answers **from a database of
positions Lichess's users already analysed**. It does not start a search:

* the start position answers `depth 75`, the position after `1.e4` `depth 60` with three PVs;
* a middlegame position nobody analysed answers HTTP 404
  (`{"error":"No cloud evaluation available for that position"}`).

So the database is dense in openings and empty a few moves into a game. That is the whole realistic
win: the opening positions of a game are looked up once, remembered in the archive, and every later
game that shares them skips those positions in all three local passes.

## Verified API facts (2026-11-25, live requests)

| Fact | Evidence |
| --- | --- |
| Scores are from **White's** point of view | the fool's-mate position (Black to move, Black mates in one, `…Qh4#`) answers `{"moves":"d8h4","mate":-1}`; from the mover's view it would be `+1` |
| `pvs[].moves` is the whole PV in UCI, best first | `"e7e5 g1f3 b8c6 …"` |
| `multiPv` is clamped to 5 by the server | `multiPv=6` and `multiPv=9` answer five `pvs`; `multiPv=0` behaves like 1 |
| Different `multiPv` widths are different cached entries | the same position answered depth 75 with one PV and depth 65 with five |
| A miss is a 404, not an error | 404 `{"error":"No cloud evaluation available for that position"}`; a missing `fen` parameter is 404 `{"error":"Missing FEN"}` |
| Responses are edge-cached | `cache-control: public, max-age=86400`, `cf-cache-status: HIT` |

Rules the crate enforces, from the Lichess API introduction: an identifying User-Agent on every
request (`OpenPly/<version> (+https://github.com/ExperiencesXP/OpenPly)`), one request at a time,
and on a 429 a pause of at least a minute before trying again.

## How it plugs in

1. `client::CloudClient` performs one lookup: the gate makes the request exclusive, the limiter
   spaces requests by one second and records 429s.
2. `cache::EvalCache` remembers every answer, hits **and** misses (a miss expires after 30 days).
   The desktop app implements it over the archive.
3. `seed::CloudSeeder` walks a game's positions in order, stops at the first position outside the
   database, bounds the number of requests per game (16), and **skips** rather than sleeps when the
   limiter is paused, so a 429 never holds up local analysis.
4. `eval::CloudEval::to_position_eval` converts to `openply_core::PositionEval`: scores negated into
   the mover's point of view, mates included, `knodes` kept in `Line::nodes`, PV in UCI.

Answers are not trusted blindly (`validate`, `CloudEval::checked`). Before anything is cached:

* the answer's FEN must name the position that was asked about (placement, side to move,
  castling, legal en-passant square), or it is refused as a format error and not cached;
* every PV is cut to its legal prefix; an answer whose PVs are all unplayable is refused;
* depth is clamped to `MAX_CLOUD_DEPTH` (250), so a bogus depth cannot make a position skip every
  local pass;
* bodies are capped at 256 KiB (`Content-Length` and streamed size), and logs quote at most
  120 characters of a body.

The HTTP client is built with the request timeout and the `User-Agent` above; if it cannot be
built, lookups fail with a network error (and an error is logged) instead of falling back to a
client without them. ChessDB `querypv` scores are taken as `±(30000 − plies)` for mates (the
recorded `…Qh4#` answer is 29999, mate in one ply) and kept as mate distances in moves; scores
from 20000 to 29000 are clamped centipawns.

A hit whose depth is at or above a pass's depth makes that position skip the pass; an entry of
depth 60 therefore removes the position from all three passes.

## Measurement (the maintainer's archive, 20 games, 2026-11-25)

Command:

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-$HOME/.cache/openply/data}"
cp "$OPENPLY_DATA/e2e-insights/openply.sqlite" measure/measure.sqlite
OPENPLY_MEASURE_DB=.../measure.sqlite OPENPLY_MEASURE_GAMES=20 \
  cargo run -p openply-cloud --example measure_archive
```

* 20 games, 1071 positions (start position plus one per ply).
* **277 positions (25.9%) were seeded** from the cloud; 207 were unique FENs.
* Hits are deep: the start position at depth 75, then 60, 55, 50 … and the last four or five hits
  of a game at depth 15–30. Nearly every hit is at or above the deepest pass (24), so those
  positions drop out of all three local passes.
* First run (empty cache): **223 requests, 239 s** of wall clock — about 12 s per game, which is
  the 1-request-per-second politeness rule, not the network.
* Second run on the same archive: **4 requests, 3.1 s**. Third run: **0 requests, 31 ms**. The
  cache means a position is asked about once, ever.

Local cost of the positions the cloud replaced (Stockfish 1.99.1
`stockfish-windows-x86-64-universal`, 2 threads, 128 MB hash, the app's ladder: depth 12/multiPV 2,
depth 18/multiPV 3, depth 24/multiPV 3, measured position by position with a warm hash table and
nothing else running):

| | depth 12 | depth 18 | depth 24 | total |
| --- | --- | --- | --- | --- |
| one cloud-seeded opening position (mean of the 9 of game 1, measured) | 0.07 s | 1.61 s | 7.83 s | **9.5 s** |

Those 9 positions of the first game would have cost **85.5 s** of engine time; the cloud looked the
same game up in **9.2 s** (10 requests, one of them a miss).

Across the 20 games, of the 277 seeded positions **240 were at depth ≥ 24** (they drop out of all
three passes), 32 at depth 18–23 (two passes saved), 5 at depth 12–17 (one pass). Applying the
per-position cost above:

* **≈2334 s (39 min) of local engine time replaced**, against **239 s** of lookups on a cold cache
  — about 10×, i.e. ~4.9 minutes saved per 20 games on this machine;
* warm cache: the same 20 games cost **3.1 s** of lookups (4 requests), so the saving is essentially
  the whole local cost.

Read honestly: the depth-24 pass is 7.8 of the 9.5 seconds, so the win is really "the deepest pass
never runs on opening positions Lichess already analysed". The per-position figures come from one
game's nine opening positions on a slow CPU (≈1.1 Mnodes/s with 2 threads); a faster machine shortens
both sides, but the lookup side cannot go below the one-per-second politeness rule. A cold cache also
holds the queue for up to `max_lookups` seconds (16 by default) before a game's first pass starts —
which is why the toggle is off by default and says "mainly speeds up openings".

## Live test

```text
OPENPLY_TEST_LICHESS=1 cargo test -p openply-cloud --test live -- --nocapture
```

Looks up the position after 1.e4 and asserts a deep hit, a PV and the mover's point of view.
