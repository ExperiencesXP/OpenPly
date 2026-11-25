# OpenPly review spec (draft 1)

Status: draft for the maintainer's review, 2026-11-23. Built from the verified research in
[../research/](../research/) (ledger: [SUMMARY.md](../research/SUMMARY.md)). Section references
such as R3 §9 point at the report that grounds each decision. This spec is the input for the design
lane, which turns it into clickable prototypes before any code is written.

Open questions are marked **[Q]** and collected in §10.

---

## 1. Goals

1. **Familiar at first sight.** Someone who uses chess.com's Game Review recognises it immediately:
   the same flow, class names, badge colours and coach-first reading order.
2. **More than chess.com and Chessigma combined**, without clutter. Extra depth is reached by
   expanding, not by stacking.
3. **The coach comment is never at the bottom of the screen.** Feedback sits beside the board and
   first in reading order. Controls may sit at the bottom; feedback may not (R6 §6.2, Apple HIG).
4. **Portrait and landscape are both native layouts** (§6).
5. **Every number is explainable**: each grade, accuracy and rating links to its documented method,
   and each insight links to its games.

---

## 2. Screens

The review has two states, as chess.com does (R1 §2–3):

1. **Summary**, shown first: the whole game at a glance, with a "Start review" call to action.
2. **Step-through**: move by move with the coach.

Besides the review: **Explore**, a free analysis board branched from any position, with a live
engine, opening explorer and tablebase, and the option to return to the review.

### 2.1 Summary

Top to bottom in the rail (landscape) or the page (portrait):

| # | Element | Details | Grounding |
| --- | --- | --- | --- |
| 1 | Coach one-liner | One sentence on how the game unfolded | R1 §2 |
| 2 | Eval graph | Full width, key-move dots in their class colour, click/drag to jump, **clock overlay** toggle | R1 §2, R4 B |
| 3 | Players + accuracy | Avatar, name, rating, accuracy per player; **phase accuracy** (opening / middlegame / endgame) below it | R1 §2, R2 rec 9, R3 §3.3 |
| 4 | Classification table | One row per class (§3), icon in the middle, count per player either side; rows are clickable and step through those moves | R1 §2 |
| 5 | Game rating | Estimated performance rating per player, labelled "estimate", with the method one click away | R1 §2, R3 §10.6 |
| 6 | Phase grades | Opening / middlegame / endgame, each shown as a class icon; hover shows the accuracy | R1 §2 |
| 7 | Time card | Three numbers: when time pressure started (ply), points lost under 10 s, time spent on trivial moves. Hidden with a reason when the game has no clock data | R4 B.5 |
| 8 | Key moments | Ordered list, each with its class icon, move and a 5-word gist; "Take the tour" starts the step-through at the first key move | R2 #16 |
| 9 | Opening report | Name + ECO, book depth (in moves), first deviation, first mistake at move N, eval when leaving theory | R2 rec 7 |
| 10 | Expandable extras | Principles checklist (8 principles, ± per side), conversion (winning positions kept, throws), "why the blunders happened" causes, tactics found and missed | R2 recs 3–6 |
| 11 | Start review | Primary green button, pinned at the bottom of the rail (it is a control) | R1 §2 |

### 2.2 Step-through

