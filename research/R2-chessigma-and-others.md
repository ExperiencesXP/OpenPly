# R2 — Chessigma review inventory, plus other notable reviewers

Sources checked: 24. Date: 2026-11-23. All Chessigma UI claims marked *(live DOM, 2026-11-23)* were read from the running site in a browser at 1440×1000 and 390×844; no account, no login, nothing submitted.

---

## Findings

### 1. Chessigma in one paragraph

Free, browser-only game review with a **client-side Stockfish** (WebAssembly) and no per-game quota. Import is Chess.com username, Lichess username, or PGN. The per-game view has three tabs — **Report / Analysis / Insights** — and the coach block sits at the **top of the right-hand panel**, above the classification table (not at the bottom of the screen, which is the layout the author has ruled out).

> "Chessigma is a free chess analyzer that runs on your device." — [1]
> "Stockfish 17 entirely client-side using WebAssembly with SharedArrayBuffer for multithreaded analysis … No rate limits or daily caps" — [4]

| Aspect | Value | Source |
|---|---|---|
| Engine | Stockfish compiled to WASM; blog says "compiles Stockfish 16 to WebAssembly", llms/docs say Stockfish 17 | [3] [4] |
| Depth | "For most moves we stop at depth 14 … When a position matches the Lichess opening book, we reuse a cached evaluation that can reach depth 50." | [3] |
| Depth control | Review settings → Review → **Engine depth 20 / 25 / 30** toggle, plus **Live engine** on/off, **Show best moves**, **Threat arrows**, **Board animations** | live DOM [5] |
| Threads | Multi-threading + incremental depth on desktop only; "mobiles can feel sluggish … not yet on mobile" | [3] |
| Import | "Enter your Chess.com or Lichess username" / paste PGN (multi-game textarea, file import) | [1] [5] |
| Account | Not required to analyse; account saves usernames/puzzles | [1] |
| Paid tier | Supercoach (training, 5-axis report, AI coach); **free tier keeps "unlimited game review, puzzles, and every game you have ever imported"** | [7] |
| Languages | 6 (EN, FR, ES, RU, HI, AR) | [4] |
| Company | Arche Labs Ltd; founded March 2025 by Mehdi Ben Haddou and Eliot Hennebo | [4] |

### 2. Per-game review: every element

#### 2.1 Classification set and icons

Live report table shows **seven counted tiers**; the icons are chess.com-style art served from Chessigma's own CDN, with chess.com's canonical name in the `title`/`alt`:

| Displayed label | Icon title (hidden canonical name) | Icon URL | Source |
|---|---|---|---|
| Sigma | Brilliant Move | `https://cdn.chessigma.dev/moves/sigma.png` | live DOM [5] |
| Awesome | Very Good Move | `https://cdn.chessigma.dev/moves/very_good.png` | live DOM [5] |
| Best | Best Move | `https://cdn.chessigma.dev/moves/best.png` | live DOM [5] |
| Strange | Inaccuracy | `https://cdn.chessigma.dev/moves/inaccuracy.png` | live DOM [5] |
| Bad | Mistake | `https://cdn.chessigma.dev/moves/mistake.png` | live DOM [5] |
| Miss | Miss | `https://cdn.chessigma.dev/moves/miss.png` | live DOM [5] |
| Clown | Blunder | `https://cdn.chessigma.dev/moves/blunder.png` | live DOM [5] |

The *blog* describes a nine-label vocabulary, and the two prose pages disagree with each other and with the live table — worth knowing before copying anything:

| Source | Stated set |
|---|---|
| Blog, May 2025 [3] | Sigma, Awesome, Best, Nice, Ok, Theoretical, Strange, Bad, Clown ("After a friendly trademark chat with Chess.com we coined our own set of labels") |
| llms-full.txt [4] | "Sigma, Brilliant, Great, Best, Good, Inaccuracy, Mistake, Blunder, Clown" |
| products/analysis [2] | "one of six categories: Brilliant, Great, Good, Inaccuracy, Mistake, and Blunder" |
| Live report table [5] | Sigma, Awesome, Best, Strange, Bad, Miss, Clown (7 rows) |

