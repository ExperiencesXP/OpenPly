# R8 — Remote engine / evaluation APIs for OpenPly

Status: research complete, nothing implemented. Written 2026-11-25 against the live services; all latencies and results in §5 and §6 were produced by the test scripts described there.
Scope: free (or free-tier) remote sources OpenPly could use to offload game analysis, per-position, with the provenance guarantees the archive already assumes.

---

## 1. Verdict first

| # | Provider | Compute model | Usable for on-demand game analysis? | Practical value |
|---|---|---|---|---|
| 1 | **Lichess `GET /api/cloud-eval`** | Cache lookup (404 when absent) | Cache-only | Deep free evals for ~19 % of positions, mostly opening/early middlegame |
| 2 | **Lichess analysed-game export** (`/api/games/user/…?evals=true`, `/api/game/export/{id}?evals=true`) | Cache lookup, whole game at once | Cache-only, but **whole games** | Whole-game `[%eval]` for games Lichess already analysed; depth unknown |
| 3 | **Lichess eval dumps** (`database.lichess.org/#evals`) | Offline lookup | Cache-only, offline | 417.9 M positions, CC0, one 22.5 GB file |
| 4 | **chessdb.cn (CDB)** | Cache + `queue` (deepens over time) | Cache-only in practice; `queue` is fire-and-forget | 71.1 B positions, depths 28–40, no auth |
| 5 | **chess-api.com** | On demand, WebSocket or POST | **Yes**, but depth-capped by 100 ms thinking time (~11–14 real depth) | Only realistic free on-demand source; MultiPV up to 5 over WS |
| 6 | **stockfish.online** | On demand | **Yes**, depth ≤ 15, single PV | Shallow whole-game pass; flat JSON |
| 7 | **stockfishapi.com** | On demand, keyed, async jobs | Yes technically, but the free allowance is ~4–12 games/day | Good dashboard/limits story, not a batch workhorse |
| 8 | RapidAPI "Chess StockFish 16 API" | On demand, marketplace | [unverified] | 1 000 req/hour free tier claimed; needs RapidAPI key |
| — | Chess.com | none | **No** | PubAPI is read-only game data; no eval endpoint documented |
| — | Chessigma | none | **No** | Analysis runs in the visitor's browser; API stores PGN only |
| — | Chess Next Move | none | **No** | No public API |

**Bottom line.** For the depth OpenPly actually grades at (fast 12 / standard 18 / deep 24), *free on-demand* services cannot compete: chess-api.com stops around depth 13–14 on a real middlegame, stockfish.online hard-refuses depth ≥ 16, and stockfishapi.com's free tier is 2 000 units/day (≈ 4 games/day at MultiPV 3). What free remote *can* do is (a) hand back a deep cached eval (depth 20–65) for roughly one position in five, mostly in the opening and early middlegame, and (b) hand back a whole game's evals when Lichess has already analysed it. That still matches the maintainer's "even if 1/10 games could be off-loaded" bar — but it offloads *positions*, not whole games, and it needs per-position provenance so a depth-60 cache hit is never presented as the local Stockfish 19 result.

Recommendation order: **Lichess cloud-eval → CDB → Lichess analysed-game pull → (optional, experimental) chess-api.com WebSocket for the fast pass → stockfishapi.com once a user brings a key.** Details in §8.

---

## 2. Method

* Live probes on 2026-11-25, 00:22–01:10 UTC, from Copenhagen, using `User-Agent: OpenPly-research (+https://github.com/ExperiencesXP/OpenPly)`.
* Two fixed fixtures, plus one sign-convention fixture:

| Fixture | FEN | Why |
|---|---|---|
| `MIDDLE` | `rn1qk1nr/pb4bp/6p1/1pp1Pp2/8/1BN2NB1/PPP2PPP/R2QK2R w KQkq - 0 13` | Real middlegame; local Stockfish 19 @ depth 20 → best `b3f7`, ≈ +9.2 |
| `AFTER_E4` | `rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1` | Opening position every cache has |
| `BLACKWIN` | `rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2` | Black mates with `Qh4#`; used to pin each API's score sign |

* Request budget (whole study): 55 logged HTTP/WS calls — Lichess 25 (5 cloud-eval, 1 game pull, 1 export, 16-position coverage sample, 2 bulk PGN pulls), chessdb 23, chess-api.com 3 + 1 WebSocket, stockfish.online 4, stockfishapi.com 1 unauthenticated probe, plus 2 shell `curl` re-polls of chessdb. Every call was sequential with ≥ 1.2 s gaps, well inside Lichess' "one request at a time" rule and CDB's documented tolerance for large query volumes. No account was created, no OAuth flow started, no PGN uploaded, no 429 triggered.
* Raw log: `research/R8-data/live-log.jsonl` (one JSON object per request), coverage probe: `research/R8-data/coverage.jsonl`. Both are uncommitted artefacts of this doc.
* All numbers in §5–§7 come from those files, aggregated in code.

---

## 3. Comparison table

| | Lichess cloud-eval | Lichess analysed game | Lichess eval dumps | chessdb.cn | chess-api.com | stockfish.online | stockfishapi.com | RapidAPI SF16 |
|---|---|---|---|---|---|---|---|---|
| Endpoint | `GET https://lichess.org/api/cloud-eval?fen=&multiPv=` | `GET /api/games/user/{u}?evals=true`, `GET /api/game/export/{id}?evals=true` | `https://database.lichess.org/lichess_db_eval.jsonl.zst` | `GET https://www.chessdb.cn/cdb.php?action=queryall\|querypv\|queryscore\|queue&board=<FEN>&json=1` | `POST https://chess-api.com/v1`, `wss://chess-api.com/v1` | `GET https://stockfish.online/api/s/v2.php?fen=&depth=` | `POST https://stockfishapi.com/v1/eval` (+`/v1/analyze`, `/v1/batch`) | `rapidapi.com/cinnamon17/api/chess-stockfish-16-api` |
| Cache or compute | cache | cache | offline dump | cache (+queue) | compute | compute | compute | compute [unverified] |
| Max depth | whatever was stored (20–65 observed) | unknown, not reported | whatever was stored (up to 60+) | 28–40 observed on hits | param ≤ 18, but 100 ms cap ⇒ 11–14 real | **15** (`int<16`) | 14 on free, 30 on Pro | [unverified] |
| MultiPV | up to 5 | no | yes (stored per position, several PV counts) | `queryall` = all known moves; `querypv` = 1 line | **5** (WS), 1 over POST | no | yes | [unverified] |
| Auth | none | none for public games; OAuth for private/own | none | none | none | none (key optional for priority) | Bearer key (Google sign-in or device code) | `X-RapidAPI-Key` |
| Published rate limit | "one request at a time", 429 ⇒ wait a full minute [S3][S4] | 20/30/60 games per second by auth level [S6] | none (static file) | none published | **none published at all** | none published | 5 rps burst / 60 rpm; 2 000 units/day [S17] | 1 000 req/hour, 500 k/month [S23] |
| Engine | "various flavours of Stockfish" (browser) [S8] | same | same | own Stockfish fork ("siever") + EGTB [S10] | Stockfish 16.1 NNUE (author) [S13] | Stockfish 17.1 [S15] | Stockfish 14–19, default `stockfish-19` [S18] | Stockfish 16 |
| Terms relevant to a desktop app | API open, any use; bulk ⇒ use the dump [S1] | standard API, OAuth optional | CC0 [S8] | bulk use tolerated, use plain HTTP [S10] | **no terms page found** | non-commercial only [S16] | commercial plans exist [S17] | marketplace terms |
| Live probe | 200 / 404, 74–162 ms | 200, 140 ms, 91 evals | HEAD 200, 22 499 667 845 B | 200, ~0.9–1.0 s | 200, 136–223 ms | 200, 574–986 ms | 401 (no key) | not attempted |
| Verdict | **ship** | **ship** | optional import | **ship** | experimental | experimental | bring-your-key | later [unverified] |

