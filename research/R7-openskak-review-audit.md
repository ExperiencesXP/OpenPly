# R7 — OpenSkak 1.0.0 game review: what is implemented, what is missing, why the author calls it half-done

Sources checked: 28 (24 source/doc files in `C:/Users/Alexander/Workspace/.projects/openskak`, 4 test files, plus the 1.0.0 changelog/verification record). Date: 2026-11-23.
Read-only: no edits, no builds, no tests, no browser. Every claim below is a code path with a line, quoted.

Scope note: this lane is code-only. No chess.com page was fetched, so nothing here claims what chess.com's
review does; where chess.com is named it is as the parity *target* fixed in `BRIEF.md`, not as a sourced fact.

---

## 0. Baseline: the review is finished engineering, not a broken draft

`VERIFICATION.md` records the 1.0.0 gate as passing: 117 files / 1,119 tests, Prettier, ESLint, strict TS,
`web-ext lint` zero errors (`VERIFICATION.md:179-183`), a built ZIP, and a real browser pass at 1440×1000 and
390×844 that measured a 578px desktop board and a 338px mobile board with "32 pieces on 32 distinct squares"
(`VERIFICATION.md:155-171`). So "half-done" cannot mean "does not run". It means the *review experience* stops
well short of the product it is imitating: it renders correct data in a static dashboard shape, and its
coaching text is a one-sentence deterministic template.

That distinction matters for OpenPly: almost none of the deficit is plumbing (analysis, grading, storage,
job queue, accessibility wiring are strong). The deficit is in **presentation density, interaction, and
explanatory depth**.

---

## 1. Feature-by-feature audit