So: chess.com's 10 classes (Brilliant, Great, Best, Excellent, Good, Book, Inaccuracy, Mistake, Miss, Blunder [13]) map onto **one renamed top tier (Sigma)**, **"Awesome" ≈ Great/Very Good**, and **"Miss" is kept**, while Book, Excellent and Good are not surfaced as counted rows. The renaming is cosmetic; the useful part is that a **"Sigma" (brilliant) is publicly benchmarked**:

> "Chessigma hands out one unconfirmed badge every 20 games. The other tools: one every 3 to 6." … "Chessigma 0.7 per 1,000, the other tools 2.3 to 4.2 per 1,000" — [8], updated 2026-07-31

The benchmark page publishes the corpus (100 chess.com games, 2020–2026, 450–3200 rated), the mapping per tool, per-board links, a Copy-PGN button and "the dataset behind this page is one JSON file" [8]. No chess.com equivalent exists. Note it is self-published and self-scored (93/100 vs a chess.com answer key) — treat as marketing-adjacent, but the method is inspectable.

#### 2.2 Accuracy, Game rating (Elo estimate), Coach Review

| Row in report table | What it is | Source |
|---|---|---|
| Accuracy | One percentage per player | live DOM [5], copy [1] |
| **Game rating** | Per-player Elo estimate for that game — its own row under the classification table | live DOM [5] |
| **Coach Review** | Three **skill Elos for the game**: Openings / Tactics / Conversion (values e.g. 2965 / 2932 / 2854), with the block overlaid by "Sign in to get Game Review Pro" | live DOM [5] |

> "Each platform turns those numbers into percentages, Elo estimates, and labels using its own secret sauce." — [3]

#### 2.3 Principles panel (novel — no chess.com equivalent)

An 8-item checklist scored as ± deltas for the game, grouped by phase:

| Group | Principle | Example delta |
|---|---|---|
| OPENING | Develop pieces | −8 |
| OPENING | Control the center | +3 |
| OPENING | Castle early | +3 |
| MIDDLEGAME | Active pieces | +7 |
| MIDDLEGAME | Guard your king | −4 |
| MIDDLEGAME | Trade wisely | +8 |
| MIDDLEGAME | Rooks on open files | −3 |
| MIDDLEGAME | Keep pawns together | (shown, no delta) |

Source: live DOM [5], with an in-page "What Principles means" explainer link.

#### 2.4 Win chance bar

A dual 47 % / 47 % bar on a 0–100 scale with a **−15 delta** under it, sitting above the Principles block — the report leads with win probability, not centipawns. Source: live DOM [5].

#### 2.5 Graph, key moments, coach text, best line

| Element | Observation | Source |
|---|---|---|
| Eval graph | Full-game curve in the right panel with per-move markers `??` and `?` (blunder/mistake) and green up-ticks for good moves; also rendered at 390 px width | live DOM + screenshot [5] |
| Key-moment tour | Coach card: "Let me show you the key moments." with a primary **Let's go →** button; drives a guided pass over the turning points | live DOM [5] |
| Coach text (desktop) | "Let me show you the key moments." inside the card at the top of the right panel, above the stats table | live DOM [5] |
| Coach text (mobile) | "I read this game from your seat and leave a short note here: where it turned, and what I would have played instead." | mobile DOM [5] |
| Best line | Report copy: "gives you the engine top choice for every position"; the Analysis tab shows the running PV with depth | [1] [5] |
| Analysis board | Step-through board with branchable side lines, engine lines toggle, FEN carried in the URL of the standalone board (`?fen=`) | [1] [9] |
| Insights tab | Third tab, headed "Here is how this game stacks up against your level." (content computes with the review) | live DOM [5] |

Honest gap: I could not capture a *finished* per-move coach sentence. Chessigma's review is computed **on the visitor's device**, so an uncached game only fills in after a multi-minute client-side pass; the analysed sample games in the library still presented "Start review" on this machine. Everything above is the report shell, gating and tab structure, which is what it is.

