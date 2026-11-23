# R4 — Time controls and time-management analysis (chess.com, Lichess, Chessigma, analytics tools)

Sources checked: 29. Date: 2026-11-23.

Scope: how each platform *classifies* a time control, how each *exports* a clock, what each *shows* about time use, what the literature says about time pressure, and whether OpenSkak's `src/analytics/` time stack is right.

---

## Findings

### 1. Time-control categories

#### 1.1 chess.com

chess.com has no published classification code, but two help articles give the formula and the boundaries.

> "The system assumes an average game-length of 40 moves to estimate the total length of time available to each player; the result is what determines which rating is affected by a given time control:
> A time control of 2 |12 therefore results in a Rapid (not Bullet or Blitz) game like so:
> 2 minutes + (12 seconds x 40 moves = 480 seconds) = 10 minutes" [2]

> "Bullet rating - For games under 3 minutes.
> Blitz rating - For games over 3 minutes but under 10 minutes.
> Rapid rating - For games 10 minutes and longer." [2]

| Family | Rule (estimated = initial minutes + 40 × increment seconds) | Evidence |
|---|---|---|
| Bullet | estimated < 180 s | "Bullet rating - For games under 3 minutes." [2]; "we define bullet games as those where each player gets less than three minutes total time in a 40-move game" [3] |
| Blitz | 180 ≤ estimated < 600 s | "Blitz time controls give each player between three and 10 minutes total time in a 40-move game." [3] |
| Rapid | estimated ≥ 600 s | "Rapid games include all live games where players have more than 10 minutes to think in a 40-move game." [3]; "Rapid rating - For games ... 10 minutes and longer" [2] |
| Daily | per-move days, no total clock | "Daily chess time controls are per move, meaning there is no base time for the whole game here, you simply get a certain number of days for each and every move. This is equivalent to an all-increment time control." [3] |

Edge cases worth encoding exactly: the two articles disagree in wording at the boundary — [3] says blitz is "between three and 10", [2] says blitz is "over 3 ... but under 10" and rapid is "10 minutes and longer". The consistent reading of [2] (which is the rating-system article and states the formula) is **3:00 exactly → Blitz, ≤ 10:00 → Blitz, 10:00 exactly → Rapid**. [3]'s "more than 10 minutes" for rapid would put 10+0 in blitz, contradicting [2]'s worked example table ("10 | 0 → 10 minutes → Rapid"). Trust [2].

Worked examples published by chess.com [2]: `5|0` = 5 min Blitz; `10|0` = 10 min Rapid; `2|12` = 10 min Rapid; `3|0` = 3 min Blitz; `4|4` = 6.5 min Blitz; `15|10` = 22 min Rapid; `1|5` = 4.5 min Blitz; `1` minute = Bullet.

Daily detail that matters for a clock model: "In Daily Chess, a game is not considered started until four moves have been made." [4] — the first three moves are throwaway and should not enter any time metric.

#### 1.2 Lichess

Official, and stated twice — in the FAQ and in code.

> "Lichess time controls are based on estimated game duration = (clock initial time in seconds) + 40 × (clock increment).
> For instance, the estimated duration of a 5+3 game is 5 × 60 + 40 × 3 = 420 seconds.
> - ≤ 29s = UltraBullet
> - ≤ 179s = Bullet
> - ≤ 479s = Blitz
> - ≤ 1499s = Rapid
> - ≥ 1500s = Classical" [5]

The rule in code is `scalachess`, not `lila` proper:

```scala
def estimateTotalSeconds: Int = limitSeconds + 40 * incrementSeconds
```
— `core/src/main/scala/Clock.scala` [7]

and the buckets are declared as inclusive ranges, with a correspondence bucket that lila itself does not need to compute from a clock:

```scala
case object UltraBullet extends Speed(..., 0 to 29, "UltraBullet", "Insanely fast games: less than 30 seconds")
case object Bullet      extends Speed(..., 30 to 179, "Bullet", "Very fast games: less than 3 minutes")
case object Blitz       extends Speed(..., 180 to 479, "Blitz", "Fast games: 3 to 8 minutes")
case object Rapid       extends Speed(..., 480 to 1499, "Rapid", "Rapid games: 8 to 25 minutes")
case object Classical   extends Speed(..., 1500 to 21599, "Classical", "Classical games: 25 minutes and more")
case object Correspondence extends Speed(..., 21600 to Int.MaxValue, "Correspondence", "Correspondence games: one or several days per move")
def byTime(seconds: Int): Speed = all.find(_.range.contains(seconds)) | Correspondence
```
— `core/src/main/scala/Speed.scala` [6]

Two things to copy from this source: the ranges are **inclusive integers on estimated seconds** (so 179.9 s rounds into bullet only if you floor first), and the fallback is `Correspondence` for anything above 21599 s, not `Classical`.

Lichess's own think-time reconstruction — the exact rule any OpenPly importer must match — is in `lila`:

> "`BaseGame.moveTimes` derives the time spent per move from the `clocks` the server already sends, using lila's rule: previous same-colour clock plus increment minus current clock, with each side's first move at zero." [12]

The lila implementation carries two subtleties that a naive port loses (`modules/game/src/main/Game.scala` [8]):

```scala
val pairs = clocks.iterator.zip(clocks.iterator.drop(1))
// We need to determine if this color's last clock had inc applied.
// if finished and history.size == playedTurns then game was ended
// by a players move, such as with mate or autodraw. In this case,
// the last move of the game, and the only one without inc, is the
// last entry of the clock history for !turnColor.
val noLastInc = g.finished && (g.playedPlies >= clocksRecorded) == (color != g.turnColor)
```

So: (a) the series is **per colour**, and (b) the **last** recorded clock of a game may not have had the increment applied — lila detects this rather than assuming. Any formula that assumes "increment always applied" produces a phantom `+inc` on the final move, and any formula that tracks a single pointer across both colours produces garbage on every other ply (see §4.3).