| # | Feature | State | Evidence | Quality notes |
|---|---|---|---|---|
| 1 | Full-tab review workspace (not sidebar) | present | `public/review.html:9-11` (`<body data-surface="review">`), `review.ts:1452-1463` `render(ctx.root, page("review", ...))` | Correct call; the 400px-column mistake was avoided. |
| 2 | Review / Moves / Summary tabs, arrow-key tablist | present | `review.ts:1331-1350` (`selectWithKey`, `Home`/`End`/Arrow*), `review.ts:1372-1377` (`workspaceTab === "review" ? [drillPanel(), explanationCard()] : ...`) | Proper `role="tablist"`, `aria-selected`, roving `tabindex`. Renders only the active panel (no hidden siblings). |
| 3 | Coach text placed beside the board, not at screen bottom | present | `review.ts:657` `const card = panel("Coach", ...)` inside the right-hand `os-review-panel`; `review.ts:1458` `h("div", { class: "os-review" }, boardPanel, workspacePanel())`; `components.css:633-646` (`position: sticky; max-height: calc(100vh - 72px)`) | Meets the explicit brief requirement. It is the *only* thing in the Review tab until you scroll the tab body; `components.css:679-684` gives the tabpanel `overflow:auto`. |
| 4 | Vertical eval rail (White POV, clamped ±6) | present | `review.ts:1289-1323`; clamp `review.ts:1301` `Math.max(-600, Math.min(600, cp))`; `components.css:579-616` | 32px rail with white fill from the bottom, `role="meter"`, `aria-valuetext`. Reads as a thin bar, not chess.com's fat bar, and the value text is 9px (`components.css:618-626`). |
| 5 | Last-move highlight | present | `review.ts:259` `...(played ? { lastMove: played } : {})`, `components.css:50-52` | Fine. |
| 6 | Blunder square tint | present | `review.ts:255-262` `const severe = ... isSevereGrade(...); ... ...(severe && played ? { tango: [played.to] } : {})`; `components.css:54-57` `.os-blunder-square` | Tints the **destination** square only, red, for every severe grade — including `critical`, which is a *good* "only defence" move (see §2.3). |
| 7 | Best-move arrow on the board | partial | `review.ts:261` `...(best && !severe && evaluation?.grade !== "best" ? { arrow: best } : {})`; drawn via `board.ts:316-322` `setAutoShapes([{ orig, dest, brush: BEST_BRUSH }])` | Only for non-best, non-severe moves: a great/brilliant move gets no arrow, and a blunder gets tint-instead-of-arrow so the user never sees what should have been played on the board. |
| 8 | **Classification icons / badges on board squares** | absent | `board.ts` has no grade rendering at all: the only custom square class is `board.ts:196-197` `custom.set(toKey(square), "os-blunder-square")`; grades appear only as dots in the move list (`review.ts:527-530` `.os-grade-dot`) and a chip in the coach head (`review.ts:662-665`) | This is the single largest visual-parity miss: no per-move badge drawn on the square of the move, which is the most recognisable element of the target design. |
| 9 | Eval graph, area-filled, smoothed | present | `chart.ts:112-146` (`chart()`, `areaPath`, `smoothSeries(radius=1)`), `review.ts:989-997` | 1000×160 SVG, `preserveAspectRatio="none"`, `role="img"`. Honest about clamping: axis note at `review.ts:995`. |
| 10 | Graph with **clickable / hoverable points** | absent | `chart.ts:122-140` builds `svg` with `role="img"` and three static children; no `pointerdown`/`click`, no per-ply markers, no cursor indicator. `review.ts:989` passes no handler | Graph and board are decoupled: you cannot click a spike to jump there. Also no marker for the current ply, so during autoplay the graph never moves. |
| 11 | Key moments | absent | `metrics.ts:117-119` `export function worstPlies(evals, limit = 3)` exists and has **no importer** in `src/` (grep: only its own definition). No "key moment", "turning point" or "critical moment" string anywhere in `src/` | The helper for "top 3 loss plies" was written and then never surfaced. No jump-to-next-mistake navigation either. |
| 12 | Clock chart beneath the eval graph | partial | `chart.ts:148-151` `clockChart(...)` height 56; `review.ts:1001-1009`; legend claim `review.ts:1010-1016` "Same move axis, same smoothing." | It *is* a second small chart, but it is drawn as a separate `os-chart-block` in the same below-the-fold panel, not a strip glued under the eval line, and it has no per-move think-delta overlay or scramble line (the `midline` option exists at `chart.ts:107` and is unused for clock). |
| 13 | Three time tiles (pressure onset, EP lost <10s, book time) | present | `review.ts:1032-1053` | Exactly the "three numbers max" in `design.md:176-177`. |
| 14 | Move list with grade, loss, clock, think time | present | `review.ts:482-555`; row cells `review.ts:525-542` (`os-move-num`, `os-move-san`, `os-grade-dot`, `os-move-loss`, `os-move-clock`, `os-move-think`) | Real per-move think delta — the thing `design.md:177-178` says users complain is missing. Every row is rebuilt on each paint; no virtualization (fine at ≤200 plies). |
| 15 | Accuracy (two numbers, with/without forced) | present | `metrics.ts:21-64` (`winPercent`, `moveAccuracy`, `accuracyFor(..., {excludeForced})`), rings `review.ts:393-419` | Lichess formula, cited in-code (`metrics.ts:12-14`). Segmented W/B switch at `review.ts:427-449`. |
| 16 | Phase ratings (opening / middlegame / endgame) | absent | Phase logic exists only in analytics (`src/analytics/excess.ts:57-63` `if (nonPawnMaterial(fen) <= config.endgameMaterialMax) return "endgame";`), which feeds the Time page, not the review. No phase reference in `src/ui/views/review.ts` | No per-phase accuracy, no per-phase grade counts, no "you lost 0.8 EP in the endgame" block. |
| 17 | Game-rating estimate | absent | `grep -rni "ratingEstimate"` → no hits; `Game` has **no rating fields at all** (`shared/types.ts:51-69` — `white`, `black`, `userColor`, `result`, no `whiteRating`) | Cannot be computed or displayed: ratings are never imported, so player strips cannot show them either (§2.4). |
| 18 | Retry-the-blunder drill | partial | `review.ts:695-711` (button only when `isSevereGrade(evaluation.grade) && state.drill === null`), `review.ts:737-792`, reducer `review-state.ts:109-197` | One move at a time, drag-or-type (`parseDrillInput`, `review.ts:1683-1699`). No queue of "your mistakes", no scoring, no next-blunder chaining, no persistence, no spaced repetition — a dead end that resets on exit. |
| 19 | Best-line playback (temporary variation) | present | `review.ts:557-572` (`startBestLine`), `review.ts:574-635` (`Back to game` / prev / next + PV in SAN), non-mutating frame builder `review.ts:133-152` | Genuinely good: "Variation playback never mutates the game record or moves the review cursor" is honoured (`review.ts:132`, cursor untouched). But only `multipv[0]` (`review.ts:562`), one line, no per-variation-ply eval, no auto-play of the line. |
| 20 | Explore mode (free play / engine continuation) | absent | Board is interactive **only** in the drill: `review.ts:218-231` returns `interactive` solely when `drill.status === "active"`, else `viewOnly` (`board.ts:200-203` `viewOnly: interactive === undefined`) | No analysis board: you cannot try a move and get an engine answer inside the review. |
| 21 | Read-aloud (speak one note + narrated walkthrough) | present | `review.ts:184-186` (`speechSynthesis` probe), `review.ts:713-728` ("Speak"), `review.ts:308-354` (one sentence per position, auto-advance), `review.ts:841-854` | Sentence = "Move N for White: Nf6. Blunder. <stored text>" (`review.ts:313-324`). Works, but it reads the same thin sentence the card shows — narrating shallow text is still shallow. |
| 22 | Keyboard navigation | present | `review.ts:1609-1643` document-level handler: ←/→ step, ↑/Home start, ↓/End end, Space play; tabs `review.ts:1337-1350` | Complete for replay, but the hint is `os-sr-only` (`review.ts:856-859`), so sighted users never discover the keys. Handler calls `preventDefault()` on Space/ArrowUp/ArrowDown/Home/End at document level — it swallows page scrolling anywhere on the review page (§2.6). |
| 23 | Portrait / landscape handling | partial | `components.css:512-524` (≤1020px → 1 column), `components.css:745-764` (panel un-sticks, `max-height:none`), `components.css:766-793` (≤520px: 22px rail, 28px margins); board sizing `components.css:534-539` `max-width: clamp(360px, calc(100vh - 380px), 700px)` | Not two designed layouts — one breakpoint that stacks board-then-panel, plus a viewport-*height* formula for the board. Measured only at 1440×1000 and 390×844 (`VERIFICATION.md:155-171`). No landscape-phone state (short viewport, wide), where `calc(100vh - 380px)` collapses the board. |
| 24 | Analysis states (queued / progress / failed / no eval / partial coverage) | present, strong | `review.ts:881-960`: progress banner with % + cancel (`:889-917`), failure with retry (`:919-935`), "no stored evaluation yet" CTA (`:937-950`), partial-coverage warning (`:952-957`) | Best-covered area in the file. Self-refreshing poll at 1500ms (`review.ts:1515-1521`). |
| 25 | Empty / error states | present | `review.ts:1523-1541` (no `gameId` → empty state), `review.ts:1568-1587` (zero moves), `review.ts:1591-1606` (error + retry) | Honest copy, no dead ends. |
| 26 | Optional cloud eval with per-position consent | present | `review.ts:1068-1185` (settings gate + FEN-and-host consent block) | Over-engineered relative to its value, but privacy-correct. |
| 27 | Insights strip (≤2 traceable claims) | present | `review.ts:1215-1231`, `rotateInsights(insights ?? [], 2)`, `loadInsights` `review.ts:1238-1252` | Loads once per mount; claims derived from stored evals only. |
| 28 | Move sound + capture sound | present | `review.ts:300` `sound.play(move.san.includes("x") ? "capture" : "move")` | Two sounds only, no check/end-of-game/castle. |
| 29 | Progress bar for the replay cursor | present | `review.ts:861-877` (`role="progressbar"`) | Nice; chess.com has no equivalent. |