#### 2.6 Settings and sharing

"Review settings" opens a sheet with three tabs — **Game / Review / Style** — and the actions **Flip board, Mute sound, Recompute analysis, Share** [5].

Review tab contents: Live engine (on/off), Show best moves, Engine depth (20/25/30), Board animations, Threat arrows [5]. There is no coach-voice or avatar toggle, no "show classification on board", no "highlight key moves for me/opponent" — chess.com has all three [13].

#### 2.7 Desktop vs mobile layout

| | Desktop (1440×1000) | Mobile (390×844) |
|---|---|---|
| Shell | Left icon sidebar (collapsed rail) + board centre + right review panel, full-height | Header bar with hamburger; match bar with back arrow + gear |
| Review placement | Right panel, own scroll, tabs Report/Analysis/Insights at its top | Single column stacked under the board: promo/coach card → eval graph → report table → action button; tabs sit at the bottom of the content |
| Board | Fixed, eval bar at its left | Board above, panels stacked; no horizontal scroll at 390 px |

Source: live DOM + screenshots [5]. Note the mobile stack puts the **coach card above** the stats and the tabs *below* the content — the coach never lands at the screen bottom.

### 3. Cross-game analysis: the "Chess Health Report" (Chessigma's real differentiator)

`/supercoach/report` is a multi-game dashboard with tabs **Overview / Blunders / Tactics / Conversion / Clock / Openings**, each area carrying its **own Elo** and a trend line, benchmarked against a rating cohort ("Players at 1400-1600"). Source: live DOM [6]; product framing in [12].

> "Your chess DNA, now in Elo — Openings, Blunders, Tactics, Conversion and Clock each get their own Elo, so you see which part holds you back." — homepage card [1]

**Overview**: Estimated Elo 1717, win rate 50 %, accuracy 81.1, "Top 4 %" percentile, trend chart with Peak/Now/Highest/Lowest labels, and a **last-9-games W/D/L strip** ("6 won / 0 drawn / 3 lost", "2 Best run"). Five Elo tiles: Openings 1352, Blunders 1488, Tactics 1421, Conversion 1390, Clock 1530, each with delta (+24) and cohort tag [6].

**Clock** (time management):

| Metric | Example value | Source |
|---|---|---|
| Clock Elo | 1530 (+24), cohort 1400-1600 | [6] |
| Where your clock goes | Opening 21 % / Middlegame 51 % / Endgame 28 % | [6] |
| Opening seconds a move | 6.3 s | [6] |
| Games in time trouble | 11 % | [6] |
| Blunders in time trouble | 0.0 a game | [6] |
| Games lost on time | 0 | [6] |
| "How long you think, move by move" | dual chart: move time (s) vs accuracy per move, with **"Clock tight"** markers | [6] |

**Openings**: Opening accuracy 88.6, **First mistake at move 12**, **Book depth 2.8 moves**, and a per-opening table with columns `OPENING | WON/DRAWN/LOST | GAMES | ACCURACY | EXIT EVAL | BOOK`, plus a "Your weapon" card (share of games, accuracy, book depth) [6].

**Conversion**: Won positions converted 85 %, Throws 0.58 a game, Endgame accuracy 80.9, endgame entry distribution Better/Equal/Worse, Lost positions saved 80 %, Mistakes you punished 67 %, Winning trades skipped 0.00/game, "How far ahead you got" (+3 / +5 / +8 pawn ladders with win rates), "How far behind you fell" (−3 / −5 / −8), and **"The boards behind these numbers"** — the move played vs the move that was there, with win-chance delta ("17... Qf6 / Qd7 −37%") [6].

**Blunders**: Big mistakes 1.27 a game, Hung pieces 0.20 a game, Blunders per game 1.0, game bands **Spotless 22 % / Clean 11 % / Had a blunder 34 % / Thrown by one move 33 %**, "Why you blunder" breakdown (Hung or missed a piece / Missed or allowed a one-move tactic / Missed or allowed a mate / Misplayed the endgame / Something else), phase split (Opening 22 / Middlegame 45 / Endgame 33 %), and "Your worst moves" with `−52 %` and `LOST` [6].