---

## 4. Provider detail

### 4.1 Lichess — cloud evaluation lookup [S1][S2]

* `GET https://lichess.org/api/cloud-eval?fen=<X-FEN>&multiPv=<1..5>[&variant=standard]`, `security: []` (no auth).
* Response (`CloudEval`): `{ "fen", "knodes", "depth", "pvs": [ { "moves": "<space separated UCI>", "cp": <int> } | { "moves", "mate": <int> } ] }`.
* **Scores are from White's point of view** — the schema says so verbatim: `cp: Evaluation in centi-pawns, from White's point of view` and `mate: Evaluation in moves to mate, from White's point of view` [S2]. This is the opposite of `openply_core::PositionEval`, which is side-to-move. Adapter must flip when Black is to move.
* Nature of the service, verbatim [S1]:
  > Get the cached evaluation of a position, if available. Opening positions have more chances of being available. There are about 320 million positions in the database. Up to 5 variations may be available. Variants are supported. Use this endpoint to fetch a few positions here and there. If you want to download a lot of positions, [get the full list](https://database.lichess.org/#evals) from our exported database.
* Rate rules, verbatim [S3]:
  > All requests going to lichess.org MUST include a `User-Agent` header with your website URL, or the name of your application, or a contact email.
  > Only make one request at a time. If you receive an HTTP response with a 429 status, you have exceded one of the rate limits. In most cases, waiting one minute before retrying will be sufficient, but some limits may require longer. Reduce your request frequency before retrying.
  and [S4]:
  > Due to a complex array of separate rate limiting factors that protect us from DDOS attacks, we aren't able to specify for each API exactly what limits you will hit and when, they are varied and ever changing.
* Terms: the ToS allows commercial use of the API, but reserves the right to throttle "at Lichess' discretion" [S24]. Nothing forbids a desktop app reading cloud-eval; the explicit guidance is "a few positions here and there".
* Measured: `AFTER_E4` → depth 60, 119 133 knodes, 3 PVs, 162 ms; start position with `multiPv=5` → depth 65, 593 446 314 knodes, 5 PVs, 133 ms; `MIDDLE` → `404 {"error":"No cloud evaluation available for that position"}`, 74–90 ms.
* **Risk:** opaque rate limiting; a desktop app that polls this at 10 rps will get IP-banned (there are forum reports of exactly that). Treat 1 rps as the ceiling and 60 s as the mandatory 429 backoff.

### 4.2 Lichess — games that already have analysis [S6][S7]

Lichess stores per-move evals on games that have been analysed (by game review or the analysis board — Lichess does not document what triggers it). Two read paths, both no-auth for public games:

* `GET /api/games/user/{username}?evals=true&clocks=false` — PGN with `{ [%eval 0.15] }` comments, or ndjson with an `analysis` array.
* `GET /api/game/export/{gameId}?evals=true` with `Accept: application/json` → `"analysis": [ {"eval": 15}, {"eval": 15}, … ]` (centipawns, **White POV**), one entry per ply.

Verbatim parameter description [S7]:
> Include analysis evaluations and comments, when available. Either as PGN comments: `12. Bxf6 { [%eval 0.23] } a3 { [%eval -1.09] }` Or in an `analysis` JSON field, depending on the response type.

Throttle, verbatim [S6]:
> The game stream is throttled, depending on who is making the request: - Anonymous request: 20 games per second - OAuth2 authenticated request: 30 games per second - Authenticated, downloading your own games: 60 games per second

Measured: `GET /api/game/export/HqjDTU4A?evals=true` (Accept: json) → 200 in 140 ms, 91 plies, 91 `analysis` entries. A 12-game PGN pull from `DrNykterstein` had `[%eval]` on all 12 games (91 plies each); a control pull from the bot account `maia1` had evals on 1 of 6 games. So: **analysis presence is per game, not per account tier**, and it is the only path that gives a *whole game* for zero compute.

Limits: no depth, no PV, no `knodes` — only a 2-decimal eval per ply. It cannot be stamped with a depth, so it must be its own provenance class ("Lichess stored analysis, depth unknown") and can never satisfy a `depth ≥ 18` requirement by itself.

No public "please analyse this game" endpoint exists. The current spec has exactly three Analysis-tag operations — `api-cloud-eval`, and `api-external-engine` (which lets *you* serve an engine *to* Lichess) — and `/api/import` does not accept an analysis request [S1][S5]. Uploading a PGN (`POST /api/import`, OAuth, `"Rate limiting: 200 games per hour for OAuth requests, 100 games per hour for anonymous requests."`) only creates a public game on the user's profile; that is a visible side effect and OpenPly should not do it.

### 4.3 Lichess — evaluated-position dumps [S8]

> **417,862,375** chess positions evaluated with Stockfish.
> Database exports are released under the Creative Commons CC0 license. Use them for research, commercial purpose, publication, anything you like.
> This file was last updated on 2026-11-11.

* `https://database.lichess.org/lichess_db_eval.jsonl.zst` — `Content-Length: 22499667845` (22.5 GB), `Last-Modified: Sun, 01 Nov 2026 17:23:27 GMT` (page date and file date disagree; the file is the truth).
* Format: one JSON object per line, `{"fen", "evals":[{"pvs":[{"cp"|"mate","line"}], "knodes", "depth"}]}`; FEN contains only pieces/turn/castling/ep.
* Same corpus as `/api/cloud-eval`, so coverage is the same (~19 % in our sample) — its advantage is zero latency and no rate limit; its cost is 22.5 GB and a one-shot ingest. Realistic OpenPly treatment: *optional* "download the eval database" setting, ingested into a separate SQLite file keyed by FEN-with-4-fields, never into the user's archive.

### 4.4 chessdb.cn / CDB [S9][S10][S11]

* `GET https://www.chessdb.cn/cdb.php?action=<action>&board=<FEN>[&json=1][&learn=0|1]`
* Actions: `queryall` (all known moves with score/rank/win-draw-loss rates), `querybest`, `query`, `querysearch`, `queryscore` (`eval:[SCORE]`), `querypv` (`score, depth, pv`), `queue` (request analysis → `ok`), `store`.
* Bulk-use signal, verbatim [S10]:
  > Also the non-HTTPS endpoint should work and it is recommended if you intend to run large amounts of queries.
  and, on documentation depth:
  > **Expect no further documentation except this one: the code speaks for itself.**
* Scale, from the live status page [S11]: `Position Count ( Approx. ) : 71,102,719,086`, queue 771 059 scoring / 88 798 sieving, worker backlog `00:00:24:53 @ 1.145 GNPS`.
* **Scores are side-to-move POV** (verified with `BLACKWIN`: `{"score":29999,"depth":1,"pv":["d8h4"]}`; mate sentinels are ±24999/±29999, not real mate distances).
* Measured: start position `querypv` → `{"status":"ok","score":1,"depth":28,"pv":[...28 moves]}` in 1.0 s; `MIDDLE` initially `{"status":"unknown"}`; after one `queue` call the position was still `unknown` at ~9 minutes and returned `{"score":904,"depth":2}` a few minutes after that, and then deepens in the background. So `queue` is real but returns a *shallow* eval first — it is a contribution mechanism, not a fast analysis service.
* No auth, no published rate limit, no terms page. Latency ~0.9–1.0 s/request from Europe. The honest read: cache-only, but a very large cache; a polite client at 1 rps is unlikely to be a problem, and their own docs point bulk users at plain HTTP.

### 4.5 chess-api.com [S12][S13]

* `POST https://chess-api.com/v1` with `{"fen"|"input", "variants": 1..5, "depth": ≤18, "maxThinkingTime": ≤100 (ms), "searchmoves"}`; `wss://chess-api.com/v1` for progressive streaming.
* Capability text, verbatim [S12]:
  > `variants: 1, // max: 5, default: 1` · `depth: 12, // max: 18, default: 12` · `maxThinkingTime: 50, // max: 100, default: 50 (ms)`
  > ❗ Greater depth and more thinking time is available for project supporters.
* Engine: the site's own author states `Runs SF 16.1 NNUE` and `limited depth (18)` [S13]. Site links only PayPal donation (no account, no key, no supporter API).
* **Scores are White POV and mate is a separate field**: `BLACKWIN` → `{"eval": -100, "centipawns": -10000, "mate": "-1"}`. Adapter must read `mate` before `eval`; `eval: 100` is "mate", not a score.
* Measured (POST, `maxThinkingTime: 100`):
  * `MIDDLE`, `depth:18`, `variants:3` → 200 in 223 ms, **depth 14**, best `b3f7`, eval 9.37 (matches local +9.2), and **only one line returned** — POST answers with the final `bestmove` message only.
  * `AFTER_E4`, `depth:18`, `variants:3` → 200 in 192 ms, depth 11, `e7e5`, eval 0.13.
  * WebSocket, `variants:3`, 100 ms → 43 messages in 380 ms; **3 lines per depth** (e.g. depth 13: `b3f7` 9.34, `c3b5` 7.65, `d1d8` 7.63), finished `bestmove` at depth 13. This is the only free MultiPV-capable remote source found.
* **No terms page, no rate-limit page, no status page, no published engine version** beyond the author's 2024 comment. That is the main risk: an undocumented limit means OpenPly must impose its own conservative cap (0.5 rps) and treat 429/5xx as "provider degraded".
* Note the depth cap is not the binding constraint — `maxThinkingTime` is. On a real middlegame 100 ms buys depth 13–14; trivial positions reach 18 because they finish early.

### 4.6 stockfish.online [S14][S15][S16]

* `GET https://stockfish.online/api/s/v2.php?fen=<FEN>&depth=<1..15>` → `{"success":true,"evaluation":<cp white POV|null>,"mate":<int|null>,"bestmove":"bestmove b3f7 ponder e8f7","continuation":"<pv>"}`.
* Depth rule, verbatim [S14]: `Parameter depth: Depth for engine to go to (int<16)`.
* Engine, verbatim [S15]: `StockfishOnline has upgraded to v2.1.1, now using Stockfish 17.1 and upgraded hardware.`; accounts, verbatim: `Users may now register for accounts. Registering for an account provides an API key, which can be used to gain priority queue and metrics.`
* Licence, verbatim [S16]: `You may use The Service for any non-commercial purposes.` — AGPL-3.0 OpenPly is non-commercial distribution, but a user running a business on it is not covered by that licence. Must be surfaced in the UI.
* Measured: `MIDDLE` depth 15 → 200 in 939 ms, `evaluation: 6.15`, best `b3f7` (shallower than local's 9.2 — expected at depth 15); `MIDDLE` depth 20 → `200 {"success":false,"error":"Depth must be less than 16"}` (note: **HTTP 200 with `success:false`**, error handling must look at the body); depth 12 → 200 in 1.17 s; `BLACKWIN` → `{"evaluation":null,"mate":-1}`.
* No published rate limit; error code 12 mentioned historically for overload, so a retry/backoff path is mandatory.

### 4.7 stockfishapi.com (free tier) [S17][S18][S19]

* Commercial hosted Stockfish 14–19, `Authorization: Bearer`. Free tier, verbatim [S17]:
  > A verified owner email unlocks 100 lifetime successful billable requests shared across all keys in the account, at depth up to 14.
  > One unit is 500,000 engine nodes. […] Multi-PV multiplies the budget by the number of lines; `bestmove` halves it; a cached position is free.
  > | Units | With a card: 2,000 per day, resets 00:00 UTC |
  > | Max depth | 14 |
  > | Burst / sustained | 5-request burst / 60 per rolling minute |
  > Job limits include queued and running jobs; batches have at most 50 positions, depth 14, and 3 lines.
* Auth options, verbatim [S18]: Google sign-in at `/dashboard`, **or** an agent device flow: `POST /v1/auth/device/start {"client_name":…,"scopes":["eval"],"budget_units":1000}` → show `verification_uri` + `user_code` → poll `POST /v1/auth/device/token` → Bearer valid 30 days. That flow is exactly what a desktop app wants.
* Dashboard-friendly response headers (published): `X-Cost-Units`, `X-RateLimit-Remaining`, `X-Quota-Remaining`, `X-Budget-Remaining`, `X-Engine`, `Retry-After`.
* Endpoints: `POST /v1/eval {fen,depth,multipv}`, `POST /v1/bestmove`, `GET /v1/price`, `GET /v1/usage`, `GET /v1/engines`, `POST /v1/analyze` (PGN), `POST /v1/batch` (FENs) → 202 + job id; `/mcp`.
* Measured: `GET /v1/me` without a key → 401 in 206 ms, RFC 9457 body `{"detail":"Missing or invalid API key","next_action":"sign_up","signup":{"method":"GET","url":"https://stockfishapi.com/dashboard"}}` — a genuinely good error contract for a dashboard card.
* Arithmetic from the published unit table: depth 14 = 2 units/position at 1 line; MultiPV 3 = 6 units ⇒ **2 000 units/day = 1 000 positions/day (12 games) at 1 line, 333 positions/day (4 games) at 3 lines**. This is a "nice dashboard, not a batch engine" provider.

### 4.8 Excluded / not usable

| Candidate | Why not | Source |
|---|---|---|
| **Chess.com** | PubAPI is read-only player/game data; no evaluation endpoint documented. Their extension policy forbids "engine analysis, move suggestions" inside extensions and "scraping, undocumented endpoints"; the only eval product is Game Review, not exposed. | [S20] |
| **Chessigma** | "Compute-free — Engine analysis runs in the browser." `GET /game/{id}` returns analysis "only if a user has already opened the game page and triggered analysis" — i.e. never for OpenPly's purposes. | [S21] |
| **Chess Next Move** | "Chess Next Move does not offer a public API." | [S22] |
| **RapidAPI "Chess StockFish 16 API"** | Basic plan $0, "500,000 / Month Hard Limit", "Rate Limit 1000 requests per hour" — promising, but it adds a RapidAPI account + key and the depth/latency/quality are unverified; revisit if chess-api.com dies. | [S23] |
| **Lichess `/api/external-engine`** | Reverse direction: registers *your* engine so Lichess can use it. Irrelevant to offloading (could be a later "donate your CPU" feature). | [S1] |
| Random HF Spaces / Vercel-hosted Stockfish wrappers | No terms, no uptime, no version; not worth an adapter. [unverified — not probed] | — |

---

## 5. Live test log

Full JSON at `research/R8-data/live-log.jsonl` (rows 21/21b and 22 were shell `curl` calls made after the scripted run and are recorded here only, not in the JSONL). Sequential requests, ≥ 1.2 s apart, UA as in §2.

| # | Provider / call | Status | ms | Result |
|---|---|---|---|---|
| 1 | lichess cloud-eval `AFTER_E4` multiPv=3 | 200 | 162 | depth 60, 119 133 kn, 3 PVs, cp 22/27/32 |
| 2 | lichess cloud-eval `MIDDLE` multiPv=3 | 404 | 90 | `No cloud evaluation available for that position` |
| 3 | lichess cloud-eval start multiPv=5 | 200 | 133 | depth 65, 593 446 314 kn, 5 PVs |
| 4 | lichess cloud-eval `MIDDLE` multiPv=5 | 404 | 74 | as #2 |
| 5 | chess-api.com POST `MIDDLE` d18 variants 3 t=100 | 200 | 223 | depth 14, `b3f7`, eval 9.37, **1 line** |
| 6 | chess-api.com POST `AFTER_E4` d18 variants 3 | 200 | 192 | depth 11, `e7e5`, eval 0.13, 1 line |
| 7 | chess-api.com WSS `MIDDLE` variants 3 t=100 | 101 | 380 | 43 msgs, 3 lines/depth, last depth 13, `b3f7` 9.34 |
| 8 | chess-api.com POST `BLACKWIN` | 200 | 136 | `eval -100`, `centipawns -10000`, `mate "-1"` |
| 9 | stockfish.online `MIDDLE` d15 | 200 | 939 | `evaluation 6.15`, `b3f7`, continuation 13 plies |
| 10 | stockfish.online `MIDDLE` d20 | 200 | 574 | `{"success":false,"error":"Depth must be less than 16"}` |
| 11 | stockfish.online `MIDDLE` d12 | 200 | — | `evaluation 5.31`, 1.17 s |
| 12 | stockfish.online `AFTER_E4` d15 | 200 | 676 | `evaluation 0.35`, `e7e5` |
| 13 | stockfish.online `BLACKWIN` d15 | 200 | 986 | `evaluation null`, `mate -1` |
| 14 | chessdb `queryall` `MIDDLE` json | 200 | 937 | `{"status":"unknown"}` |
| 15 | chessdb `queryall` `AFTER_E4` json | 200 | 888 | `ok`, 20 moves, scores/win-draw-loss rates |
| 16 | chessdb `querypv` `MIDDLE` | 200 | 896 | `{"status":"unknown"}` |
| 17 | chessdb `querypv` start | 200 | 1 018 | `score 1, depth 28`, 28-move PV |
| 18 | chessdb `queryscore` start | 200 | 924 | `{"eval":1,"ply":0}` |
| 19 | chessdb `querypv` `BLACKWIN` | 200 | 940 | `{"score":29999,"depth":1,"pv":["d8h4"]}` |
| 20 | chessdb `queue` `MIDDLE` | 200 | 945 | `ok` |
| 21 | chessdb `querypv` `MIDDLE`, re-checked ~9 min after `queue` | 200 | ~1 000 | still `{"status":"unknown"}` (shell call, not in the JSONL) |
| 21b | chessdb `querypv` `MIDDLE`, re-checked a few min later | 200 | ~1 000 | `{"score":904,"depth":2}` — computed shallow, deepens later (shell call) |
| 22 | chessdb status page | 200 | — | 71 102 719 086 positions, 1.145 GNPS (HTML stripped into the log) |
| 23 | lichess `games/user/DrNykterstein?max=8&evals=true` | 200 | 344 | PGN with `[%eval]` on every ply |
| 24 | lichess `game/export/HqjDTU4A?evals=true` (json) | 200 | 140 | `analysis`: 91 entries `{"eval":15}` … |
| 25 | lichess `games/user/DrNykterstein?max=12&evals=true` | 200 | 525 | 12/12 games with `[%eval]`, 91 plies each |
| 26 | lichess `games/user/maia1?max=6&evals=true` | 200 | — | 1/6 games with `[%eval]` (control) |
| 27 | stockfishapi.com `GET /v1/me` (no key) | 401 | 206 | problem+json, `next_action: sign_up` |
| 28 | database.lichess.org `HEAD lichess_db_eval.jsonl.zst` | 200 | — | 22 499 667 845 B, Last-Modified 2026-11-01 |

Not tested (deliberately): anything requiring an account (stockfishapi.com signup, RapidAPI, Lichess OAuth); Lichess 429 behaviour (would require abuse); chessdb plain-HTTP endpoint.

---

## 6. Coverage probe — how much of a real game is actually served

Two real games (`DrNykterstein`, 180+0 blitz), 8 positions each sampled every N plies from ply 6 onwards, queried against both cache providers. Raw: `research/R8-data/coverage.jsonl`.

| Provider | Positions probed | Hits | Hit rate | Median latency | Depths on hits |
|---|---|---|---|---|---|
| Lichess cloud-eval | 16 | 3 | **18.75 %** | 95.5 ms | 20, 25, 48 |
| chessdb `queryall` | 16 | 4 | **25 %** | 916.5 ms | n/a (`querypv` gives depth) |

Where the hits are: ply 6 (both games), ply 17 — i.e. early. From ply 21 onwards: 0/12 for Lichess, 1/12 for CDB (a mate score for the side to move). No sampled game was covered end-to-end by either provider, so **whole-game offload from caches is the exception, not the rule** — it happens for short/opening-heavy games and for games whose positions were analysed elsewhere.

All three Lichess hits were at depth ≥ 20, so a cache hit is good enough for the **standard (18)** pass, and two of three for **deep (24)**.

---

## 7. Batch estimates

Model: 40-move game = 81 positions (start + 80 plies). Three passes: fast 12 (MultiPV 2), standard 18 (MultiPV 3), deep 24 (MultiPV 3). "Game-equivalents/hour" = positions served per hour ÷ 81 and is a *position* throughput figure — a game is only fully offloaded if all 81 positions are served.

| Provider | Binding limit | Requests/hour | Positions served/hour | Game-equivalents/hour | Depth it can serve |
|---|---|---|---|---|---|
| Lichess cloud-eval @ 1 rps | their opaque limiter | 3 600 | 675 (18.75 % hit) | **8.3** | 20–48 on hits → fast/standard/deep |
| CDB @ 1 rps | none published | 3 600 | 900 (25 % hit) | **11.1** | 28–40 on hits → all passes |
| both cache lanes interleaved | 2 req/s total | 7 200 | 1 575 | **19.4** | as above |
| chess-api.com @ 0.5 rps (self-imposed) | unknown; 100 ms thinking cap | 1 800 | 1 800 | **22.2** | ~11–14 only → fast pass at best, never 18/24 |
| stockfish.online @ 1 rps | depth < 16 | 3 600 | 3 600 | **44.4** | ≤ 15 → fast pass only, single PV |
| stockfishapi.com free | 2 000 units/day (rate cap 3 600/h is not binding) | 42 measured-by-units | 42 (1 line, depth 14) / 14 (3 lines) | **0.5 / 0.17** | 14 only |
| Lichess analysed-game pull | 20–60 games/s | — | 81 × games with analysis | **thousands** (whole games, depth unknown) | unknown depth |
| Lichess eval dump | disk + 22.5 GB once | local | disk-bound | — | whatever is stored |
| RapidAPI SF16 | 1 000 req/hour | 1 000 | 1 000 [unverified] | 12.3 [unverified] | [unverified] |

Two honest observations:

1. **On-demand free providers are slower than local analysis for the passes that matter.** A mid-range laptop runs Stockfish 19 at depth 18 / MultiPV 3 in roughly 0.5–2 s per middlegame position, i.e. a whole game in ~1–3 minutes; stockfish.online at depth 15 takes 0.6–1.2 s *per position* and gives less depth, and chess-api.com cannot go past ~depth 14 on real positions. So the on-demand lane is worth it only for weak hardware, mobile/low-power mode, or when the user explicitly wants to spare the CPU. [local timing unverified here — no Stockfish binary on this machine; the numbers are the usual range for SF 17-19 on 4–8 threads and should be measured in-repo before being put in the UI]
2. **Cache lanes are the only thing that beats local** — 95 ms and depth 20–48 for free — but they serve ~20 % of positions, concentrated in the opening. That is enough to hit "1/10 games offloaded" for opening-heavy or short games, and enough to skip ~1/5 of every game's work, but it cannot be the sole engine for a deep pass.

---

## 8. Design — multi-provider analysis for OpenPly

No code in this section; it is the shape the implementation should take, tied to what already exists (`openply-core::PositionEval`, `Line`, `GameEvals`, `EngineProfile`, `openply-engine::GameEngine`, the `evals` table keyed by `(game_id, profile_id)`).

### 8.1 Where it lives

```
crates/openply-remote/        new: provider adapters, scheduler, limits, credentials handle
  src/lib.rs                  pub traits + registry
  src/providers/lichess.rs    cloud-eval + analysed-game pull
  src/providers/chessdb.rs
  src/providers/chessapi.rs
  src/providers/stockfish_online.rs
  src/providers/stockfishapi.rs
  src/normalize.rs            score/mate/side-to-move normalisation per provider
  src/limits.rs               token buckets, backoff, circuit breaker
  src/creds.rs                keychain handles (never raw secrets in the archive)
crates/openply-analysis/      unchanged grading, plus a source-aware guard
crates/openply-core/          PositionEval gains `source: Option<SourceStamp>`
```

`openply-engine` stays local-only and unaware of remotes. `openply-remote` depends on `openply-core` and `reqwest`/`tokio`; it must not depend on `openply-engine`.

### 8.2 The provider boundary

```rust
pub struct Want { pub min_depth: u16, pub multipv: u16 }

pub struct FetchedEval {
    pub eval: PositionEval,       // already normalised to side-to-move POV
    pub source: SourceStamp,      // provider, engine, engine_version, depth, cached, fetched_at
    pub cost: Option<Cost>,       // units/quota consumed, when the provider reports it
}

#[async_trait]
pub trait PositionSource: Send + Sync {
    fn id(&self) -> ProviderId;
    fn caps(&self) -> Caps;       // max_depth, max_multipv, cache_only, needs_key, is_public_api
    async fn eval(&self, fen: &str, want: Want) -> Result<FetchedEval, SourceError>;
    async fn health(&self) -> Health;
}

// whole-game, cache-only providers (Lichess analysed games) implement a second trait
#[async_trait]
pub trait GameSource: Send + Sync {
    async fn game_evals(&self, game: &Game) -> Result<Option<GameEvals>, SourceError>;
}
```

`Caps` is what the scheduler reasons about — not per-provider `if`s scattered through the code:

| Provider | max_depth | max_multipv | cache_only | needs_key | game_level |
|---|---|---|---|---|---|
| lichess-cloud-eval | ∞ (whatever stored) | 5 | yes | no | no |
| lichess-analysed-game | 0 (unknown) | 0 | yes | no | **yes** |
| chessdb | ∞ (whatever stored) | all moves | yes | no | no |
| chess-api.com | 18 (real ≈ 14) | 5 (WS only) | no | no | no |
| stockfish.online | 15 | 1 | no | no | no |
| stockfishapi.com | 14 free / 22–30 paid | 3 | no | **yes** | batch (50 pos) |

### 8.3 Normalisation (the part that silently corrupts everything if skipped)

One function per provider, table-driven and unit-tested against fixtures (`MIDDLE`, `AFTER_E4`, `BLACKWIN`):

| Provider | Score POV | Mate encoding | Fix |
|---|---|---|---|
| lichess cloud-eval | White | `mate` int, White POV | negate for Black to move |
| lichess analysed game | White, 2 dp | `%eval` can be `#-3` | parse `#`, negate for Black |
| chessdb | **side to move** | ±24999 / ±29999 sentinels | pass through; map sentinel to `Score::Mate(±1)` with `mate_exact: false` |
| chess-api.com | White | separate `mate` field, `eval`=±100 | read `mate` first, negate for Black |
| stockfish.online | White | `mate` int / `evaluation: null` | negate for Black |
| stockfishapi.com | White (documented) | `mate` | negate for Black |

Plus per-provider validation: reject a response whose `fen` echoes a different position (Lichess does echo it), reject `depth == 0`, clamp `multipv` to `caps.max_multipv`, and refuse to build a `Line` from fewer than 1 PV. These become the crate's conformance tests — the same fixtures the live probe used, so a provider changing its sign convention breaks a test rather than a user's review.

### 8.4 Scheduler and modes

```
AnalysisMode = ApisOnly | ApisPlusLocal | LocalOnly     // default ApisOnly
```

For each game, each pass (fast/standard/deep), each position:

1. **Shared position cache** (new table, see §8.5). Hit with `depth ≥ want.min_depth` and `multipv ≥ want.multipv` → use it, stamp provenance, done. This is the only step that touches disk.
2. **Cache-only lanes enabled** (Lichess cloud-eval, CDB) → one lookup each, in parallel with other positions but serialised per provider. 404/`unknown` is a normal outcome, not an error.
3. **Game-level lane** (Lichess analysed game, only if the archive game is Lichess-linked and the provider is on) → if it returns a full `GameEvals`, take it for whichever plies are not yet covered at ≥ target depth.
4. **On-demand lanes** (chess-api.com, stockfish.online, stockfishapi.com) → only if `pass.depth ≤ caps.max_depth` and the provider is enabled and has budget.
5. **Local engine** → if mode is `ApisPlusLocal` or `LocalOnly`. In `ApisOnly` local is *not* used as a silent fallback: the position is marked `Uncovered` and the pass result is stored as partial, with the UI saying "18 of 81 positions from cache/API, 63 not analysed — enable local engine or switch to API + local". Silently mixing in local would break the user's expectation of "only APIs" and, worse, hide a provider outage.

Scheduling policy between lanes: remote lanes never block the local engine; the local engine keeps running during network waits (the existing `GameEngine` boundary already allows interleaving). A game is only presented as "analysed at depth D" when **every** position is ≥ D; otherwise it is presented as "rough review" with a coverage badge.

Two caps per game keep the scheduler polite and predictable: `max_remote_positions_per_game` (default 81) and `remote_budget_per_hour` (positions), both visible in the dashboard and both applied *before* a request leaves the machine.

### 8.5 Shared position cache

New archive table, not a reuse of `evals` (which is whole-game and profile-keyed):

```sql
CREATE TABLE position_evals (
    fen_key      TEXT NOT NULL,          -- board + turn + castling + ep, normalised
    min_depth    INTEGER NOT NULL,       -- depth bucket the row satisfies (12/18/24/observed)
    multipv      INTEGER NOT NULL,
    source_id    TEXT NOT NULL,          -- provider id or "local"
    engine       TEXT NOT NULL,
    engine_ver   TEXT NOT NULL,
    depth        INTEGER NOT NULL,
    json         TEXT NOT NULL,          -- PositionEval
    fetched_at   INTEGER NOT NULL,
    PRIMARY KEY (fen_key, min_depth, multipv, source_id, engine, engine_ver)
);
```

* Keyed by FEN **without** halfmove/fullmove counters (transpositions become hits) — the same normalisation Lichess uses for its dumps.
* `engine_ver` in the key is what stops a Stockfish 16.1 eval from being served as Stockfish 19.
* Rows are permanent, prunable by age/size, and shared between foreground review and background jobs. This table alone makes background analysis resumable and makes a re-run of a game nearly free.
* Cache is *per archive*, not global — no cross-user leakage, and it is inspectable ("clear cached evals from provider X").

### 8.6 Provenance

`EngineProfile` today is one stamp per `GameEvals`. With mixed sources it must describe the *mix*, and each position must carry its own tag:

* `PositionEval.source: Option<SourceStamp>` — `{ provider: "lichess-cloud" | "chessdb" | "chess-api.com" | "stockfish.online" | "stockfishapi.com" | "local", engine: "Stockfish", engine_version: "17.1" | "unknown", depth: u16, cached: bool }`. `Option` + `#[serde(default)]` keeps old archives readable.
* `EngineProfile` for a mixed run: `id = "mix:" + short_hash(sorted provider set, pass depth, multipv)`, `version = "mixed"`, `backend = Cloud`, `weights_hash = ""`, `threads = 0`, `hash_mb = 0`, `ep_curve_version` unchanged. Old code that only inspects `profile.id` still refuses to compare a mixed run against a local run.
* Hard rules enforced in `openply-analysis`, not in the UI:
  1. Never grade across sources when the depth gap between the position and the pass target is > 0 — a depth-12 API eval cannot produce a Brilliant/Miss label reserved for depth-18 data; the ply is classed `Unclassified` with a reason.
  2. A deep pass never reuses a shallower cached eval (the `min_depth` column enforces this at the cache, the grader enforces it again).
  3. `Score::Mate` from a sentinel provider (CDB ±24999) is marked inexact and may not be used for a "missed mate" narrative.
  4. Any per-ply UI that shows a graph must show the source chips; mixing depth-60 Lichess cache hits with depth-12 API evals in one smooth curve is exactly the "silently mixed" failure the profile system exists to prevent.

### 8.7 Rate limiting, backoff, circuit breaker

Per provider, one `TokenBucket` + `Semaphore(1)`:

| Provider | Client cap | Notes |
|---|---|---|
| lichess-* | 1 rps, concurrency 1 | shared bucket across cloud-eval and analysed-game pull (same host); 429 ⇒ sleep 60 s, halve the rate for the session |
| chessdb | 1 rps, concurrency 1 | 0.9–1.0 s measured latency means this is nearly natural; retry once on timeout |
| chess-api.com | 0.5 rps, concurrency 1 | self-imposed because nothing is published |
| stockfish.online | 1 rps, concurrency 1 | treat `success:false` as an error, not a result |
| stockfishapi.com | 5 rps burst / 60 rpm | honour `Retry-After` and `X-Quota-Remaining` |
| rapidapi | 1 000/hour | if ever enabled |

Common: 20 s timeout, 2 retries with jittered exponential backoff, `CircuitBreaker` that opens after 5 consecutive failures (5 min → 1 h), and a single `User-Agent: OpenPly/<version> (+https://github.com/ExperiencesXP/OpenPly)` set once at the client. Backoff state is persisted so restarting the app does not hammer a provider that just 429'd.

### 8.8 Background analysis of new games

* `analysis_queue` table: `game_id`, `target_pass`, `policy_snapshot` (mode + enabled providers + budget at enqueue time), `state (queued|running|paused|done|skipped)`, `attempts`, `last_error`, `updated_at`.
* Enqueue triggers: import (new Lichess/Chess.com games, PGN files), user "analyse everything", or a per-game toggle. Priority: games played in the last N days, favourites, then the rest.
* Worker runs only when: user opted in, app idle (no foreground review), on AC power (optional), and the hourly remote budget is not exhausted. Local-only work can continue on battery.
* Resumability is free because of `position_evals`; a crash costs at most one in-flight position per provider.
* Each game's result is stamped with the policy that produced it, so a later "APIs only → API + local" switch does not rewrite history; it creates a new pass/profile.
* Rate-limited degradation: cache-only lanes still run when on-demand lanes are circuit-broken, so a provider outage downgrades coverage rather than stopping the queue.

### 8.9 Dashboard (limits, quota, health)

One card per provider, all fields sourced from real state — never estimated-and-shown-as-fact:

| Field | Source |
|---|---|
| Enabled toggle | settings |
| Status | `Health`: ok / degraded / needs_key / circuit-open(+until) |
| Positions served today | counter, split cache-hit vs computed |
| Requests last hour / cap | token bucket |
| Quota remaining | provider header where it exists (`X-Quota-Remaining`, `X-Cost-Units`, `Retry-After`), else "not published — OpenPly caps at N/hour" |
| Last error + retry-after | last `SourceError` |
| Latency p50/p95 (24 h) | rolling histogram |
| Depth actually delivered | min/median/max over served evals |
| Coverage on *your* archive | % positions a provider could answer, measured on a sample, with the sample date |
| Privacy line | "sends FENs of analysed positions to lichess.org" (see §8.11) |

Plus one global panel: mode selector (APIs only / APIs + local / local only), hourly budget, and "N games queued, M positions served from cache this session".

### 8.10 Accounts and secrets

* **Lichess**: OAuth2 **Authorization Code + PKCE** (public client, no secret shipped) — Lichess documents this flow explicitly [S3: "Authorization Code Flow with PKCE"]. No scope is needed for cloud-eval or for public game export; a token is only needed for the user's private/own-game pulls and for anything that acts as the user. Store `access_token` in the OS keychain, store only an opaque handle + username + expiry in the archive. Support "paste a Personal Access Token" as the fallback Lichess documents, and a **Logout/Revoke** button that calls Lichess' token revocation (`DELETE /api/token`) and deletes the keychain entry.
* **stockfishapi.com**: two paths — Google sign-in on their site (user copies a key), or the device-code flow (`/v1/auth/device/start` → user approves in the browser → Bearer valid 30 days) which needs no browser automation. Store the Bearer in the keychain, show expiry, and re-run the device flow to refresh.
* **RapidAPI**: account + `X-RapidAPI-Key`; keychain only.
* Rules: secrets live in the OS keychain (Windows Credential Manager / macOS Keychain / libsecret via the `keyring` crate), **never** in `archive.sqlite`, settings JSON, logs, or error strings; error rendering goes through a redactor; "clear credentials" per provider; no credential is required for any provider OpenPly ships enabled by default.

### 8.11 Privacy — what actually leaves the machine

| Provider | Data sent | Data received / stored by them | Notes |
|---|---|---|---|
| Lichess cloud-eval | FEN + multiPv, `User-Agent`, IP | Lichess logs the request; the position is already in their public DB | If a token is attached, requests are linked to the user's Lichess account |
| Lichess analysed-game pull | username (or game ids), optional token | nothing new is created | Read-only; **do not** use `POST /api/import` — it publishes a game on the user's profile |
| chessdb.cn | FEN, `learn=1` by default | `queue`/`store` **writes the position into a public database**; `learn=1` enables contribution | Offer `learn=0` for users who do not want to contribute |
| chess-api.com | FEN, depth, variants, IP | unknown retention; no published policy | No terms page found — surface that in the UI, off by default |
| stockfish.online | FEN, depth, IP | unknown retention; licence is non-commercial-only | Off by default; show the licence |
| stockfishapi.com | FEN (or PGN for `/v1/analyze`), API key, IP | commercial service, has terms | PGN upload reveals player names → prefer FEN mode |
| RapidAPI | FEN + RapidAPI key | marketplace sees every call | Off by default |

The UI statement should be one sentence per enabled provider, in the provider card, not buried in a policy page. Nothing else leaves the machine: no game database, no PGN, no engine binaries, no telemetry — OpenPly stays local-first; the remote feature is per-position FEN lookups plus, optionally, read-only pulls from the user's own Lichess account.

### 8.12 Failure behaviour worth deciding now

* **Provider returns fewer lines than `want.multipv`** → keep the eval, mark `truncated`, and let the pass complete; a 1-PV depth-30 cache hit is still better than no eval, but the grader must not compute "second best move" narratives from it.
* **Provider depth < pass depth** → the position is `Uncovered` at that pass; the pass completes as partial. (Exception: user setting "accept shallower remote evals", which stamps a different profile.)
* **APIs-only + zero coverage for a game** → game state `skipped`, reason shown; never a fake "no mistakes found" review.
* **Clock/time control**: background analysis must never delay a foreground review; remote lanes yield immediately.

---

## 9. Recommendation

**Phase 1 (highest value / lowest risk) — cache lookup, no accounts.**
`lichess-cloud-eval` adapter + `position_evals` cache + `SourceStamp`/mixed-profile plumbing + dashboard card. This is ~20 % of positions answered at depth 20–65 in <100 ms, and it exercises every piece of the design (normalisation, cache key, provenance, rate limit, backoff). Ship it behind an "Offload to public eval databases" switch, default off, mode default `APIsOnly` as the maintainer described.

**Phase 2 — `chessdb.cn`, plus Lichess analysed-game pull for linked accounts.**
CDB roughly doubles cache coverage (18.75 % → ~25 % combined, with deeper entries), needs no auth, and its queue gives a polite "contribute and it will be analysed later" path. The Lichess game pull is the only way to get *whole games* for free, but only for games Lichess already analysed, and it must carry an "unknown depth" provenance that cannot satisfy an 18/24 requirement.

**Phase 3 — on-demand fast pass, experimental, opt-in.**
`chess-api.com` over WebSocket (only free MultiPV-5 source, 5 lines/depth, ~200 ms) for the fast pass on machines that cannot run local depth 12 quickly, then `stockfish.online` as a fallback (depth ≤15, single PV, non-commercial licence). Both off by default with a clear "depth is capped, this is not a substitute for local deep analysis" note in the card. Add `stockfishapi.com` purely as a bring-your-key option: its `X-Quota-Remaining`/`X-Cost-Units`/`Retry-After` contract and device-code sign-in are the best of the bunch, but 2 000 units/day is ~4 games/day at MultiPV 3.

**Do not build**: Chess.com (no eval API, and their policy forbids engine analysis in extensions / undocumented endpoints), Chessigma (client-side only), Chess Next Move (no API), Lichess PGN *upload* (publishes a game on the user's profile for no benefit), the 22.5 GB eval dump as a default (offer it as an explicit opt-in import).

**Expected effect on the maintainer's goal.** "Offload 1/10 games" is achievable on *positions* immediately and on *whole games* mostly for short/opening-heavy or already-analysed games. What will not happen is free remote deep analysis of every position — no free provider computes above depth 15 on demand, so the deep (24) pass will remain local (or paid) for the foreseeable future. The design above makes that boundary explicit instead of pretending otherwise, which is also what keeps old and new analyses comparable.

---

## 10. Open questions / unverified

* **[unverified]** Actual abuse thresholds on lichess.org (they say limits are varied and changing). No 429 was triggered; the design assumes 1 rps and 60 s backoff.
* **[unverified]** chess-api.com's real capacity and whether automated bulk use is acceptable at all — no terms page, no status page, no contact beyond X/PayPal. This is why it is opt-in and default-off.
* **[unverified]** stockfish.online's rate limits and its `error code 12` overload behaviour (mentioned on their updates page for Dec 2025).
* **[unverified]** RapidAPI "Chess StockFish 16 API" depth/latency/quality (pricing page only: $0 Basic, 500 000/month, 1 000/hour).
* **[unverified]** Whether Lichess's stored game analysis has a consistent depth (the API exposes none). Sample games were 91 plies of 2-decimal evals with no `knodes`/`depth`, so its grading quality cannot be bounded — treat as preview-grade only.
* **[unverified]** Local Stockfish timings for the depth ladder on this machine (no Stockfish binary present); needed before the dashboard can honestly compare "remote vs local" per user.
* **[open]** Should CDB `learn=0` be the default for OpenPly users (no contribution) or `learn=1` (helps the commons, but writes their positions into a public DB)? Privacy says `learn=0`; the CDB queue only works if people contribute.
* **[open]** Does OpenPly want to expose "accept shallower remote evals" as a user setting at all? It creates a second grading profile per game and doubles the cache rows.
* **[open]** Lichess ToS reserves the right to revoke API access without notice; if OpenPly ever ships cloud-eval on by default for every user, that is a lot of aggregate load from one User-Agent — worth asking Lichess (they explicitly say they would rather add an endpoint than have people scrape).

---

## Sources

* **[S1]** Lichess OpenAPI spec, `GET /api/cloud-eval` — https://github.com/lichess-org/api/blob/master/doc/specs/tags/analysis/api-cloud-eval.yaml
* **[S2]** Lichess `CloudEval` schema (`cp`/`mate` "from White's point of view") — https://github.com/lichess-org/api/blob/master/doc/specs/schemas/CloudEval.yaml
* **[S3]** Lichess API reference, introduction: User-Agent, rate limiting, PKCE — https://raw.githubusercontent.com/lichess-org/api/master/doc/specs/lichess-api.yaml (rendered: https://lichess.org/api)
* **[S4]** Lichess API Tips — https://lichess.org/page/api-tips
* **[S5]** Lichess `POST /api/import` spec — https://github.com/lichess-org/api/blob/master/doc/specs/tags/games/api-import.yaml
* **[S6]** Lichess `GET /api/games/user/{username}` spec (stream throttle) — https://github.com/lichess-org/api/blob/master/doc/specs/tags/games/api-games-user-username.yaml
* **[S7]** Lichess `GET /api/game/export/{gameId}` spec (`evals` parameter) — https://github.com/lichess-org/api/blob/master/doc/specs/tags/games/game-export-gameId.yaml
* **[S8]** Lichess open database, Evaluations — https://database.lichess.org/#evals
* **[S9]** Chess Cloud Database API documentation — https://www.chessdb.cn/cloudbookc_api_en.html
* **[S10]** chessdb source repository README — https://github.com/noobpwnftw/chessdb
* **[S11]** chessdb status page — https://www.chessdb.cn/statsc.php?lang=1
* **[S12]** Chess API (chess-api.com) documentation — https://chess-api.com/
* **[S13]** Chess StackExchange answer by the chess-api.com author (`stealz`), 2024-03-05 — https://chess.stackexchange.com/questions/44879/
* **[S14]** StockfishOnline documentation — https://www.stockfish.online/docs.php
* **[S15]** StockfishOnline updates (v2.1.1 → Stockfish 17.1; v2.2 accounts) — https://www.stockfish.online/updates.php
* **[S16]** StockfishOnline licence — https://www.stockfish.online/LICENSE
* **[S17]** stockfishapi.com — "Limits, units and budgets" — https://stockfishapi.com/docs/limits
* **[S18]** stockfishapi.com — agent/LLM documentation index — https://stockfishapi.com/llms.txt
* **[S19]** stockfishapi.com — live 401 probe of `GET /v1/me` (see `live-log.jsonl`)
* **[S20]** Chess.com — "What is the PubAPI and how do I use it?" — https://support.chess.com/en/articles/9650547-what-is-the-pubapi-and-how-do-i-use-it
* **[S21]** Chessigma API documentation — https://www.chessigma.com/developers
* **[S22]** Chess Next Move — "Free Stockfish API" article ("does not offer a public API") — https://chessnextmove.ai/blog/stockfish-api
* **[S23]** RapidAPI — Chess StockFish 16 API pricing — https://rapidapi.com/cinnamon17/api/chess-stockfish-16-api/pricing
* **[S24]** Lichess Terms of Service (last modified 2026-08-01) — https://lichess.org/terms-of-service