Rough score: **plumbing 9/10, parity surface 4/10, coaching depth 3/10.**

---

## 2. Concrete quality problems

### 2.1 The graph is a separate panel below both columns, not part of the board workspace
`review.ts:1452-1463` renders, in order: header, analysis banner, the `os-review` grid (board + tabbed panel),
then `graphPanel()`, then cloud, then insights. So the thing that must react to every replay step — the eval
curve and clock curve — sits *below* a sticky right-hand panel that is `calc(100vh - 72px)` tall
(`components.css:641`). Consequence: stepping through a game with arrow keys, the user sees the board and the
coach card change, and cannot see the graph at all. `design.md:175-176` asks for "a thin clock strip directly
beneath the eval graph, same move axis" — the two charts are stacked inside one panel with a legend note
(`review.ts:1010-1016`), which is the right idea in the wrong place.

Also: `review.ts:967` builds `cpSeries = [evals[0]?.cpBefore ?? 0, ...evals.map(e => e.cpAfter)]` — `n+1` points —
while the axis caption says "start + `${evals.length}` plies left to right" (`review.ts:995`). Off-by-one in the
caption.

### 2.2 The coach card is a labelled chip row, not a coach
`review.ts:657-735`. Order: chip(grade) · `+1.20 → −0.40` · `Best: Nf3` in one flex row, then one paragraph, then
optional variation controls, then a *model provenance* line, then motif chips, then four buttons.