**Tactics collection**: found vs allowed (48 % / 52 %) with a peer comparison, motif counts (**Brilliant 0, Tactics 23, Hanging 13, Mates 4, Fork, Other, Trapped piece**) each linking to the actual move and date ("Fork Qc7, Feb 4") [6]. This is a motif-level index of your own games — chess.com has nothing like it.

### 4. "Chessigma has, chess.com lacks"

chess.com baseline used for "lacks": its 10 classifications, accuracy, eval graph, one-line coach summary, key moves, Retry, Show/Best, Skills, coach voice, engine/strength choice, eval-bar location, "Show Time Spent On Move" [13][14]. Every row below is a Chessigma capability with no chess.com equivalent found in those two pages.

| # | Feature Chessigma has | What chess.com does instead | Source |
|---|---|---|---|
| 1 | **Five separate skill Elos** across games (Openings, Blunders, Tactics, Conversion, Clock), each with trend and delta | Single game accuracy; no per-skill Elo | [6] |
| 2 | Estimated Elo for a single game shown as a report row ("Game rating") | No rating estimate for a game | [5] |
| 3 | Cohort comparison and percentile ("Players at 1400-1600", "Top 4 %") | No peer benchmark in Game Review | [6] |
| 4 | Clock report: phase share of clock, seconds/move in opening, time-trouble %, blunders under time trouble, games lost on time | Per-move time display only ("Show Time Spent On Move") | [6] vs [13] |
| 5 | **Move-time vs accuracy chart** with "Clock tight" markers | Nothing | [6] |
| 6 | Conversion report: won-position conversion %, throws/game, lost positions saved %, mistakes punished %, winning trades skipped | Nothing | [6] |
| 7 | Win-chance ladders (+3/+5/+8 ahead, −3/−5/−8 behind) with win rates | Nothing | [6] |
| 8 | **"Why you blunder" taxonomy** (hung piece, one-move tactic, mate, endgame, other) | Classification only, no cause taxonomy | [6] |
| 9 | Game bands: Spotless / Clean / Had a blunder / Thrown by one move | Nothing | [6] |
| 10 | Opening report: **first mistake at move N**, **book depth in moves**, exit eval per opening, accuracy per opening, "Your weapon" | Opening name + times played + course link | [6] vs [13] |
| 11 | **Tactics collection**: motifs (fork, hanging, mate, trapped piece, brilliant) counted across games, each linked to the move and date | Nothing | [6] |
| 12 | **Principles panel**: 8 named principles scored ±  per game, split opening/middlegame | Nothing | [5] |
| 13 | Win-chance bar with delta (0–100, "−15") as the headline number | Eval graph + accuracy | [5] |
| 14 | Published **precision/recall benchmark for its top classification**, with inspectable dataset and per-board links | No published detector quality | [8] |
| 15 | Unlimited free reviews with **user-selectable depth 20/25/30** and "Recompute analysis" | One free review/day; strength tiers gated | [1] [5] |
| 16 | **"Let's go" key-moment tour** as a first-class button in the coach card | "Next" jumps key moves | [5] vs [13] |
| 17 | Public analysis **API and MCP server** (submit PGN, read analysis, Elo calc, daily puzzle) | Public data API only, no review endpoints | [4] |
| 18 | Year-in-review "Chess Wrapped" built from the same review data | chess.com has its own year recap — **parity, not a gap** (listed for honesty) | [4] |

Caveat on 15: the per-game *coach* layer is gated behind "Game Review Pro"/Supercoach sign-in; what stays free is classification, accuracy, graph, Game rating and the analysis board. Chessigma's own pricing FAQ says the free plan keeps "unlimited game review" [7].

### 5. Other reviewers (short pass)

#### 5.1 Lichess analysis board + computer analysis — open source (AGPL-3.0, lila)