| Element | Behaviour | Grounding |
| --- | --- | --- |
| **Coach card** | Top of the rail (landscape) or directly above the board (portrait). Header: class badge + "`Nf3` is a mistake" + eval after the move (right-aligned). Body: 1–3 sentences (§4). Footer: action buttons. Collapsible to one line; it never overlays the board | R1 §3, §6; R6 A.1–A.2 |
| Coach actions (inside the card) | `Show` (play the continuation after your move, with its notation in the card), `Best` (play the best move, show "your score would have been …"), named visual buttons (`Show fork`, `Show lost piece`, `Show mate`, `Show idea`), `Retry` (only for Inaccuracy/Mistake/Miss/Blunder with a strictly better move; hint after a failed try), `Explore` | R1 §5, R3 §10.8 |
| Board | Class badge on the destination square; last-move highlight; arrows with chess.com's colour contract: green = better/good option, red = threat or loss, orange = main idea / forced line, blue = opponent's plan; the best-move arrow is a separate green arrow and can be toggled | R1 §4 |
| Eval bar | Flush to the board: right in landscape, left in portrait (chess.com app); location is a setting; mate shown as M#; correct accessibility values | R1 §3, R6 A, R7 |
| Eval graph | Under the board, board width; class dots; shared cursor with the board; **clock strip** (56 px) attached below it, collapsing to a 28 px sparkline in portrait | R6 A.1, R4 B.1 |
| Players + clocks | Above and below the board, clock right-aligned, clock at that ply | R6 A.1 |
| Move list | Landscape: two-column move pairs with class icons and a time column (think time and delta against the even-pace budget). Portrait: horizontal strip with arrows either side and an inline time badge | R1 §3, R4 B.2 |
| Controls | First / previous / next / last, play/pause autoplay, flip, `Next key move` (primary, far right); pinned at the bottom | R1 §3, R6 A |
| Keyboard | ← → moves, ↑ ↓ key moves, Home/End, `F` flip, `B` best, `R` retry, `Space` show/hide continuation, `E` explore; never captures keys while a text field has focus | R7 §2.6 |
| Read-aloud | Speaker toggle in the header; reads the coach card; narrated auto-advance with a stop control | R1 §7 |

### 2.3 Settings for the review (one panel, gear in the header)

Analysis depth (fast / deep / maximum, plus "Recompute analysis"); arrows (coach / best move / both
/ off); show class on board; highlight key moves for (me / opponent / both); show time spent per
move; eval bar location; coach avatar on/off; voice on/off; light/dark theme; class layers (§3.2).
Grounding: R1 §8, R2 §2.6.

---

## 3. Move classification

### 3.1 Visible classes

The same names, order and colour family as chess.com (R3 §1.2, bands confirmed in the ledger).
Icons are drawn SVG badges: a filled circle with a white glyph, never emoji. Each class has a
light-theme and a dark-theme colour (R3 §10.10).