- "Best: Nf3" is a bare SAN with no continuation; the PV that exists in the record (`shared/types.ts:87`
  `multipv: PrincipalVariation[]`) is only reachable by pressing a button.
- `review.ts:674` prints `` `Phrased by ${stored.model}` `` — i.e. the literal string "Phrased by deterministic"
  under the coaching sentence. Implementation language in the product surface.
- Motif chips render raw tokens: `review.ts:682` `text: motif.square ? \`${motif.family} · ${motif.square}\` : motif.family`
  → "hanging · b2", "pin · e5". No verb, no sentence.
- When a record predates phrasing, the card prints `NO_EXPLANATION_TEXT` (`explain.ts:47-48`:
  "No stored explanation for this move. Explanations are phrased when the move is analysed.") — an honest but
  completely non-coaching state, and every old record lands there. There is no on-demand re-phrase.
- No "why this is best" for a best move: for `grade === "best"` the sentence is
  "Nf3 is the best move" and (EP loss 0) nothing else. That is the most common grade in the game and it produces
  the emptiest text.

### 2.3 `critical` is wired as a punishment
`format.ts:154` `SEVERE_GRADES = ["blunder", "mistake", "miss", "critical"]`, and `critical` is by definition the
*only defence* (`grade.ts:121-122` `` `${san} is the only defence` ``). Consequences:
tinted red on its destination square (`review.ts:260`), toned `danger` in the chip (`review.ts:65`), and offered
"Retry this move" (`review.ts:656`). A correct, hard, game-saving move is shown to the user as an error that they
should redo.

### 2.4 Player strips carry no rating, no clock, no avatar, no captures
`review.ts:1274-1287`: name, colour dot, and `White`/`Black` plus "· You". The data model cannot do better —
`shared/types.ts:51-69` has no rating, no avatar, no country, no captured material. The per-player *clock* is also
absent even though every ply's clock is stored (`MoveRecord.clkMs`, used at `review.ts:537`), so the strips are
static text while chess.com's are the live clock.

### 2.5 Deterministic explanations are structurally thin, and thinner than the payload allows
The sentence builder is `phrase.ts:177-191`: `joinClauses([leadClause, consequenceClause?, motifClause?])`.
Concretely, from the repo's own expected strings (`tests/analysis/explain.test.ts`):

- `:141` `"Qxb2 is a blunder: expected points fall from 64.0% to 39.2% and the piece on b2 is hanging."`
- `:192` `"Qh5 misses mate in 2: expected points fall from 90.0% to 55.0%."`
- `:208` `"Ka2 is the best move: the move was forced."`

So every sentence has one of ~12 fixed leads (`phrase.ts:100-136`, a `switch` on grade: "is the best move",
"is an inaccuracy", "is the only defence", …), optionally one EP clause
(`phrase.ts:138-142` `` `expected points ${verb} from ${formatPercent(...)} to ${formatPercent(...)}` ``), and at
most **one** motif (`phrase.ts:157-160` returns the first non-null phrase and stops). Consequences:

- Two different blunders with the same motif and similar EP read nearly identically. A 40-move game produces
  ~40 variations of "X is a <label>: expected points fall from A% to B%".
- The payload carries `pv`, `bestPv`, `clock` and `mate` (`payload.ts:59-78`) and `phrase.ts` reads none of them
  except `mate.availableBefore` for the `miss` lead. No sentence can say what the best move *achieves*, what the
  opponent threatens, or how long the player thought.