| Feature | Detail | Source |
|---|---|---|
| Server analysis | "Request Computer Analysis" runs Stockfish server-side over the whole game; local engine toggle for single positions | [15] |
| Outputs | Eval graph, `?!` `?` `??` in the move list, inaccuracy/mistake/blunder counts, **ACPL**, accuracy per player | [15] |
| Accuracy by phase | "See your accuracy by phase (Opening/Middlegame/Endgame) in computer analysis" (July 2026); "now load as soon as the server analysis has finished" (August 2026) | [16] |
| Move-times chart | "Analysis gets the move-times chart tab you have on the website" (app, Aug 2026) | [16] |
| Rating change | "The analysis board now shows the players' rating change (+/-) from the game you are analysing" | [16] |
| Practice | "Learn from your mistakes" — hides evals, replays each error, asks you to find the better move, "View Solution"/"Skip", then the opponent's errors | [15] |
| Extras | Opening explorer, 7-piece tablebase, studies, board editor, cloud eval | [15][16] |

**Standout idea:** accuracy *by phase* and the move-times tab, both shipped as first-class panels. **License:** AGPL-3.0 — same family as OpenPly, so code can be studied and, if reused, shared back.

#### 5.2 WintrChess — GPL-3.0 (site), AGPL-3.0 (library)

| Feature | Detail | Source |
|---|---|---|
| Core | "A website that analyses Chess games with move classifications, for free" | [18] |
| Import | PGN, Chess.com, Lichess | [18] |
| Classifications | Brilliant / Great / Good / Mistake / Blunder family, with a designed-but-unshipped **"Risky"** class | [19] |
| Accuracy | Simple arithmetic mean of per-move accuracy (documented in an open issue) | [19] |
| Coach | Not on the live site; `wintrchess/coach` package does "Natural language move and position explanations, using a concrete Chess engine for analysis, and LLM for personality and language construction" — "not currently in use on the live deployment" | [20] |

**Standout idea:** the **"Risky" classification** — "moves that have good win rates in the database, but are objectively dubious according to the engine. The icon and constant values are already there, but the classifier does not distribute it." [19] A human-practicality axis no other reviewer has. Its own maintainer lists the gaps: no performance-rating Elo, no per-phase accuracy, no coach explanations ("This may be a monumental challenge") [19].

#### 5.3 Chesskit — AGPL-3.0 (GuillaumeSD/Chesskit, chesskit.org)

| Feature | Detail | Source |
|---|---|---|
| Scope | "open-source chess website to play, view, analyze and review your chess games for free on any device with Stockfish" | [21] |
| Review | "Moves classification (Brilliant, Great, Good, Mistake, Blunder, …)", analysis board with live eval, custom arrows, evaluation graph | [21] |
| Import | chess.com and lichess games; games stored in the browser database | [21] |
| Extras | Chess960, puzzles, play vs Stockfish at any elo | [21] |

**Standout idea:** browser-local game archive (IndexedDB) plus classification — the closest web analogue to OpenPly's own archive. **License:** AGPL-3.0, directly compatible in spirit with OpenPly. (Name collision: chesskit.ai is an unrelated MIT-licensed screen-vision overlay product [28] — ignore it for this lane.)

#### 5.4 Aimchess — closed source, subscription

| Feature | Detail | Source |
|---|---|---|
| Model | "we analyze every move from your recent games and measure your skill set across six core aspects of chess. Then we compare you to others with the same rating" | [25] |
| Six axes | Tactics, Endgame, **Advantage capitalization**, **Resourcefulness**, **Time management**, Opening performance | [25] |
| Example insight | "you need to work on your time management because you're behind on the clock for 78% of your moves" | [25] |
| Training | Advantage Capitalization Trainer, Opening Improver, Blunder Preventer, 360 Trainer, Intuition Trainer, Retry Mistakes, Time Trainer, Blindfold Tactics, Checkmate Patterns | [25] |
| Data volume | "Analysis of your last 1000 online games", "2x deeper analysis" on Standard | [25] |

**Standout idea:** **Resourcefulness** — "Can you find counter-play even when you're worse positions?" [25] — i.e. scoring defence as its own skill, which no other tool does. Its six-axis framing is the direct ancestor of Chessigma's five Elos. **License:** proprietary.