#### 1.3 FIDE

FIDE defines only two speed categories in the Laws, and uses **60 × increment**, not 40. There is no "bullet" category and no numeric "classical" definition.

> "A.1 A 'Rapid chess' game is one where either all the moves must be completed in a fixed time of more than 10 minutes but less than 60 minutes for each player; or the time allotted plus 60 times any increment is of more than 10 minutes but less than 60 minutes for each player." [9]

> "B.1 A 'blitz' game is one where all the moves must be completed in a fixed time of 10 minutes or less for each player; or the allotted time plus 60 times any increment is 10 minutes or less for each player." [9]

Consequences for a product that must label controls honestly: `30+0` is **Classical on Lichess** (30×60 + 0 = 1800 ≥ 1500) and **Rapid under FIDE** (30 min is "more than 10 but less than 60"). The 40-vs-60 multiplier, not the base time, causes most cross-platform label disagreements. [10] states the same contrast: "Lichess measures a control as the base time plus 40 times the increment. FIDE uses the base time plus 60 times the increment, per player. That is why 30+0 is classical on lichess and rapid under FIDE rules." — treat [10] as corroboration only; the primary is [9].

#### 1.4 Increment vs delay

Three mechanisms exist and they are not interchangeable, so a clock model that stores only `increment` is lossy:

| Mechanism | Behaviour | Written as | Effect on stored clock |
|---|---|---|---|
| Fischer increment | fixed seconds added after every move; clock can exceed the starting time | `3+2`, `90+30` | clock rises when the move was faster than the increment |
| Simple delay (US delay) | clock does not start for N seconds each move; unused delay is lost | `G/90;d5` | clock never rises; first N seconds of a move cost nothing |
| Bronstein delay | after the move you get back what you used, up to N | `G/90;b5` | display counts down from the start of the move; clock never rises |

Verbatim: "Increment is added after the move and can take your time above where it started. Delay only protects the first seconds of each move from being counted. Unused delay is lost, so your time never grows." [10]

Neither chess.com nor Lichess offers delay in practice (no source found either way in this lane — `[unverified]`), but OTB PGNs and FIDE-adjacent events do, and `G/90;d5` is unparseable by every current OpenSkak code path (§4.3). Chessigma's own clock tool supports all three [10], which is a reasonable bar for "we handle real time controls".

#### 1.5 How each platform exports the clock in PGN