- The clock is doubly missing: `phrase.ts` ignores `payload.clock`, **and** the caller never supplies it —
  `deterministic-analysis.ts:88-108` builds `assessmentInput` with no `clock` field, so `payload.clock` is
  `null` for every stored explanation. The per-ply pressure/think analytics that do exist
  (`analytics/excess.ts`, `analytics/criticality.ts:76` `thinkRatio`) never reach the coach.
- Only the first motif survives; the full list is dumped as chips instead (`review.ts:675-686`).
- `explanation.at` is `Date.now()` (`phraser.ts:49`), so stored text is identical but the record is not byte-stable;
  `explainPly` also keys a cache on it (`pipeline.ts:205-210`).

### 2.6 Interaction and accessibility debt
- `review.ts:1626-1642`: `Home`/`End`/`ArrowUp`/`ArrowDown`/`Space` are `preventDefault()`ed on `document`. On a
  page whose bottom half is a long document (`VERIFICATION.md:168` records a 2,615px mobile document), keyboard
  scrolling is dead. `Home` also jumps the game to ply 0 while the user may have meant "top of page".
- `review.ts:1600` restores focus after a full re-render by querying `[data-ply="${state.cursor}"]` — that selector
  only exists in the Moves tab, so focus is silently dropped when the user steps a move while on Review/Summary.
- Whole tree is rebuilt on every action: `paint()` → `render(ctx.root, page(...))` (`review.ts:1452`), plus a focus
  re-claim (`review.ts:1465-1483`) and a `ResizeObserver`/rAF workaround described in `VERIFICATION.md:163-166`.
  It works, but every autoplay tick tears down and rebuilds both the tabpanel and the chart SVGs, and CSS
  transitions on `.os-eval-white` (`components.css:615`) fire on each rebuild.
- Drill comparison is promotion-blind: `review.ts:284` `const correct = uci.slice(0, 4) === drill.bestUci.slice(0, 4)`
  → `a8=Q` is "correct" when the engine wanted `a8=N`.
- Drill hint is a near-reveal: `review-state.ts:75` `HINT_PREFIX = "Look at the piece on"` + the origin square
  (`review-state.ts:162-168`), and the board does not highlight that piece.
- `role="meter"` with out-of-range value: for a mated position the stored score is `TERMINAL_MATE_CP = 10_000`
  (`deterministic-analysis.ts:20,73-78`) and `review.ts:1312` passes the raw cp to `aria-valuenow` while
  `aria-valuemax` is `600` — an invalid meter. The visible label also prints `+100.00` in a ±6 rail
  (`review.ts:1321` `formatCp(cp)`; `formatCp` does format mate, but is called here without the `mate` argument).
- Variation preview is dropped by any non-flip action (`review.ts:292` `if (action.type !== "flip") variation = null;`),
  so pressing → while watching a best line silently returns you to the game.

### 2.7 Missing states that a review needs
No "no analysis has an explanation" recovery path (only the honest dead end), no "engine unavailable" state inside
the review (engine failure surfaces only as `job.status === "failed"`, `review.ts:919`), no offline indicator, no
"this record was graded under a different engine profile" notice although `PlyEval.profile` is stored and
`design.md:87-90` makes comparability load-bearing.

---

## 3. Reusable for OpenPly vs rewrite