#### 5.5 DecodeChess — closed source, freemium

| Feature | Detail | Source |
|---|---|---|
| Premise | "The first AI chess tutor … explains the why behind chess moves in rich, intuitive language" | [26] |
| Decode tabs | **Threats**, **Good Moves** (descending), **Plans** ("how the best move supports future player plans"), **Functionality** ("functions of each meaningful piece"), **Concepts** ("positional and tactical motives") | [26] |
| Engine | Stockfish NNUE + an XAI layer | [26] |
| Audience | "ELO rating of up to 2000" | [26] |
| Other | Play vs human-like opponent that adapts to your style; decode while playing | [26] |

**Standout idea:** the five-tab explanation schema — especially **Functionality** (what each piece is doing) and **Plans** (what the move is for). That is the structure OpenPly's coach text should emit, rather than one free-form paragraph. **License:** proprietary.

#### 5.6 En Croissant — GPL-3.0 (desktop reference)

| Feature | Detail | Source |
|---|---|---|
| Type | "open-source, cross-platform chess GUI" (Tauri; Windows/macOS/Linux) | [22] |
| Report | "Generate Report" dialog: choose engine, **Reversed Analysis** ("Analyzes the game starting from the final position and working backwards … engines can reuse information"), **Annotate Novelties** (needs a reference DB), **Show Variations** ("include the engine's best continuation line for any move annotated as a mistake") | [23] |
| Annotation logic | Win% loss via the Lichess formula; engine always at MultiPV 2 to check **"only sound move"**; **sacrifice** detected with a lightweight alpha-beta search; table Brilliant / Good / Interesting / Dubious / Mistake / Blunder by win% bands | [23] |
| Extras | Eval graph, **board heatmap**, list of best moves; 7-piece tablebase via Lichess API; multi-engine; database search; repertoire + spaced repetition | [24][23] |
| Import | Lichess and Chess.com into a personal database; PGN | [22] |

**Standout idea:** reversed (backward) analysis for speed and consistency, plus novelty annotation against a reference database — both natural for a desktop app with a local archive, and both absent from web reviewers. **License:** GPL-3.0 (Tauri + Rust, same stack as OpenPly).

---

## Implications for OpenPly / OpenSkak