| | Comment form | Precision | `TimeControl` header | Evidence |
|---|---|---|---|---|
| Lichess | `{[%clk 0:15:23]}` | whole seconds in the export (internal storage is finer) | `initial+increment`, e.g. `180+2` | "PGN exports of all games and study chapters now include the clock states, using the same `{[%clk 0:15:23]}` format." [11] |
| chess.com (live) | `{[%clk 0:09:58.4]}` — decimals appear | tenths observed | `seconds` or `seconds+increment` `[partly unverified]` — no live export sample captured in this lane | API field shape `"time_control": "600"` (Lodol docs, quoting chess.com's PubAPI) |
| chess.com (daily) | `{[%clk 0:00:06.4]}` — remaining time on that move | tenths | `1/86400` (moves/seconds) | real chess.com daily PGN: `[TimeControl "1/86400"] ... 1. d4 { [%clk 0:00:00.3] } 1... d5 { [%clk 0:00:02.5] }` [26] |
| generic / OTB | `{[%clk 1:59:30]}` | seconds | `40/7200:1800`, `G/90;d5`, `-` | PGN period form is `moves/seconds`; the two-stage and delay forms are not covered by any parser in OpenSkak (§4.3) |

Two structural facts that break naive parsers:

1. **`%clk` is recorded after the move and after that move's increment.** The convention is stated plainly by a clock-audit tool built for this exact problem: "each annotation is after its move and that move's increment, including the first captured move. elapsed = previous same-side clock + increment - current clock" [29] `[community]`. That is the same convention OpenSkak already documents at `src/core/clock.ts:108-112`, and the same one lila implements [8].
2. **The first move of a colour has no predecessor clock**, so its think time is only derivable from the *control's* initial time, not from the PGN. And the *last* move's clock may or may not include the increment — lila computes that from game length rather than assuming (see §1.2 quote of `Game.scala` [8]). On a game decided by a flag or mate this is exactly the move you care about most.

Also visible in the daily export [26]: the `%clk` values for a daily game are *per-move* remainders (0:00:00.3, 2:02:16.8, 33:55.8), not a running total. Any "clock curve" over a daily game is meaningless; correspondence must be excluded from clock analytics, not scaled into them.

### 2. Time-management analysis features

#### 2.1 Per-tool inventory

| Tool | What exists | What it is | Evidence |
|---|---|---|---|
| **chess.com Game Review** | "Show Time Spent On Move — Show or hide how much time was spent on each move during timed games." A per-move number, toggleable. No clock graph in the review. | per-move annotation | [14] |
| **chess.com Analysis (old)** | Time-per-move *graph* used to exist below the board and was removed | removed feature | community report: "Couple of years ago, after a game, the analysis screen showed several graphs below the board: time spent per move, game phase ... I can't find them anymore." [16] `[community]` |
| **chess.com Insights** | Officially documented sections: Games (overview, results, shapes, phases), Openings, Tactics, Moves, Calendar, Geography. **No time-management section.** | aggregate stats | The complete section list in [15] contains no time metric; the only clock-adjacent item is "the percentage of games you've won by timeout ... as well as the percentage of games you've lost by those methods." [15] |
| **Lichess analysis** | Move-times chart (own tab on mobile, underboard on web) + clock state per move | chart + per-move | see §3 |
| **Chessigma (Supercoach)** | player report in six chapters: "Overview, Blunders, **Clock**, Tactics, Conversion, Openings" | paid report chapter | App Store listing text [17] |
| **Aimchess** | six scored aspects incl. "Time management — Do you properly manage your clock to maintain a high level of play throughout the game?"; headline stat is opponent-relative: "you're behind on the clock for 78% of your moves" | scored comparative metric | [18] |
| **ChessDojo** | "Time Management Rating — We are now able to give your time management a mathematical rating and say whether you play too fast or too slow", plotted against an "ideal time usage" line; icons "hare" (too fast) and "tortoise" (too slow) | rating + reference curve | "Both players stayed close to the ideal time usage (green line) and therefore earned high time management ratings." [19] |
| **Ironwood Chess** | three timing tabs: Time per move (bars, colour-coded), Clock burn-down (with "dashed even-pace budget"), Time spent vs. move quality quadrant | full timing workspace | [21] |
| **DaisyChess** | "Games with clock times show the time spent on every move, a clock graph, a per-player summary, and a badge on mistakes made in time trouble." | badge + graph | [22] |

Three distinctions that matter more than the feature list:

- **Per-move number vs clock curve vs curve-with-reference.** chess.com does #1 only. Lichess does #1 and the raw curve. ChessDojo and Ironwood add a *reference line* (ideal/even pace) — without it the curve is decoration, because "is 4 minutes at move 20 good?" depends entirely on the control.
- **Absolute vs opponent-relative.** Aimchess's headline number is relative to the opponent ("behind on the clock for 78% of your moves") [18]. That is a different metric from "you spent 40 s here", and it is the one that maps onto the coaching worry ("my opponent gets to play rapid at the end of every game" — a user quoting exactly that Aimchess stat [18]).
- **Per-game vs longitudinal.** Only Thomas/ChessDojo/Aimchess aggregate across games; chess.com's Insights has no time dimension at all [15].

#### 2.2 Metric vocabulary that already exists in the wild (reuse the names)

chess.com published a bullet time-analysis piece with a named metric set [27] — these are good names to adopt because users have seen them:

| Metric | Definition as published | Source quote |
|---|---|---|
| Average think time | mean seconds per move | "Hikaru's average think time—his average time spent per move—was 0.80 seconds" [27] |
| Clock lead by move 20 | average seconds ahead on the clock when the middlegame begins | "each player's average clock lead by move 20 ... Hikaru is, on average, up by a crushing 4.5 seconds" [27] |
| Scramble strength | performance-rating delta in games that reach a scramble | "This is how much better, in terms of performance rating, a player scores in games that reach scramble" [27] |
| Premove rate | share of moves premoved, overall and in scrambles | "25.23% overall and a huge 57.68% in time scrambles" [27] |
| Scramble move rate | seconds per move inside a scramble | "one of the lowest average scramble move rates of 0.32 sec/move" [27] |

OpenSkak computes none of the last three (§4.2), which is a parity gap against chess.com's own published analysis, not just against third parties.

#### 2.3 What the literature establishes

**(a) Less time → more and bigger blunders, measured on the same players.** The strongest single citation:

> "Grandmasters made 5.02 blunders per 1,000 moves in classical games and 6.85 blunders per 1,000 moves in rapid games (an increase of 36.5%)." — 23 GMs, 1,188 games, blunder = ≥1.5 pawns worse than the engine's choice, excluding errors that did not change the outcome (Chabris & Hearst 2003, *Cognitive Science* 27:637–648) [23]

Also from the same paper: "the average magnitude of a blunder was 2.66, 3.15, and 3.08 pawn-units for the classical, rapid, and blindfold conditions" [23]. Two design implications: (i) a time-pressure blunder-rate metric has a published effect size to benchmark against (~+36% for a step down in control, on elite players), and (ii) **magnitude** moves with frequency, so a product should track EP lost under pressure, not just blunder count.

**(b) "Long think, wrong think" is a confound, not a finding.** The correlation between think time and error is *positive* in raw data because hard positions attract both time and mistakes:

> "the longer someone spent, then the worse their move was, but also ... the more complicated the position was at the same time ... they just happen to spend more time at these moments because they realize they don't know what to do" — Dojo Talks ep. 204 [20] `[community, transcript]`

This is the argument for score-the-allocation, not the outcome:

> "all I do is I try to assess like, do I think this was a key moment where I should have spent time? ... I score myself based on that before even knowing if it was a wrong thing" — David Pruess, same episode [20]

Any product metric of the form "think time vs EP loss" must therefore compare against a **position-criticality expectation**, or it will tell every improving player that they think too long on hard moves.

**(c) The coaching heuristics that a "time trouble" detector should agree with.**

| Heuristic | Rule | Source |
|---|---|---|
| 15-second rule | "you should only spend 15 seconds or more on a particular move when you believe that a critical position has been reached" | [24] |
| 10% rule | invest "up to 10% of your initial time allocation (roughly 60 seconds in a 10+0 rapid game, around 30 seconds in a 5+0 blitz game, and about 20 seconds in a 3+0 blitz game)" on critical moments | [25] `[community]` |
| 10-minute cap | "if you're thinking over more than 10 minutes ... you must force yourself to move at 10 minutes" | [20] |
| Time trouble as data | write the clocks down and treat the curve as a forensic record — "The slow bleed begins long before any critical moment" | [25], [28] |

Note the 10% rule gives a per-move *budget* that differs from the 40-move average: for 3+0 it says 20 s is a justified long think, while a 40-move even split is 4.5 s/move. Both are needed: the even split is the burn rate, the 10% is the per-move ceiling.

**(d) The missing definition.** No source in this lane gives a formal, citable definition of "time trouble". The operational definitions in use are all thresholds — ChessDojo's hare/tortoise classification [19], Ironwood's 60-second reference line [21], chess.com's "scramble" as a named game state [27] — so OpenPly should publish its own threshold table with these as prior art rather than claim a standard.

### 3. Per-move time UI: where the number actually appears

| Platform | Surface | Presentation | Evidence |
|---|---|---|---|
| chess.com Game Review | move list | plain per-move seconds, toggleable ("Show Time Spent On Move") | [14] |
| chess.com Analysis (legacy) | below-board chart panel | time-per-move graph, removed | [16] |
| Lichess web, analysis | underboard chart | "`MoveTimesChart` mirrors white above and black below the axis, with the same log scale ..., the remaining clock of each player overlaid, the division lines and a ply cursor." | [12] |
| Lichess web, analysis | move list | clock state per move: "the game analysis page now displays the clock states for each move of the game ... Now you can tell if a move was played in time pressure." | [11] |
| Lichess web, analysis | chart scaling | log scale so sub-second and 20-minute thinks share an axis: "The chart is now scaled with a ln2 function which is roughly linear for fast time controls and evens out for longer moves." | [11] |
| Lichess mobile | own "Move times" tab | same chart; "Tapping or dragging seeks the board to that ply; the selected move and its time are shown above the chart, and the total game duration below it." | [12], [13] |
| Lichess mobile | tab visibility rule | "The tab is only added when the game is an archived game with clocks, so it stays hidden for correspondence, unclocked games and PGN imports." | [12] |
| Chessigma | player report chapter | "Clock" chapter (contents not public) | [17] |
| ChessDojo | game graph | time-usage curve + ideal line + hare/tortoise icon | [19] |
| Ironwood Chess | Moves tab, Time column | "time spent on each move in the Time column. Hover a time to see available clock details." | [21] |
| Ironwood Chess | dedicated tab | clock burn-down with even-pace budget, 60 s reference line, and a time-vs-quality scatter split at 20 s / 80 CPL | [21] |
| DaisyChess | review | clock graph + "a badge on mistakes made in time trouble" | [22] |

Two conventions worth copying verbatim from Ironwood because they are the honesty rules any serious implementation needs:

> "Missing data is left unavailable rather than invented." [21]

> "Actual clocks include increments and can rise when a player spends less than the increment." [21]

And the label rule from Lichess mobile — hide the whole surface when clocks are absent [12] — is better than showing an empty chart.

**Image references** (do not download): Lichess 2017 blog embeds the move-times chart and the per-move clock list (`https://lichess.org/@/lichess/blog/a-better-game-clock-history/WOEVrjAA`) [11]; ChessDojo digest embeds the "ideal time usage" curve with the green reference line (`https://www.chessdojo.club/blog/dojo-digest/vol-21`) [19]; Ironwood gallery shows the three timing tabs as screenshots (`https://ironwoodchess.com/gallery/`) [21].

---

### 4. OpenSkak evaluation (`src/analytics/` + `src/core/`)

### 4.1 What it already computes

| Capability | Where | State |
|---|---|---|
| Control parser: `initial`, `initial+inc`, `moves/seconds` | `src/core/clock.ts:37-66` | works for the three happy forms |
| Family classifier on `initial + 40×inc` | `src/core/clock.ts:14-29` | close to both sites but matches neither exactly (600 s vs Lichess's 480 s blitz/rapid cut; 1800 s vs chess.com's 600 s rapid line) — §4.3 item 11 |
| Budget `(initial + 40×inc)/40` in ms | `src/analytics/clock.ts:40-50` | correct per design §9 |
| Per-ply clock timeline, think, per-colour pointer | `src/analytics/clock.ts:102-146` | the good implementation |
| Pressure states + onset ply | `src/analytics/clock.ts:16-24, 73-95, 148-178` | structurally sound, parametrically broken (§4.3) |
| EP-by-clock buckets (<5/5–15/15–30/30–60/>60 s) | `src/analytics/buckets.ts:15-34, 53-88` | correct, lower-inclusive |
| Excess EP with pluggable expectation | `src/analytics/excess.ts:96-113, 119-155, 170-212` | the hook exists; the default is zero |
| Phase inference from FEN material | `src/analytics/excess.ts:27-64` | reasonable, boundaries marked ASSUMED |
| Think-time/criticality quadrant | `src/analytics/quadrants.ts:23-106` | present, degenerate without a fitted table |
| Allocation quality (Spearman gap vs think) | `src/analytics/criticality.ts:23-30, 91-141` | present, direction contradicts its own doc |
| Premove proxies (credit/risk/habitual/forced) | `src/analytics/premove.ts:37-48, 59-131` | present, thresholds hardcoded |
| Flag economics (eval at flag) | `src/analytics/flag.ts:63-134` | present, no denominator |

That is a genuinely good skeleton — better than chess.com's public feature set in structure (bucketed EP, expectation-adjusted excess, allocation correlation). The problems are in the wiring, not the concept.

### 4.2 Missing compared with the researched tools

1. **No clock curve.** `buildClockTimeline` returns per-ply samples, but nothing produces a chart-ready series: no opponent delta, no normalisation by starting time, no even-pace/reference line. Every comparator that shows a curve overlays both clocks and, in the better ones, a reference line on top (Lichess [11], Ironwood [21], ChessDojo [19]).
2. **No reference budget line.** ChessDojo's whole product is a rating against an "ideal time usage" line [19]; Ironwood draws an "even-pace budget" that "spreads the starting clock to retain 60 seconds at move 40" [21]. OpenSkak has a per-move budget but no *trajectory* budget.
3. **No opponent-relative metrics** — clock lead at move 20 [27], "behind on the clock for N% of your moves" [18], time-gap curve. All of these are trivially computable from the existing timeline and none exist.
4. **No scramble strength** [27] — the performance delta in games that reach a scramble. Requires a performance-rating-per-game estimate, which the archive can supply.
5. **No premove rate** as a percentage [27]; the module counts credit/risk events but exports no rate, and nothing consumes the design's live premove telemetry (`design.md` §10) — there is no ingest path in `src/analytics/`.
6. **No book-time waste** (`design.md:172`) despite the archive being described as the source; nothing in `src/analytics/` reads prior games.
7. **No recovery-after-pressure** metric (`design.md:173`) and no post-blunder recovery credit (`design.md` §10 "Recovery credit").
8. **No peer benchmark by rating** (`design.md:173`).
9. **No per-game summary object.** Each module returns its own report; nothing assembles the three numbers the design promises in the review card (`design.md:176-177`: pressure onset, EP loss under 10 s, book time wasted).
10. **No display formatting.** No function turns `thinkMs`/`budgetMs` into the "delta next to the clock" the design asks for (`design.md:178`).
11. **No delay support** and no two-stage control support (§4.3 items 7, 8) — narrower than Chessigma's own free clock tool [10].
12. **No exclusion of daily/correspondence** from clock analytics; the daily case is silently given a 36-minute budget (§4.3 item 6).

### 4.3 Wrong or fragile

1. **Black's think times are computed against White's clock — a systematic, game-wide error.** `src/core/pgn.ts:228-232` passes the full alternating series (`game.moves.map((move) => move.clkMs)`) into `deriveThinkTimes`, whose single `previous` pointer (`src/core/clock.ts:126-142`) therefore holds the *opponent's* last reading on every other ply. For Black's move after White thought 20 s, `previous` is 20 s lower than it should be, so Black's think time is biased downward by White's think time and clamps to 0. Downstream this is not cosmetic: `record.thinkMs` **wins over** the correct timeline value at `src/analytics/criticality.ts:68`, `src/analytics/premove.ts:102` and `src/analytics/quadrants.ts:77` (`record.thinkMs ?? thinkByPly.get(record.ply)`). Net effect: Black reads as a habitual premover and a time-waster/speedster depending on White's pace, in every imported game. This is the single highest-severity defect in the stack.
2. **`scramble` is unreachable for every no-increment control.** `scrambleThresholdMs` is `min(10 × increment, 15 s)` with a default floor of 0 (`src/analytics/clock.ts:64-71`), and `scrambleFloorMs: 0` (`src/analytics/clock.ts:20`). For 1+0, 3+0, 5+0 — the bulk of chess.com — the threshold is 0, so only `forced` (<2 s, `src/analytics/clock.ts:82`) ever fires. Since the default `onsetStates` is `["scramble","forced"]` (`src/analytics/clock.ts:23`), **pressure onset is essentially only reported at the flag** for the dominant population. The code comment acknowledges the literal-formula problem but resolves it by preserving it.
3. **The "low" band swallows everything between the scramble and 8 budgets.** In 3+0, budget = 4.5 s, so `comfortable` is >90 s, `moderate` is >36 s, and **2 s–36 s is "low"** (`src/analytics/clock.ts:88-94`). A player with 30 s in a 3+0 game — which every coaching source treats as time trouble [21][25] — is labelled merely "low", identical to being at 4 s. The bands are defined only relative to a 40-move average and never in absolute seconds, so they cannot express the 60-second reference line anyone actually coaches with.
4. **`excess` collapses to raw EP loss, and the quadrant then binarises noise.** `ZERO_EXPECTATION` (`src/analytics/excess.ts:15`) is the default, so `excessFor` returns `record.epLoss - 0` (`src/analytics/excess.ts:111-112`) unless a fitted table is injected. With `highExcessEp: 0.05` (`src/analytics/quadrants.ts:14-16`), "costly" means "lost more than 5 % of a pawn", which is true of most non-best moves — so `WASTED` and `RUSHED` are dominated by ordinary inexactness, not by time misallocation. The design's load-bearing claim ("a bullet scramble blunder scores ~zero excess", `design.md:156-158`) is false as shipped.
5. **Criticality is documented backwards relative to what it computes.** The doc comment says "A small gap means several moves are close, i.e. the position is sharp and deserves thought" (`src/analytics/criticality.ts:19-22`), but `multipvGap` returns `best - second` (`:23-30`) and `criticalGapCp` is the **75th percentile** of that gap (`:104`), i.e. high gap = "only one move works" = critical. The implementation is the defensible one and the comment is wrong, but anyone implementing the detector set from the comment will invert every "underspent"/"overspent" list, and `allocationOffenders` (`:154-157`) is undocumented enough to hide the inversion.
6. **Daily games get a fabricated 36-minute budget.** `parseTimeControl("1/86400")` yields `initial = 86400` s (`src/core/clock.ts:50-57`), and `budgetFor` then computes `(86,400,000 + 0)/40 = 2,160,000 ms` (`src/analytics/clock.ts:48`), i.e. 36 min per move. A per-move clock is then compared against a per-game average: every daily ply looks comfortable or moderate, and the daily `%clk` series (which is a per-move remainder, [26]) is plotted as though it were a running total. Correspondence needs exclusion, not scaling — Lichess mobile simply hides the whole surface for it [12].
7. **`G/90;d5` and two-stage controls are silently dropped.** `parseTimeControl` accepts only `int`, `int+int` and `int/int` (`src/core/clock.ts:43-63`); anything else returns `null`, and the caller substitutes `{initial: 0, increment: 0, family: "classical"}` (`src/core/pgn.ts:92, 176`). With `initialMs = 0`, `budgetMs = 0`, and `thinkRatio` forced to 0 (`src/analytics/quadrants.ts:83-85`: `budgetMs > 0 ? thinkMs / budgetMs : 0`), **every move of such a game is classified as `efficient`/`rushed` with ratio 0** — a confident wrong answer instead of "unknown". Delay (`d5`) is not modelled at all, so its think times are off by up to the delay on every move.
8. **The first-move increment is a default-true assumption with no platform evidence.** `firstMoveIncrement = options.firstMoveIncrement ?? true` (`src/analytics/clock.ts:103-104, 127`) and `computeThinkMs` in the parser has no such switch at all (`src/core/clock.ts:113-119`), so the parser and the analytics layer can disagree on move 1 by one increment. lila explicitly computes whether the *last* clock had the increment (`Game.scala`, quoted in §1.2 [8]) precisely because this is not uniform. Two separate assumptions (first move, last move) are needed and neither is sourced.
9. **Premove detection rests on thresholds the design itself calls invisible.** `thinkMsMax: 1000` with `habitualClockMs: 60_000` (`src/analytics/premove.ts:14-17`) sits under a comment admitting "Premoves are not in the PGN and cost about 0.1s online, so only zero-think runs are detectable at whole-second granularity" (`:50-58`). On Lichess exports (whole seconds, [11]) a 0.9 s real think and a 0.1 s premove are the same number. The `credit` branch additionally requires `record.epLoss <= 0.05` (`:111`), so a correctly premoved recapture that the engine dislikes is filed as `risk` — the two detectors overlap on the same population rather than partitioning it.
10. **`pointsLeftOnTable` is an unnormalised sum.** `src/analytics/flag.ts:117-120` adds expected points over flagged games with no denominator and no per-game perspective parameter beyond a single `perspective` option (`:68`), so the number grows with archive size and cannot be compared between users or periods. `meanExpectedAtFlag` exists alongside it and is the comparable statistic.
11. **One classifier is used for two sites that classify differently, and no provenance is stored.** `classifyTimeFamily` cuts at 180/600/1800 s on `initial + 40×inc` (`src/core/clock.ts:18-28`) — Lichess's pattern, but with 600→rapid where Lichess's real cut is 480 [`Speed.scala` [6]]. chess.com would call `30+0` rapid; this code calls it classical; Lichess calls it classical. Whichever line you pick, the record stores only `family`, never the platform's own label or the source, so a mislabel cannot be corrected later without re-importing the archive. Store `site_speed` alongside `family` (§A.1) and never re-derive a label the API already states.
12. **Buckets ignore the control.** `<5 s`, `5–15 s`, `>60 s` (`src/analytics/buckets.ts:15-21`) are absolute seconds across bullet and classical. In a 45+45 game almost no ply falls in `<5 s`, so the bucket chart is empty rather than "not applicable"; in 1+0 the `>60 s` bucket is unreachable. Compare Ironwood, which uses the same absolute bands but states them as review prompts, not findings [21].

---

## Implications for OpenPly / OpenSkak

### A. Time-control model (core, before any UI)

1. **Store the control as a record, not a triple.** `{initial_s, increment_s, delay_s, delay_kind: fischer|simple|bronstein|none, periods: [(moves, seconds)], site_speed: bullet|blitz|rapid|classical|daily|correspondence|null, source: api|pgn|inferred, confidence: exact|parsed|default}`. When the platform's API states the class (`time_class` on chess.com's PubAPI, `speed`/`perf` on Lichess's), **store it and never re-derive it** — the 40-vs-60 disagreement (§1.3) means inference is wrong on a large minority of OTB-ish controls.
2. **Two classifiers, selected by origin.** chess.com bands on `initial + 40×inc` with 3/10-minute cuts [2]; Lichess on `initial + 40×inc` with 30/180/480/1500/21600 cuts [5][6]; FIDE labels on `initial + 60×inc` with 10/60-minute cuts [9]. Show the platform label as primary and the FIDE label as a secondary annotation where they differ ("Rapid here; Classical on Lichess").
3. **Per-ply clock record:** `clock_after, clock_before, think, increment_applied: bool, precision: 0.1s|1s, source: pgn_clk|live|none`. Two flags: `first_move_increment_assumed`, `last_move_increment_uncertain` (mirroring lila's `noLastInc` [8]).
4. **Fix the derivation once, in one place:** per-colour pointer; `think = clock_before_same_colour + inc − clock_after`, clamped at 0; first move uses the control's initial time; last move's increment resolved by the finished/ply-count rule from `Game.scala`. Delete the stored-`thinkMs`-wins precedence — the timeline must be the only authority.
5. **Pressure model in absolute seconds with a control-aware floor**, e.g. `scramble = clock ≤ max(10 s, min(10×inc, 15 s))`, `forced = clock ≤ 3 s`, `low = clock ≤ 60 s`, then the budget-relative bands above that. This makes 3+0 have a real scramble band (10 s) and keeps the 60 s coaching reference [21] visible.
6. **Add an even-pace reference trajectory**: linear spend from `initial` to a 60 s cushion at move 40, increment included (Ironwood's model [21]), and store `spend_ratio = actual_remaining / reference_remaining` per ply. This is the single number that makes a clock curve readable.
7. **Exclude daily/correspondence from clock analytics by construction** (flag on the record, not a filter in each consumer) — `%clk` there is a per-move remainder [26], and Lichess hides the surface entirely [12].
8. **Publish the threshold table with prior art attached** (§2.3d): each threshold carries its source and its date. There is no standard definition of "time trouble"; owning a documented one is cheaper than defending an undocumented one.

### B. Review UI placement (portrait and landscape)

OpenPly's contract (design `§17`) is board column + review panel with `Review | Moves | Summary` tabs, coach explanation first, no card pushing the explanation below the fold. The time layer has to obey that, so it is **one strip, one column, one tab, one card** — never a second graph stack.

| # | Element | Landscape (wide) | Portrait (narrow) |
|---|---|---|---|
| 1 | **Clock strip** — W/B remaining time on the eval graph's move axis, same smoothing, pressure bands as a background tint, flag marker at the end | 56 px strip directly beneath the eval rail/graph, spanning the board column; cursor shared with the board | collapses to a 28 px sparkline directly under the board; a chevron expands it into a full-height "Clock" sheet over the board column |
| 2 | **Per-move delta in the move list** — `12s −4s` (think, and delta vs budget), coloured by sign, not by grade | third column in the `Moves` tab, after SAN and eval | inline badge after the SAN, no column (rows stay single-line and tappable) |
| 3 | **Per-move before→after clock** — the raw `%clk` pair | hover tooltip on the delta cell | long-press on the badge |
| 4 | **Scramble/flag onset marker on the eval graph** | tick + label at the onset ply on the shared axis | tick only; label lives in the Summary tab |
| 5 | **Time card** (max three numbers: pressure onset ply, EP lost under 10 s, time wasted on trivial moves) | `Summary` tab, first row above accuracy counts | `Summary` tab, same position; scrolls with the tab, never pinned over the coach |
| 6 | **Rushed/waited badges on the board** — a small clock glyph on plies classified `rushed` with a comfortable clock | on-board glyph, toggled from review settings (parity with chess.com's "Show Move Classification On Board" [14]) | off by default (board is small); available via the same setting |
| 7 | **Coach line for time** — one sentence, deterministic, links to the ply | in the `Review` tab coach block, after the move explanation | same block, same order |
| 8 | **Worst-offenders list** (high criticality, low time spent) | `Moves` tab, a collapsed section below the list, sortable by time | a sub-screen of the `Moves` tab |
| 9 | **"No clock data" state** | strip absent, card shows the reason ("no clock comments in this PGN") | same — never a zeroed chart [21] |

Rules for the strip: it is **not** a new tab (Lichess needed a tab because it has no board-adjacent graph; OpenPly already has one — attaching the strip to it is the cheaper parity move, and Ironwood does the same under its eval graph [21]); it never appears in the first viewport of portrait as anything larger than the sparkline; and the coach comment never sits at the bottom of the screen (brief constraint), so the time card lives in `Summary`, not under the board.

### C. Stats page ("Time")

10. **Per-game curve**: both clocks + reference trajectory + pressure bands + flag, one screenshot-able chart.
11. **Pressure-onset distribution by control**, with `n` per control and the control labelled on the platform's own scale.
12. **EP-by-clock buckets** with `n`, mean, and a confidence interval per bucket; buckets with `n < 30` shown as "not enough games" rather than as a bar.
13. **Excess EP table** — requires the fitted expectation per `(family, increment, pressure, phase, rating)`; until the fit exists, label the column **"raw EP loss under pressure"** and say so. Do not ship the quadrant before this (see §4.3 item 4).
14. **Allocation quality** — Spearman(ρ) between position criticality and think time, per control, over time; report it as "does your time follow difficulty", with the confound from §2.3b stated in the tooltip.
15. **Opponent-relative block** — clock lead at move 20 [27], share of moves behind on the clock [18], average time gap at move 30.
16. **Flag economics** — mean EP at flag, share of flags where the user was better, `meanExpectedAtFlag` (not the unnormalised sum), with `n`.
17. **Scramble strength** — performance delta in scramble games [27]; needs a per-game performance estimate, so sequence it after the accuracy/EP pipeline is trustworthy.
18. **Premove risk** (opt-in telemetry only) — premove rate overall and in scrambles [27], plus "one premove changed the result" events.
19. **Book-time waste** — seconds spent on positions the user has played ≥ 20 times, from the archive.
20. **Every stat carries `n`, the engine profile stamp (design `§6`), and the control mix** — a time stat that mixes 1+0 and 15+10 is not a stat.

### D. Sequencing

21. Fix the per-colour derivation and the pressure bands first (§A.4, §A.5) — every downstream number is wrong until then, and both are small, testable changes with synthetic PGNs (a 1+0 game with known clocks, a 3+2 game with a known last-move increment question, a `G/90;d5` OTB game, a `1/86400` daily game).
22. Ship the strip + per-move delta + three-number card before the Time page: it is the parity/differentiator, and it needs no fitted expectation model.
23. Ship the expectation fit before the quadrant, or ship the quadrant as "raw EP under pressure" with a different name. Never ship a `RUSHED` label produced by a zero expectation.

---

## Gaps and uncertainties

- **chess.com's live PGN `TimeControl` and `%clk` precision**: I verified the daily form (`1/86400`, `%clk` with tenths) from a real exported PGN [26] and the API field as `"600"`, but found no official page stating the live PGN header format or the tenths rule. Marked `[partly unverified]` in §1.5. Worth one direct export check before building the parser.
- **First-move increment on each platform**: no source states whether chess.com and Lichess apply the increment to move 1. lila's code handles the *last* move's increment explicitly [8] and says nothing about the first. OpenSkak assumes yes for the first and no switch for the last; both are assumptions.
- **Lichess correspondence `TimeControl` header**: the FAQ gives the class boundaries [5] and `Speed.scala` the correspondence bucket [6], but I did not confirm what the header literally contains for an unlimited game (`-` vs absent). The OpenSkak parser already returns `null` for `-` (§4.3 item 7), so this is safe either way.
- **Chessigma's "Clock" chapter contents**: the six-chapter list is from the app-store listing [17], not from Chessigma's site or a screenshot of the report. Their public pages describe grading, accuracy and depth but not the clock chapter's metrics. The brief expects Chessigma to be the feature-superset reference; for time specifically I could not verify that claim.
- **No formal definition of "time trouble"** was found in any academic or federation source in this lane; §2.3d records the thresholds that are in use instead.
- **Aimchess's metric formula** is not published — only the headline sentence and the six aspect names [18]. "Behind on the clock for 78% of your moves" is presumably `share of plies where own clock < opponent clock`, but that is an inference.
- **Chabris & Hearst** compares classical vs rapid *conditions* across different games, not within-game time pressure. It supports "less time per move → more blunders" and does not by itself justify per-bucket (e.g. `<5 s`) expectations. Any per-bucket curve must be fitted, not borrowed.
- Two sources are community-grade and labelled as such: the chess.com forum thread on removed analysis graphs [16] and the Dojo Talks transcript [20]. The "long think, wrong think" observation is corroborated by the chess.com blog [25] and by the coaching rules, so I treat it as reliable in direction, not in magnitude.
- **ChessDojo's Time Management Rating** formula is not published; the digest gives only the reference line and the hare/tortoise outputs [19].

---

## Sources

[1] https://support.chess.com/en/articles/8584509-how-do-time-controls-work-on-chess-com — "How do time controls work on Chess.com?", Chess.com Help Center (Jul 30, 2025)
[2] https://support.chess.com/en/articles/8705367-why-are-there-different-ratings-in-live-chess — "Why are there different ratings in live chess?", Chess.com Help Center (Apr 22, 2024) — 40-move formula and rating bands
[3] https://www.chess.com/article/view/an-introduction-to-chess-clocks — "Chess Clocks: An Introduction", Chess.com (May 17, 2019) — bullet/blitz/rapid/daily definitions
[4] https://support.chess.com/en/articles/8588171-what-is-daily-chess — "What is Daily Chess?", Chess.com Help Center (undated, updated within weeks of 2026-11)
[5] https://lichess.org/faq#timecontrol — Lichess FAQ, "How are Bullet, Blitz and other time controls decided?" (undated, live 2026-11-23)
[6] https://github.com/lichess-org/scalachess/blob/master/core/src/main/scala/Speed.scala — `chess.Speed`, inclusive ranges incl. UltraBullet/Correspondence (master, read 2026-11-23)
[7] https://github.com/lichess-org/scalachess/blob/master/core/src/main/scala/Clock.scala — `def estimateTotalSeconds: Int = limitSeconds + 40 * incrementSeconds` (master, read 2026-11-23)
[8] https://github.com/lichess-org/lila/blob/master/modules/game/src/main/Game.scala — `GameExt.computeMoveTimes`, `noLastInc` increment detection (master, read 2026-11-23)
[9] https://handbook.fide.com/chapter/E012023 — FIDE Laws of Chess, effective 1 Jan 2023, Appendix A.1 (rapid) and B.1 (blitz), 60×increment rule
[10] https://www.chessigma.com/tools/chess-clock — "Chess Clock: Free Online Chess Timer", Chessigma — Fischer/simple delay/Bronstein definitions, 40-vs-60 comparison table
[11] https://lichess.org/@/lichess/blog/a-better-game-clock-history/WOEVrjAA — "A better game clock history", Lichess blog (Apr 5, 2017) — `%clk` format, clock states per move, ln2 chart scaling
[12] https://github.com/lichess-org/mobile/pull/3553 — "Analysis: add a move-times chart tab", merged (Aug 15, 2026) — lila's move-time rule, chart layout, tab visibility rule
[13] https://lichess.org/changelog — Lichess changelog, August 2026 (mobile move-times tab), March 2026 (clock tenths in analysis)
[14] https://support.chess.com/en/articles/8584089-how-does-game-review-work — "How does Game Review work?", Chess.com Help Center (Sep 25, 2026) — "Show Time Spent On Move" setting
[15] https://support.chess.com/en/articles/8708925-what-is-insights-on-chess-com — "What is Insights on Chess.com?", Chess.com Help Center (Jan 27, 2026) — full section list; no time-management section
[16] https://www.chess.com/forum/view/help-support/game-analysis-graphs-below-the-board-are-gone-time-per-move-game-phases-best-move-diff-changed — Chess.com forum thread on removed per-move time graph `[community]`
[17] https://appinsider.io/app/chessigma-learn-train-chess-6791621546 — App Store listing text for Chessigma 2.2.0, Supercoach "six chapters (Overview, Blunders, Clock, Tactics, Conversion, Openings)" (`[community]` mirror of the store page, updated 2 Nov 2026)
[18] https://aimchess.com/ — Aimchess home page: six aspects incl. "Time management", "behind on the clock for 78% of your moves"
[19] https://www.chessdojo.club/blog/dojo-digest/vol-21 — Dojo Digest 21 (Jun 1, 2025) — Time Management Rating, ideal-usage line, hare/tortoise
[20] Dojo Talks ep. 204 "Long Think, Wrong Think?" (Oct 22, 2026), transcript via exa.ai library — `[community, transcript]`
[21] https://ironwoodchess.com/help/time-management/ — "Review time use and move quality", Ironwood Chess — time-per-move colours, even-pace burn-down (60 s at move 40), 20 s / 80 CPL quadrant
[22] https://daisychess.org/features/ — DaisyChess features, "Clock and time trouble" (clock graph, per-player summary, time-trouble badge)
[23] http://www.chabris.com/Chabris2003.pdf — Chabris & Hearst, "Visualization, pattern recognition, and forward search…", *Cognitive Science* 27 (2003) 637–648, doi:10.1016/S0364-0213(03)00032-6
[24] https://www.chess.com/article/view/the-art-of-time-management — "The Art Of Time Management", Chess.com (Jul 15, 2019) — the 15-second rule
[25] https://www.chess.com/blog/DocSimooo/time-management-in-online-chess — "Time Management in Online Chess", Chess.com blog (Jun 13, 2026) — the 10% rule, "no dedicated time management section" `[community]`
[26] https://chess.laser.di.unimi.it/game/1058808974/pgn — a real chess.com daily PGN (`[TimeControl "1/86400"]`, `%clk` with tenths, per-move remainders)
[27] https://www.chess.com/article/view/how-fast-are-the-best-bullet-players — "How Fast Are The Best Bullet Players?", Chess.com (Jun 13, 2024) — think time, clock lead at move 20, scramble strength, premove rate
[28] https://chesschatter.substack.com/p/chess-time-trouble-fix — Dalton Perrine, "How to Fix Time Trouble in Chess" (Nov 12, 2025), paywalled; snippet only — "The slow bleed begins long before any critical moment"
[29] https://github.com/nripankadas07/pgn-clock-ledger — README, `pgn-clock-ledger` clock-reconstruction contract (created 2026-10-17) — states the `%clk`-after-increment convention and `elapsed = previous same-side clock + increment - current clock` `[community]`