| Module | Verdict | Why |
|---|---|---|
| `src/analysis/ep/curve.ts` (209 lines) | **reuse as-is** | Pure, no DOM/browser API. Two named curves with provenance strings (`:63-90`), registry + `resolveEpCurve` that throws on unknown versions (`:137-146`). Ideal OpenPly core. |
| `src/analysis/ep/grade.ts` (468 lines) | **reuse as-is** | Pure. Bands, precedence, `factors[]` audit trace (`:423-456`), strict/refined rule sets as data (`:242-280`). The trace alone is worth keeping. Fix only the `critical`-is-severe policy upstream in the UI, not here. |
| `src/analysis/ep/accuracy.ts` | **reuse** | Lichess win% + per-move accuracy, pure. |
| `src/analysis/motifs/*` (~1,260 lines) | **reuse** | Pure position analysis producing `kind/side/key` tags (`detect.ts:68-87`). Tag format is the durable contract. |
| `src/analysis/explain/payload.ts` | **reuse** | Closed, validated, allowlisted payload with schema version in every cache key. Exactly the boundary OpenPly wants between "discovery" and "writer". |
| `src/analysis/explain/phrase.ts` | **reuse the structure, replace the templates** | Keep `describeMotifTag` (`:43-92`) and `parseMotifTag`; replace `leadClause`'s 12 fixed strings and the single-motif rule. It reads almost no payload, which is precisely the limitation to fix. |
| `src/analysis/explain/phraser.ts` + `cache.ts` | **reuse** | `Phraser` interface, deterministic default, fallback on failure, cache keyed on payload+profile+prompt version. |
| `src/analysis/pipeline.ts` | **reuse** | `assessPly` is explicitly engine-free and pure (`:94-95`); `explainPly` composes it. |
| `src/ui/metrics.ts` | **reuse** | Pure game math: win%, accuracy, tally, `digestReview`, `thinkTimeFor` with the increment correction (`:137-147`), `pressureStateFor`, `epByClockBucket`. `worstPlies` (`:117`) is the key-moments primitive already written. |
| `src/ui/review-state.ts` | **reuse with rework** | Reducer is pure and testable (`tests/ui/review-state.test.ts`), but its vocabulary is replay + drill only — no explore, no variation-in-strategic-play, no key-moment cursor. Add actions; don't port the drill constants. |
| `src/ui/chart.ts` | **rewrite** | Static `role="img"` SVG with no per-point identity (`:112-140`), fixed 1000-unit viewBox, `preserveAspectRatio="none"`. OpenPly needs hit-testing, cursor marker, blunder dots, brushes and a shared x-axis with the move list. Keep `smoothSeries`/`scaleX`/`scaleY` math (`:15-37`) as helpers. |
| `src/ui/views/review.ts` (1,699 lines) | **rewrite** | One 1.7k-line closure holding payload, state, boards, drill, narration, cloud, insights, and doing full-tree repaint. Every placement problem in §2 lives here. |
| `src/ui/board.ts` | **rewrite / replace** | Thin Chessground wrapper with a static `os-board-fallback` grid (`:375-430`), one blunder tint, one auto-shape. No badges, no per-square annotations, no explore interaction. OpenPly has its own board layer already. |
| `src/background/analysis-manager.ts`, `analysis-store.ts`, `engine/game-analysis.ts` | **not portable, but copy the design** | Durable job records, adoption of a resumed job, profile stamping, checkpoint compatibility keys (`analysis-manager.ts:166`, `game-analysis.ts:451`). OpenPly runs engines natively; the *contract* (origin, targetDepth, profile stamp, resume in place) ports; the code does not. |
| `src/ui/views/sidebar.ts` | **delete** | See §4. |

Net: OpenPly can import roughly **2,300 lines of pure analysis** (ep, motifs, payload, pipeline, metrics) and
should rewrite roughly **2,400 lines of UI** (review view, chart, board wrapper).

---

## 4. Sidebar inventory (what it does today, and where each item should go)

`src/ui/views/sidebar.ts` is 247 lines. It mounts into `sidebar_action` and forces every link to open in a new tab
(`:206-210` — "none may replace the sidebar itself").