| Class | Glyph | Colour | Criterion (EP = expected points, 0..1, mover's view) | Retry | Notes |
| --- | --- | --- | --- | --- | --- |
| Brilliant | `!!` | `#26C2A3` | Best or within 0.02 EP of best, **and** a sound piece sacrifice: a piece the move leaves en prise *now*, which the opponent can win by static exchange (§3.6), or material the engine's line never recovers; **and** not worse afterwards, **and** not already completely winning beforehand, **and** not already won by the second-best line; how generous the sacrifice test is depends on rating | no | Coach names the piece offered, the defender it pulls away and the capture that follows |
| Great | `!` | `#749BBF` | Within 0.02 of best **and** either the only good move (the next-best loses at least 0.10 EP) or it changes the outcome band (losing → equal, equal → winning). Never punished | no | "The only move" phrasing; best arrow shown |
| Best | star | `#81B64C` | The engine's first choice, or a move the same search scores identically (a transposition or an exactly equal alternative). No EP tie: chess.com defines Best as "the chess engine's top choice" (rules `openply-grading-3`) | no | Usually silent |
| Excellent | thumbs-up shape | `#81B64C` | Not the engine's move, loss ≤ 0.02. The loss is measured inside the engine's own multi-PV search when the move is among its lines (both scores from one search); otherwise it is at least the loss of the last line the engine kept, since it ranked below all of them | no | |
| Good | check | `#95B776` | 0.02 < loss ≤ 0.05 | no | |
| Book | book shape | `#D5A47D` | Position in the curated opening book (ECO-tagged) | no | Shows the opening name and line |
| Inaccuracy | `?!` | `#F7C631` | 0.05 < loss ≤ 0.10 | yes | |
| Mistake | `?` | `#DD7C2C` | 0.10 < loss ≤ 0.20 | yes | Key move |
| Miss | X | `#FF7769` | The opponent's previous move lost at least 0.10 EP, and this move gives back 70–140 % of that gain, or misses a forced mate or win. Checked before the loss bands | yes | Counted separately from Blunder; coach names the punishment that existed |
| Blunder | `??` | `#FA412D` | Loss > 0.20 | yes | Key move |
| Forced | arrow | greyed | Exactly one legal move | no | Excluded from accuracy, shown grey in the table |

Band edges: the published table overlaps at each edge (R3 §1.1). OpenPly uses "upper bound
inclusive" (as in the Criterion column) and documents it.

### 3.2 Optional layers (off by default, toggled in review settings)

- **Turning point** (R3's "Critical"): marks the moves where the game was decided; feeds the
  insights engine. Shown as a small marker, not as a 12th class.
- **Risky**: a move that scores well in the human/reference database but is dubious to the engine
  (R2 rec 14). Arrives later, once a reference database exists.
- **Custom labels (decided, Q1):** class names default to chess.com's. The user can rename any
  class in settings (for example Brilliant → "Sigma", Blunder → "Clown"). Labels are display text
  only: criteria, colours, counts and exports always use the canonical class id.

### 3.3 Grading rules that apply to every class

- The rating used for the curve and for Brilliant/Great/Miss generosity is part of the analysis
  stamp, so an old review stays reproducible (R3 §10.1).
- Precedence: Forced → Book → mate created / mate lost → Brilliant → Great → Miss → mate delayed /
  shortened → loss bands (§3.5). Each override records the band it replaced, so the coach can say
  "technically an inaccuracy, but …"; a mate rule that lands on the same band records nothing.
- **Benchmarked**: a fixed corpus of positions with expected classes runs in CI, reporting precision
  and the over-call rate per 1,000 moves for Brilliant, Great and Miss (R2 rec 13).
- **Shared fixtures** keep OpenPly (Rust) and OpenSkak (TypeScript) grading identically (PLAN §3.4).

### 3.4 Accuracy and rating

- **Accuracy (decided, Q3)**: the default is Lichess's published formula exactly, including its
  `+1` per-move term and the `(volatility-weighted + harmonic) / 2` aggregation (R3 §3.3). A setting
  switches to a **chess.com-style accuracy** built on expected points. chess.com does not publish
  CAPS2's maths (R3 §2), so this is a documented approximation from what is published (Expected
  Points per move, book counted as best), and its tooltip says so. Forced moves are excluded in
  both. Phase accuracies use the active method.
- **Retry** produces an adjusted accuracy next to the original, never replacing it (R1 §5).
- **Game rating**: an estimate per player, anchored to both players' ratings, using a documented
  formula (Chesskit's published shape as the starting point, R3 §10.6) and labelled "estimate".

### 3.5 Forced mates and decided positions (rules `openply-grading-2`, still current)

The win-percent curve clamps scores to ±10.00 and scores every mate at that ceiling, so beyond it
every move has an EP loss of 0. Left alone, a move that allows mate in one from −13.99 grades as
Best (found in a real game, 2026-11-24). These rules sit on top of the curve, mover's view, with
*before* = the engine's best line and *after* = the played move. None of them applies to the
engine's own first choice: if its move runs into a mate the next search finds, that is the engine's
horizon, not the player's error.

| Transition | Class | Source |
| --- | --- | --- |
| Not mated before, mated in 1–3 after | Blunder, whatever the evaluation before | OpenPly (the maintainer: allowing mate in one "is a blunder, very obviously not the best move") |
| Not mated before, mated in 4+ after | Inaccuracy from below −9.99, Mistake from below −7.00, else Blunder | Lichess `MateAdvice` (`MateCreated`) |
| Had a forced mate, no mate after | Inaccuracy while still above +9.99, Mistake above +7.00, else Miss | Lichess `MateLost` (which says Blunder where OpenPly says Miss, chess.com's class for a missed forced mate) |
| Still mating, slower than the best line | Excellent | OpenPly (Lichess leaves `MateDelayed` unjudged) |
| Still mated, sooner than the toughest defence | Excellent if one move sooner, Good if two or more | OpenPly |
| No mate involved, EP saturated, not the engine's move | Excellent at best (grading-3 has no EP tie at all, §3.1) | OpenPly |

Source for the Lichess rows: `lila/modules/tree/src/main/Advice.scala` (`MateSequence`,
`MateAdvice`), fetched 2026-11-24. Accuracy is unchanged: it keeps the clamped curve exactly as
Lichess computes it. Regression fixture: `spec/grading/real-mate-cases.json` (two real games, names
removed).

### 3.6 The sacrifice signal and missed brilliants (rules `openply-grading-5`)

**Why the PV walk was not enough.** Until `-3`, "a sacrifice" meant material that never comes back
along the engine's principal variation. That misses every *decoy*: in the kjsdiweh game White played
8.Qxd8+ and the review showed 8.Bxf7+ as the best move with no sacrifice at all, because the PV runs
`Bxf7+ Ke7 Qxd8+ Kxd8` and ends ahead. chess.com calls that move **Best, not Brilliant**: Black can
decline with Ke7 and the queen trade follows immediately, with no further idea. In the Berkcan game
the superficially similar 13.Bf7+ **is Brilliant**: after `...Ke7` White plays `Bh4+`, improving the
other bishop before taking the queen, and if the knight blocks, `Bd5` is safe because the rook still
guards the queen. The difference is the follow-up, not the shape of the offer.

**Live versus refuted decoys.** `sacrifice::decoy_refuted` reads the engine's PV: accepting the offer
is a real sacrifice; declining it and allowing the target capture immediately is not. A declined
decoy with a follow-up is live and can be Brilliant even when the player was already winning or the
second-best move also wins (the Berkcan case). A refuted decoy is neither Great nor Brilliant. The
`best_class` missed-opportunity field is deliberately **Brilliant only**: a counterfactual Great is
not a chess.com label and produced noise.

**The static signal.** A move sacrifices when, after it, one of the mover's pieces stands on a
square the move newly exposed and the opponent wins material by taking it, by static exchange
evaluation (SEE): the swap algorithm over *legal* captures, so pinned and illegal recaptures do not
count, with x-rays recomputed after every capture. `crates/openply-analysis/src/see.rs`; the domain
rule in `src/sacrifice.rs`. The amount given up is the largest such gain **net of what the move
captured**: `Qxd8+` captures a queen and offers a queen back (a trade, 0), `Bxf7+` takes a pawn and
offers a bishop (2).

| Knob | Value | Source |
| --- | --- | --- |
| Piece value scale | P1 N3 B3 R5 Q9, king excluded | the grading scale (§3.1) |
| A sacrifice needs | static gain ≥ the rating threshold, net of the move's capture | WintrChess `brilliant-move.ts` (`minimumMaterialLoss: 2`) |
| The offer must be new | the piece's square must not already have been en prise before the move | WintrChess ("moving a piece to safety cannot be brilliant") |
| Material en prise must not fall | sum of static gains after ≥ before | WintrChess |
| Desperado | the moved piece was trapped where it stood → not a sacrifice | WintrChess `isPieceTrapped` |
| Rating threshold | 2 below 2000, 3 at or above (unknown rating: 2) | chess.com's "more generous for newer players" + OpenPly's choice |
| A sound offer must have a refutation | decoy, mate or a winning capture after the opponent accepts; without one, only the PV walk can still qualify it | chess.com: "the piece must be sacrificed in a way that the opponent cannot just take it, or if they do, you gain an advantage" |
| Not already winning | EP before ≤ 0.95, **and** the second-best line < 0.95, **and** EP after ≥ 0.50 (or out of the losing band) | chess.com (R3 §1.1); WintrChess `important-move.ts` for the second-best test |
| PV walk | kept as a second signal, but only on top of a static offer | research/R3 |

**A lure that fails.** The same machinery explains the other half of the story in the chessigma case:
15.Bxf6+ is the failed version of a decoy (the opponent recaptures with `Nxf6` and the king on e7
plus the rook on h8 still guard d8, so `Qxd8` wins nothing). The coach says exactly that on any error
ply whose move took a piece, was recaptured, and left a defended prize: "It looked like a sacrifice,
but Nxf6 recaptures and the rook on h8 and the king on e7 still guard d8, so Qxd8+ cannot win the
queen."

**Missed brilliants.** When the played move is not the engine's first choice, the engine's choice is
graded too, as if it had been played, from the same stored evals (no extra search: its line *is* the
best-play score, so the move is best by construction). `PlyAnalysis::best_class` (serde default)
holds `brilliant` or `great` for that counterfactual and nothing else. The review surfaces it in four
places: the coach card states what the move would have done and why (`CoachNote::missed`, naming the
piece, the defender pulled away and the winning capture), the best-move arrow is drawn from the
coach note so it appears in coach mode too, the move list and the portrait strip mark the ply with
the class badge, and the summary line counts them per side ("Morphy had a brilliant in hand
(8.Bxf7+).").

**Calibration.** `crates/openply-analysis/tests/chesscom_reference.rs` replays every label in
`chesscom-reference-labels.json` and measures the over-call rate of Brilliant and Great per 1000
moves over every analysed move available: the reference games, the other real games in
`spec/grading/`, and a scratch copy of a real archive named by `OPENPLY_TEST_ARCHIVE`. Measured at
`openply-grading-5`, with the scratch archive copy included: **0.0 Brilliant and 64.5 Great per
1000** over 310 graded moves (nine games: six from `spec/grading`, three analysed games from the
archive copy), with every Brilliant the rule found listed by the test. The ceilings in the test are 20 and 120 per
1000. Every Brilliant the rule finds outside the reference cases is printed with its FEN, so a human
can judge it before the corpus grows.

---

## 4. The coach

Deterministic, templated, and specific. No LLM is required, and none is bundled (OpenSkak
decisions log). Structure per move (R1 §6, R2 rec 11):

1. **Header**: "`<SAN>` is a `<class>`" + eval after the move.
2. **Why**: one clause naming pieces and squares (threat allowed, piece lost, mate allowed, tactic
   missed, pawn structure damaged), taken from the engine PV and motif detection. A blunder also
   gets a **cause tag**: hung piece / one-move tactic / mate / endgame technique / other (R2 rec 3).
3. **Better**: what the better move was and what it achieved ("`Nh5` keeps the tension; your score
   would have been +0.4").
4. **Time** (when relevant): one clause, e.g. "played in 2 s with 4 minutes left" (R4 B.7).
5. **Deeper** (collapsed): threats, plan, piece activity, concepts (DecodeChess-style rows, R2 rec
   11).

Rules: the template set must be large enough that consecutive moves do not repeat sentences;
templates use the payload R7 found unused today (`pv`, `bestPv`, `clock`); every highlighted word
that names a square or piece draws its arrow on hover (R1 §4).

---

## 5. Time and the clock

From R4 §A and §B:

- **Time-control record**, not a triple: initial, increment, delay type, periods, the platform's own
  category stored as given (never re-derived when the API states it), and a FIDE label alongside
  it when they differ ("Rapid here; Classical under FIDE").
- **Categories**: chess.com bands on `initial + 40 × increment` (bullet < 3 min, blitz < 10 min,
  rapid ≥ 10 min, daily); Lichess on the same estimate with its own cut points; FIDE on
  `initial + 60 × increment`.
- **Per-move clock**: think time computed **per colour** (fixing OpenSkak's bias), increment
  handling, 0.1 s vs 1 s precision recorded.
- **Pressure bands** in absolute seconds with a control-aware floor, so 3+0 has a real scramble
  band.
- **Even-pace reference line** on the clock chart, so the curve can be read at a glance.
- **Daily/correspondence**: no clock analytics, shown with a reason.
- In the review: the clock strip under the graph, the time column in the move list, the time card
  in the summary, the time clause in the coach. The full time statistics live on the Time page
  (R4 §C).

---

## 6. Layout

R6 Appendix A is the starting point for the design lane.

- **Rail vs stack**: use the rail layout when `(width − 320) ≥ 420 and height ≥ 480`, otherwise
  stack. A width test, not an aspect-ratio test: a near-square window keeps the rail while the board
  can still be at least 420 px (R6 A.3).
- **Landscape**: board column (players and clocks above and below, eval bar flush right, graph +
  clock strip under it) | rail 320–380 px (coach card at the top, move list filling the middle,
  controls pinned at the bottom).
- **Portrait**: header (accuracy as a chip) → opponent and clock → **coach card**, capped at about
  26 % of the height with internal scroll, never overlaying the board → board with the eval bar on
  the left → own player and clock → thin graph → horizontal move strip → controls with `Next`
  bottom-right.
- **The board never resizes when the coach text changes length.** The coach card scrolls inside its
  own space.
- **Summary screen**: the same split; the summary content takes the rail (landscape) or the page
  below the board (portrait).

---

## 7. Visual language

- chess.com's visual family: dark default (`#302E2B` background, `#262522` surface, `#81B64C`
  primary green), the class colours above, board colours `#EEEED2` / `#769656` by default with
  board and piece themes selectable.
- Chessground for the board (shared with OpenSkak).
- One type scale, one spacing scale, one radius, defined as design tokens before any component is
  built.
- Motion: board moves animate; the coach card cross-fades; nothing bounces.
- No emoji anywhere; icons are a drawn SVG set.

---

## 8. Analysis timing

Decided (Q2): during-game analysis is a core OpenPly feature, kept for live games as an **opt-in
with a warning**.

1. **During-game analysis (opt-in, off by default).** OpenSkak relays the moves of a game in
   progress to OpenPly (`live.sealed`, PLAN §3.2). OpenPly analyses in the background and **returns
   nothing until the game has ended**: no eval, no best move, no arrow, no class, no sound, no
   progress figure that varies with the position. The sealed store is enforced in the Rust core, so
   no UI path can read it before `live.end`.
2. **The warning**, shown when the toggle is switched on and in its settings description, quotes
   chess.com's Fair Play Policy verbatim ("Do not use chess engines, software of any kind … or any
   tools that analyze positions during play" and "Do not perform any automated analysis or
   'blunder checking' of your games in progress"), states that enabling it is the user's own
   decision, and notes that games against chess.com's bots are explicitly exempt. Enabling it needs
   one explicit confirmation; there is no silent default.
3. **The analysis also starts the instant the game ends** whether or not the toggle is on, so users
   without it still get a fast review.
4. **Progressive review**: a fast pass makes the summary usable at once, and deeper passes refine it
   live while the user reads. Badges that change between passes animate their change, and a small
   indicator shows the depth reached.

---

## 9. OpenSkak's light review

OpenSkak keeps a smaller review for users without OpenPly. It uses the same class table, colours,
coach structure and layout rules (landscape in a tab, portrait at narrow widths) with fewer extras:
no principles, conversion or tactics collection, and the WASM engine at moderate depth. It is a
smaller version of the same design, not a different one.

---

## 10. Decisions (2026-11-23)

- **Q1** Sigma = Brilliant, Clown = Blunder: chess.com names by default, user-definable labels (§3.2).
- **Q2** During-game analysis stays for live games: opt-in, off by default, sealed, with a warning
  quoting the policy (§8).
- **Q3** Accuracy: Lichess by default, a chess.com-style expected-points accuracy as an option (§3.4).
- **Q4** The confirmed OpenSkak bugs are fixed now, on a branch.