1. **Adopt the five-axis Elo model as the review's spine, not a side page.** Chessigma's single strongest idea is that the *review* and the *training report* share one vocabulary: Openings, Tactics, Conversion, Clock (+ Blunders). Put a compact "skill Elo" strip in the review's summary card and make each tile click through to the filtered moments in that game. Keep chess.com's accuracy and classification parity on top of it.
2. **Build a Clock panel into the review**, because it is the only axis where OpenPly's desktop nature beats every web tool: per-move clock data is in the PGN, so plot move-time vs accuracy with "clock tight" shading, phase share of clock (opening/middlegame/endgame %), seconds/move in the opening, games-in-time-trouble and blunders-under-time-pressure. Source model: Chessigma Clock tab [6]; the chart pattern also exists on Lichess [16].
3. **Add the "why you blundered" taxonomy** — hung piece / one-move tactic / mate / endgame / other — computed once per blunder and shown as a tag on the coach card. This is what makes the coach text specific instead of generic, and it is cheap: it is a pattern check over the engine's PV, not an LLM call.
4. **Ship a Principles checklist** with ±  per game (Develop pieces, Control the center, Castle early, Active pieces, Guard your king, Trade wisely, Rooks on open files, Keep pawns together). It is the only "positional-coaching" surface any reviewer has, and it gives a portrait-mode column that is not another table of numbers.
5. **Conversion panel**: won-position conversion %, throws/game, lost positions saved %, mistakes punished %, and the "boards behind these numbers" list (move played vs move available, with win-chance delta). The last item is the single best "show me the game" affordance in Chessigma's report.
6. **Tactics collection with found/allowed split**: motif counts (fork, hanging, mate, trapped piece) linked to actual games and dates. On desktop this becomes a searchable index over the whole archive — Chessigma can only do it per connected account.
7. **Opening report inside the review**: first mistake at move N, book depth in moves, exit eval, accuracy per opening, and a "your weapon" card. Chess.com shows the opening name and a course link; this is strictly more useful and needs only the opening book plus the game's evals.
8. **Per-game estimated Elo** ("Game rating" row) and a peer percentile — but compute it locally and label the method, since Chessigma's own margins are opaque [3].
9. **Accuracy by phase** (opening/middlegame/endgame) as a small row under the accuracy figure — Lichess shipped this in July 2026 [16], so it is now table stakes rather than a differentiator.
10. **Coach comment placement (hard requirement, satisfied by both references):** Chessigma puts the coach card at the **top of the right panel** on desktop and above the stats on mobile [5]. OpenPly should bind the coach text to the panel flanking the board — right side in landscape, directly under the board in portrait — and never to a screen-bottom bar.
11. **Coach text should be structured like DecodeChess, not like a paragraph**: Threats / Best moves / Plan / Piece function / Concepts [26], rendered as collapsible rows inside the coach card. Feed it from the engine PV plus the motif tags above; an LLM only rewrites the phrasing (WintrChess's `coach` package is the reference design [20]).
12. **Review compute settings belong in the review**: depth selector (e.g. 18/22/26 + "max"), "show best moves", "threat arrows", "live engine", and a **Recompute analysis** action [5]. For OpenPly add **reversed analysis** as the default (En Croissant: engines reuse information working backwards [23]) and a novelty annotation against a reference DB.
13. **Classification quality needs a published test.** Copy the *method* of Chessigma's Brilliant benchmark — fixed corpus, per-board links, precision and over-call rate per 1,000 moves [8] — and run it in CI so "Sigma/Brilliant" stays honest across engine versions. This is also a marketing asset OpenPly can own.
14. **Carry the "Risky" idea** (WintrChess [19]): a move that scores well in a human/reference database but is engine-dubious. It is a distinct badge from Brilliant and it is the kind of thing only a local archive with a database can compute.
15. **Share and deep-link**: keep a stable per-game review URL and a FEN-in-URL analysis board [9], plus a "Share" action in review settings [5]; add "export review as PGN with annotations" (En Croissant's report is annotations-first [23]). For OpenSkak, the same URL scheme is what the chess.com page needs to hand off to.
16. **Do not copy** Chessigma's label renaming (Sigma/Awesome/Strange/Bad/Clown). OpenPly wants visual parity with chess.com's badges; the names should stay Brilliant/Great/Best/…, and the *features* above are what go beyond.

---

## Gaps and uncertainties

- **No finished per-move coach sentence captured.** Chessigma computes the review on the visitor's device (Stockfish WASM, depth 14 default) [3]; an uncached game only fills in after a long client-side pass, and analysed samples still showed "Start review" here. The coach card text, tabs, gating and layout are verified; the actual per-move prose is not.
- **Gated areas.** "Game Review Pro" (per-game Coach Review with three skill Elos) and the full Supercoach report are behind sign-in; the numbers I recorded (2965/2932/2854; the five Elos on `/supercoach/report`) were rendered as previews and may be demo data. I did not create an account.
- **Label set is inconsistent across Chessigma's own pages** (6 vs 7 vs 9 classes) — I reported the live seven-row table as authoritative and listed the conflicts.
- **Engine version drift**: blog says Stockfish 16 compiled to WASM (May 2025) [3]; docs and site copy say Stockfish 17 [4]. Depth guidance ("14, up to 50 on book positions") dates from May 2025 and may be stale.
- **WintrChess and chesskit.org returned HTTP 500 to the page extractor**, so their feature lists come from GitHub READMEs/docs and their own help material rather than a live UI walk-through.
- **Lichess**: `lichess.org/page/computer-analysis` and `/page/analysis` are 404; I used the official blind-mode tutorial (updated 2026-06-06) and the official changelog (Aug 2026) instead of the analysis page itself.
- The Chessigma benchmark page is self-published and scores Chessigma against chess.com's labels — treat the 93/100 and 0.7/1,000 numbers as vendor claims with an inspectable method, not independent measurement.

---

## Sources

[1] https://www.chessigma.com/ — Chessigma home ("Free Chess Game Analysis & Review"), accessed 2026-11-23
[2] https://www.chessigma.com/products/analysis — "Free Chess Analyzer | Analyze Any Game Online"
[3] https://www.chessigma.com/blog/how-chessigma-analysis-works — "Free Chess Game Review & Analysis (Stockfish 17)", May 15, 2025
[4] https://www.chessigma.com/llms-full.txt — Chessigma machine-readable product summary (Stockfish 17, 9-level grading, API, MCP)
[5] https://www.chessigma.com/games/24ad6559-89dc-48af-8e4e-2c416ed01731 — live game review page, DOM + screenshots at 1440×1000 and 390×844, 2026-11-23
[6] https://www.chessigma.com/supercoach/report — live "Chess Health Report" (Overview/Blunders/Tactics/Conversion/Clock/Openings), 2026-11-23
[7] https://www.chessigma.com/pricing — Pricing / Founding Class #2, accessed 2026-11-23
[8] https://www.chessigma.com/benchmarks/brilliant — "The Brilliant Benchmark", updated July 31, 2026
[9] https://www.chessigma.com/tools/analysis — "Chess Analysis Board — Free Online Stockfish 17 Engine"
[10] https://www.chessigma.com/games?username=gothamchess — live game library with "Analyzed" states, 2026-11-23
[11] https://www.chessigma.com/blog/free-chess-game-analysis — Jun 13, 2025
[12] https://www.chessigma.com/blog/the-ai-chess-coach — Jul 8, 2025 (Supercoach: five rated areas)
[13] https://support.chess.com/en/articles/8584089-how-does-game-review-work — "How does Game Review work?", September 25, 2026
[14] https://support.chess.com/en/articles/10328363-how-do-i-use-game-review-on-the-app — app Game Review, September 25, 2026
[15] https://lichess.org/page/blind-mode-tutorial — Lichess blind-mode tutorial, "Last Update: the 6th of June, 2026" (analysis board, ACPL, Learn from your mistakes)
[16] https://lichess.org/page/changelog — Lichess changelog, July/August 2026 (accuracy by phase, move-times chart, rating change)
[17] https://thechesscoach.netlify.app/guides/lichess-analysis-board-explained/ — third-party guide, updated 2026-11-08 (corroboration only)
[18] https://github.com/WintrCat/wintrchess — WintrChess, GPL-3.0, 264 stars, created 2025-07-31
[19] https://github.com/WintrCat/wintrchess/blob/master/docs/contributing.md — "The State of WintrChess" (roadmap, "Risky" class, accuracy = arithmetic mean)
[20] https://github.com/WintrCat/wintrchess-lib — wintrchess-lib, AGPL-3.0 (`wintrchess/coach`, `classify`, `engine`)
[21] https://github.com/GuillaumeSD/Chesskit — Chesskit, AGPL-3.0, 439 stars; chesskit.org
[22] https://github.com/franciscoBSalgueiro/en-croissant — En Croissant, GPL-3.0, 2048 stars
[23] https://encroissant.org/docs/guides/analyze-game — "Analyze Game" (reversed analysis, novelties, annotation table)
[24] https://encroissant.org/ — "Game Analysis … graph of the evaluation over time, a heatmap of the board and a list of the best moves"
[25] https://www.aimchess.com/ — Aimchess home (six core aspects, trainers), accessed 2026-11-23
[26] https://decodechess.com/ — DecodeChess home (Threats/Good Moves/Plans/Functionality/Concepts)
[27] https://github.com/MarcinTyszko/mincoChess — fork adding "Estimated Elo" on top of WintrChess (evidence WintrChess lacks it), created 2026-07-16
[28] https://github.com/chesskit-ai/chesskit-client — unrelated MIT screen-vision product named ChessKit (name-collision note)