| # | Item | Evidence | What it does | Suggested destination |
|---|---|---|---|---|
| 1 | Wordmark + tagline "Local review, clock analytics and preparation." | `:54-55` | Branding only | Drop. If branding is needed, one line inside the injected chess.com card. |
| 2 | "`N` games stored locally" + "Theme: … Nothing is uploaded." | `:88-97` | Archive count + current theme | Not a chess.com placement. Belongs in OpenPly's status/archive chrome, or the extension popup/options. |
| 3 | "Continue" — latest game (`games[0]`) with white/black, date, result, **Open review** + **Archive** buttons | `:99-118`; data via `game.list { limit: 5 }` `:221` | Re-entry into the last game | **Native: post-game surface.** Inject beside chess.com's own "Game Review" CTA on `/game/live/<id>` (already the captured entry point, `features.md:54`), with "Review in OpenPly" primary and "Review here" secondary. Replace the latest-game card with nothing — the sidebar is the wrong place to find your last game. |
| 4 | "Insights" — top 2 by `lastConfirmed`, status chip, text, "Last confirmed …", "All insights" | `:129-159` | Surfaces the strongest 1–2 claims | **Native: replace the premium Insights route** (`features.md:57` "Insights route · premium-gated · Replace") and additionally inject the two strongest claims as a strip under chess.com's post-game stats. Long tail stays in OpenPly's Insights view. |
| 5 | "Scouting" — saved player note + opponent username form → `scout.html?username=` | `:160-195` | Manual opponent lookup | **Native: two placements, no form.** (a) A "Scout <opponent>" action in the post-game modal, pre-filled from the game just finished — the form exists only because the sidebar has no context. (b) A "Scout" button on `/member/<username>` profile pages, which is where a user actually looks someone up. |
| 6 | Error line joining per-source failures | `:196-198`, `:216-228` | Degraded-mode notice | Transient toast at the point of failure. Not a chess.com feature. |
| 7 | Privacy footer "No telemetry. Analysis stays on this machine." | `:199-202` | Trust copy | Settings page only. |
| 8 | `_blank` link forcing | `:206-210` | Keeps sidebar alive | Dies with the sidebar. Each injection point needs its own navigation decision (in-page modal vs `browser.tabs.create`). |

Nothing in the sidebar is *load-bearing*: items 1, 2, 6, 7 are chrome; 3, 4, 5 are all "shortcuts to a full tab"
that the native placements replace with better-targeted entry points. This supports the author's plan to delete it.

---

## Implications for OpenPly / OpenSkak

1. **Do not rewrite the grading core.** Port `ep/`, `motifs/`, `explain/`, `pipeline.ts` and `metrics.ts` into
   OpenPly as a pure crate-adjacent TS module (no DOM, no `browser.*`). They are the strongest asset in OpenSkak and
   they already carry provenance strings and audit traces.
2. **Fix the coach's information model before its styling.** Every card needs: what was played, what was better,
   *what the better move achieves* (PV → plain-language aim), what it cost in win probability, and — if clock data
   exists — whether time pressure explains it. Today three of those five are structurally unavailable because
   `phrase.ts` ignores `pv`/`bestPv`/`clock` and the caller never passes `clock`.
3. **Move the graph into the board column** and make it the primary navigation control: cursor marker on the
   current ply, clickable/hoverable points, blunder markers sized by EP loss, and a clock/think strip sharing the
   same x-axis directly beneath it. OpenSkak's `worstPlies` is the key-moments data source already written.
4. **Draw classification on the board.** `board.ts` has zero badge rendering; OpenPly needs per-square glyph
   placement (grade icon on the destination square), plus the arrow for *every* non-best move including severe
   ones (today severe grades get a red tint and no arrow, `review.ts:261`).
5. **Re-derive "severe".** `critical` must not be tinted red, must not be offered a retry, and must not read as a
   mistake. Fix in OpenSkak too: it is a one-line policy bug (`format.ts:154`) with an outsized perceptual cost.
6. **Player strips need data that does not exist yet.** Add rating, clock, avatar and captured material to the
   game model at import time (chess.com PGNs carry ratings in headers; the current importer drops them —
   `shared/types.ts:51-69` has no field for them). Without this, no amount of layout work reaches parity.
7. **Add the three review features OpenSkak simply lacks**: explore mode (interactive board with engine answer),
   phase ratings (phase grouping already exists in `analytics/excess.ts:57-63`), and a key-moments list. All three
   are cheap relative to their perceived value, and two of them are already half-written elsewhere in the repo.
8. **Build retry as a queue, not a button.** Turn "Retry this move" into a run through the game's mistakes with
   attempt counts, hint/reveal per item, and a summary. The state machine (`review-state.ts:109-197`) is a good
   starting point but has no notion of *which* mistake is next.
9. **Richness must come from the payload, not from an LLM.** The payload already holds PV, mate, opening, motifs
   (before/after/conceded/created/resolved) and clock. A template system with per-motif *consequence* phrasing
   ("the knight on f6 is pinned to the queen, so it cannot recapture") would multiply sentence variety by an order
   of magnitude with zero new discovery and keep determinism. Do not add a remote phraser just to fix repetition.
10. **Keyboard and a11y**: keep the tablist, keyboard replay and focus management ideas; drop the document-level
    `preventDefault` on Space/Home/End, keep move-focus across tab switches, and surface the shortcut hint visibly.
11. **Sidebar removal is safe.** Every sidebar item maps to a better native chess.com placement (§4); delete
    `sidebar.ts` and `sidebar.html`, keep the post-game CTA, insights replacement and scout-on-profile actions.
12. **Portrait/landscape**: do not inherit the `calc(100vh - 380px)` board sizing. A 380px chrome budget breaks
    in landscape-phone viewports and produces a board that is smaller than the panel. Make the review a
    two-region layout with an explicit portrait stack and a landscape side-by-side, not one 1020px breakpoint.

---

## Gaps and uncertainties

- **No live-site comparison.** This lane read code only; whether the layout matches chess.com at a pixel level, and
  what chess.com currently does, is out of scope here (covered by the parity lane).
- **`board.ts` was read partially** (lines 1-260 of 455 plus targeted greps). Claims about it are limited to
  tint/arrow/fallback/resize behaviour; I did not audit the Chessground destroy path.
- **`src/analysis/motifs/detect.ts` (1,000 lines) was not read line by line** — only `MOTIF_KINDS` and the sort/order
  helpers. Motif *detection quality* (false positives on "hanging", "trapped") is therefore unassessed; I only
  verified that the tag contract exists and that the phrasing uses exactly one of them.
- **`explain/payload.ts` and `background/analysis-store.ts` read partially.** The claim "the caller never passes
  `clock`" comes from `deterministic-analysis.ts:88-108`, which is the only production `assessPly` caller I found;
  a test may pass one.
- **No runtime check** (not permitted by the lane): "graph does nothing on click" and "focus is dropped on tab
  switch" are read from code paths, not observed.
- **`critical` as severe**: I confirmed the constant and both consumers, but did not run the fixture to see the
  red square; the drill button condition is `isSevereGrade(...)` (`review.ts:656`) so it follows by construction.
- **`adapter.clearGame`** (`deterministic-analysis.ts:156-162`) is defined; I did not verify whether every job path
  calls it, so "the assessment map grows per game" is an inference, not a confirmed leak.
- Accessibility claims are code-level (ARIA attributes, focus calls), not an audit with a screen reader — that is a
  separate lane.

---

## Sources

Code paths read in `C:/Users/Alexander/Workspace/.projects/openskak` (path:line citations appear inline above):

1. `design.md` §7, §8, §17 (lines 92-135, 267-294)
2. `features.md` (86 lines)
3. `VERIFICATION.md` (210 lines), especially 155-183
4. `CHANGELOG.md` (1.0.0 entry)
5. `src/ui/views/review.ts` (1,699 lines, read in full)
6. `src/ui/review-state.ts` (203)
7. `src/ui/review-format.ts` (67)
8. `src/ui/chart.ts` (186)
9. `src/ui/explain.ts` (48)
10. `src/ui/metrics.ts` (218)
11. `src/ui/format.ts` (targeted: 24-31, 139-158)
12. `src/ui/board.ts` (1-260 + targeted greps)
13. `src/ui/shell.ts` (1-90)
14. `src/ui/views/sidebar.ts` (247, full)
15. `src/styles/components.css` (1-70, 505-793)
16. `public/review.html` (13)
17. `src/analysis/pipeline.ts` (217)
18. `src/analysis/ep/grade.ts` (468)
19. `src/analysis/ep/curve.ts` (209)
20. `src/analysis/explain/phrase.ts` (191)
21. `src/analysis/explain/phraser.ts` (64)
22. `src/analysis/explain/payload.ts` (1-120)
23. `src/background/deterministic-analysis.ts` (163)
24. `src/background/analysis-manager.ts` (293)
25. `src/shared/types.ts` (51-121)
26. `tests/analysis/explain.test.ts` (expected sentences at 141, 192, 208)
27. `tests/ui/review-view.test.ts`, `tests/ui/review-state.test.ts`, `tests/ui/chart.test.ts`, `tests/ui/metrics.test.ts`
28. `src/analytics/excess.ts` (phase boundaries), `src/analytics/criticality.ts` (thinkRatio)
