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
| 8 | Key moments | Ordered list, each with its class icon, move and a 5-word gist; "Take the tour" starts the step-through at the first key move and opens the key-moments guide (§2.3); "My moves" does so for the owner's moves when the settings stop at both sides. A note above the list says when the analysis is unfinished, running or partial | R2 #16 |
| 9 | Opening report | Name + ECO, book depth (in moves), first deviation, first mistake at move N, eval when leaving theory | R2 rec 7 |
| 10 | Expandable extras | Principles (8 rules in two phase groups, status and score per side, every violation a button to its ply; see `docs/principles.md`), conversion (winning positions kept, throws), "why the blunders happened" causes, tactics found and missed | R2 recs 3–6 |
| 11 | Start review | Primary green button, pinned at the bottom of the rail (it is a control) | R1 §2 |

The Principles extra replaces the old boolean checklist: it is produced by `crates/openply-principles` and carried in the review bundle. In the step-through, a move that broke a principle also shows a compact "Principle: ..." card at the top of the coach card, above the coach's own feedback (`docs/principles.md`, section Review).

### 2.2 Step-through

| Element | Behaviour | Grounding |
| --- | --- | --- |
| **Coach card** | Top of the rail (landscape) or directly above the board (portrait). Header: class badge + "`Nf3` is a mistake" + eval after the move (right-aligned). Body: 1–3 sentences (§4). Footer: action buttons. Collapsible to one line; it never overlays the board | R1 §3, §6; R6 A.1–A.2 |
| Coach actions (inside the card) | `Show` (play the continuation after your move, with its notation in the card), `Best` (play the best move, show "your score would have been …"), named visual buttons (`Show fork`, `Show lost piece`, `Show mate`, `Show idea`), `Retry` (only for Inaccuracy/Mistake/Miss/Blunder with a strictly better move; hint after a failed try), `Explore` | R1 §5, R3 §10.8 |
| Board | Class badge on the destination square; last-move highlight; arrows with chess.com's colour contract: green = better/good option, red = threat or loss, orange = main idea / forced line, blue = opponent's plan; the best-move arrow is a separate green arrow and can be toggled | R1 §4 |
| Eval bar | Flush to the board: left by default; the location is a setting (left, right, or auto: right in landscape, left in portrait); mate shown as M#; correct accessibility values | R1 §3, R6 A, R7 |
| Eval graph | Under the board, board width; class dots; shared cursor with the board; **clock strip** (56 px) attached below it, collapsing to a 28 px sparkline in portrait | R6 A.1, R4 B.1 |
| Players + clocks | Above and below the board, clock right-aligned, clock at that ply | R6 A.1 |
| Move list | Landscape: two-column move pairs with class icons and a time column (think time and delta against the even-pace budget). Portrait: horizontal strip with arrows either side and an inline time badge | R1 §3, R4 B.2 |
| Controls | First / previous / next / last, play/pause autoplay, flip, `Next key move` (primary, far right); pinned at the bottom | R1 §3, R6 A |
| Keyboard | ← → moves, ↑ ↓ key moves, Home/End, `F` flip, `B` best, `R` retry, `Space` show/hide continuation, `E` explore; never captures keys while a text field has focus | R7 §2.6 |
| Read-aloud | Speaker toggle in the header; reads the coach card with the system voice or a downloaded neural voice (Kokoro, Kitten, Piper; Settings → Voice); narrated auto-advance with a stop control. Right-click on selected text → Read aloud works on every screen, also with the toggle off | R1 §7 |

### 2.3 Settings for the review (one panel, gear in the header)

Analysis depth (fast / deep / maximum, plus "Recompute analysis"); arrows (coach / best move / both
/ off); arrow style, board colours and piece set on every board; move sounds (off by default) and their volume; show class on board; pause on chosen move types (my moves only / opponent / both); show time spent per
move; review layout and Analysis board layout (wide or classic); eval bar location; coach avatar on/off; voice on/off; light/dark theme; class layers (§3.2).
Next key move (↓), previous key move (↑), Tour and autoplay share the selected stops. Defaults are
Brilliant, Great, Mistake, Miss and Blunder for both sides. Tricky, Inaccuracy and Book end (the
last Book move) are optional. A ply meeting several criteria is visited once. Clear all types to
play through. Selecting a Summary row temporarily overrides both filters. The Tricky stop works
independently of the display layer.

The **key-moments guide** (`logic/guide.ts`, `ui/guideBar.ts`) shows the same stops as a list with the
position in it. Its side buttons override the side setting until it closes; they never move the
board. Everything in it is derived on each render from the current analysis, so a deeper pass changes
the list in place; only the chosen side and the moments seen this session are state. It shows stored
figures only: the mover's expected score before and after, and which move dropped the most (a tie at
the displayed precision names every move that shares it). It is hidden, and counts nothing as seen,
while grades are hidden.

Grounding: R1 §8, R2 §2.6.

---

## 3. Move classification

### 3.1 Visible classes

The same names, order and colour family as chess.com (R3 §1.2, bands confirmed in the ledger).
Icons are drawn SVG badges: a filled circle with a white glyph, never emoji. Each class has a
light-theme and a dark-theme colour (R3 §10.10).

| Class | Glyph | Colour | Criterion (EP = expected points, 0..1, mover's view) | Retry | Notes |
| --- | --- | --- | --- | --- | --- |
| Brilliant | `!!` | `#26C2A3` | Best or nearly best with a genuine piece offer, at least 0.46 EP afterwards and no decisive alternative (§3.6) | no | Name the offered piece and legal acceptance. Show a payoff only when verified |
| Great | `!` | `#749BBF` | The engine's first choice or a tie with it (§3.9) **and** one of: the only good move (the next-best loses at least 0.10 EP), a better outcome band than the next-best by at least 0.07, or the engine's first choice punishing a 0.20 error (§3.7). Excludes delivered checkmate, the king's only legal move out of check, moving a hanging piece to its only safe square (grading-18) and recaptures. Not from below 0.37 EP, not a capture that plainly wins material (except a find below 1000), not a routine check evasion (see the exceptions in §3.7), and not a decided position (>0.90 EP) whose second-best keeps the win (>0.83 EP). Never punished | no | Critical-only-move phrasing; best arrow shown |
| Best | star | `#81B64C` | The engine's first choice, or a tie with it on raw scores (§3.9). | no | Usually silent |
| Excellent | thumbs-up shape | `#81B64C` | Outside Best with a classification loss ≤ 0.02. The plain band compares before/after scores. Stored loss uses the played MultiPV line when available and otherwise the search after the move. | no | |
| Good | check | `#95B776` | 0.02 < loss ≤ 0.05 | no | |
| Book | book shape | `#D5A47D` | The positions before and after the move are both in the opening book (grading-16; until then only the one after), including unnamed positions in recorded lines (grading-12) and transpositions back into it (grading-15) and positions at least 35 tournament games reach (`master-book.txt`, grading-16), corrected by the positions Chess.com labels differently (`grading-book.txt`) | no | Shows the opening name and line |
| Inaccuracy | `?!` | `#F7C631` | 0.05 < loss ≤ 0.10 | yes | |
| Mistake | `?` | `#DD7C2C` | 0.10 < loss ≤ 0.20, a larger loss that costs no material, or two units shed in a lost position (§3.10) | yes | Key move |
| Miss | X | `#FF7769` | A chance let go, never a fresh error (§3.8): the opponent's previous move gave away ≥ 0.10 EP and left the mover at 0.35 EP or better, the move loses more than 0.10, **and** it costs at most 0.10 more than the gift (0.20 when no material goes). A forced mate let go has its own table (§3.5). A collapse with nothing to miss, or a move that does more harm than that, is graded by its loss. Checked before the loss bands | yes | Counted separately from Blunder; coach names the chance that was there (the mate, or the opponent's error) |
| Blunder | `??` | `#FA412D` | Loss > 0.20 that costs material (§3.10), or allowing mate from a position that was not lost | yes | Key move |
| Forced | arrow | greyed | Exactly one legal move | no | Excluded from accuracy, shown grey in the table |

Band edges: the published table overlaps at each edge (R3 §1.1). OpenPly uses "upper bound
inclusive" (as in the Criterion column) and documents it.

### 3.2 Optional layers (off by default, toggled in review settings)

- **Turning point** (R3's "Critical"): marks the moves where the game was decided; feeds the
  insights engine. Shown as a small marker, not as a 12th class.
- **Tricky (!?)** marks a Good move, Inaccuracy or Mistake with a single good response in the
  stored engine lines. The mover starts above 5% and below 95% display EP and retains more than
  5% against the best reply. Only one distinct reply is within 0.05 EP of best and the next-best
  costs at least 0.10 EP. The move list and board show a second badge, Summary counts these moves
  separately and the coach identifies the reply and whether it was played. Historical miss rates
  count replies other than that move in other archive games or cached Lichess Explorer results.
  No network lookup is triggered. This layer preserves the grade, accuracy and existing
  `risky_layer` preference.
- **Custom labels (decided, Q1):** class names default to chess.com's. The user can rename any
  class in settings (for example Brilliant → "Sigma", Blunder → "Clown"). Labels are display text
  only: criteria, colours, counts and exports always use the canonical class id.

### 3.3 Grading rules that apply to every class

- **The classification EP is not the Lichess win percentage** (rules `openply-grading-6`, §3.7):
  classes read a flatter-tailed, rating-conditioned curve fitted to chess.com's own labels.
  `PlyAnalysis::ep_before/ep_after` keep the Lichess curve for position display, conversion and
  Lichess accuracy. `PlyAnalysis::ep_loss` uses the tuned curve and prefers scores from
  the same MultiPV search. If the played move is absent, its loss is at least the loss of the
  last line. Since `openply-grading-15` it is also the loss that is graded. Neither
  accuracy method reads it since `openply-grading-19`. The search after the move decides instead when it finds the move
  more than 0.10 worse, or when a forced mate changed hands. See `graded_loss` in
  `openply-analysis/src/lib.rs`.
- The rating used for the curve and for Brilliant/Great/Miss generosity is part of the analysis
  stamp, so an old review stays reproducible (R3 §10.1).
- Precedence: Forced → Book → mate created → Brilliant → Great → Miss → mate lost / delayed /
  shortened (§3.5) → material (§3.10) → loss bands. Each override records the band it replaced, so the coach can say
  "technically an inaccuracy, but …"; a mate rule that lands on the same band records nothing.
- **Benchmarked**: a fixed corpus of positions with expected classes runs in CI, reporting precision
  and the over-call rate per 1,000 moves for Brilliant, Great and Miss (R2 rec 13).
- **Shared fixtures** keep OpenPly (Rust) and OpenSkak (TypeScript) grading identically (PLAN §3.4).

### 3.4 Accuracy and rating

- **Accuracy (decided, Q3)**: the default is Lichess's published formula exactly, including its
  `+1` per-move term and the `(volatility-weighted + harmonic) / 2` aggregation (R3 §3.3). A setting
  switches to a **chess.com-style accuracy**. chess.com does not publish CAPS2's maths (R3 §2), so
  this is a formula fitted to the accuracies of reviewed games ([report](accuracy-chesscom.md)):
  each move costs `200 * (1 - exp(-5 * win chance lost))` points, on a logistic win curve that is not
  the class curve, book and engine choices cost nothing and the costs are averaged. Its tooltip
  calls it an approximation. Forced moves are excluded in
  both. Phase accuracies use the active method.
- **Retry** produces an adjusted accuracy next to the original, never replacing it (R1 §5).
- **Game rating**: an estimate per player, anchored to both players' ratings, using a documented
  formula (Chesskit's published shape as the starting point, R3 §10.6) and labelled "estimate".

### 3.5 Forced mates and decided positions (rules `openply-grading-15`)

Chess.com does not price a forced mate by evaluation. Its labels follow a small table, so OpenPly
does too, on top of the curve. Mover's view: *before* is the engine's best line, *after* the played
move. No row applies to the engine's own first choice: if that runs into a mate the next search
finds, it is the engine's horizon, not the player's error.

| Transition (non-engine move) | Class |
| --- | --- |
| Chess.com score ≥ −150 before (about −130 for Stockfish), mated after (any distance), or a forced mate turned into being mated | Blunder |
| Below that, mated in 1-3 after | Mistake, however lost |
| Between −150 and −900 of Chess.com's cp before (Stockfish: about −130 to −520), mated in 4+ after | Inaccuracy |
| Below −900 of Chess.com's cp before, mated in 4+ after | Good |
| Had mate in 3 or less, no mate after | Miss, whatever remains |
| Had a longer mate, no mate after | Good while still winning (EP ≥ 0.85, just above +1.50), otherwise Miss |
| Still mating, slower than the best line | From mate in 1: Miss. From 2: Good one move slower, Miss beyond. From 3: Excellent one move slower, Good beyond. From 4+: Excellent |
| Still mated, sooner than the toughest defence | Inaccuracy when it becomes mate in 1 from 3 or more, or mate in 2 from 5 or more; otherwise Excellent |
| No mate involved, EP saturated, outside Best (§3.9) | Excellent at best |

The two rows for a mate that was let go match all 150 development labels and the slower mates all 206
up to mate in three. Until `-16` the two centipawn limits, read off Chess.com's evaluations, were
compared with Stockfish's. `spec/grading/mate-rules.json` pins the table for Review (Rust) and Your Mistakes
(TypeScript).

History: `openply-grading-2` ported Lichess's `MateAdvice`. `openply-grading-6` fitted chess.com's
labels, whose Miss and Blunder names turned out to be exchanged. `openply-grading-9` called walking
into mate from a position that was not lost a Blunder. Until `-15` a lost mate went through the loss
bands. The owner's standing requirement is kept: allowing mate in one is never Good, Excellent or Best.
Regression fixture: `spec/grading/real-mate-cases.json` (two real games, names removed).

### 3.6 Brilliant moves (`openply-grading-15`)

Chess.com [describes a Brilliant](https://support.chess.com/en/articles/8572705) as a best or
nearly best piece sacrifice that leaves the player in a playable position and matters to the
outcome. The following thresholds and exchange tests are OpenPly's interpretation. They use
only the board, game history and stored evaluations.

**What can the opponent take?** After the move, `see::exposure` finds the most profitable legal
capture of each piece. Static exchange evaluation (SEE) follows recaptures on the same square,
recomputing legal attackers after each capture. Values are pawn 1, knight or bishop 3, rook 5
and queen 9. Promotion gains the new piece's value less one, including during recaptures.
If a pawn promotes to a queen and is immediately lost, the exchange costs only a pawn.

`sacrifice::offered_by` examines the largest gain. The victim must be a piece, with at least
two units at risk after crediting promotion. Deduct material the move captured too. A queen
trade costs zero, a bishop for a pawn costs two, and a rook for a minor piece costs two.
The engine line can decline an offer, end mid-exchange or lose unrelated material later.
Its final material balance no longer determines the amount offered.

**Whose move created the danger?**

- In check, consider only the piece that moved. A king escaping a fork gets no credit for
  leaving another piece behind. A game-ending move permits no acceptance.
- A piece the opponent could already win, with no escape or equal trade, is a desperado. A pinned
  or cornered piece that is well protected is not (`openply-grading-20`). Check the original
  square of the offered piece. A direct offer can remove an attacker or save another piece.
  For a stationary offer, reject a drop in total exposure and reject a capture already
  available on the opponent's previous turn.
- Ignoring an existing threat requires the engine's literal first choice. Coni35's **17...Bg5**
  leaves the f5 bishop to Rxf5 and holds equality. **10.e5** in kjsdiweh leaves the c3 knight
  hanging as a second choice, so it remains Excellent.
- Replay acceptance. Mate in one takes priority. For a stationary offer, a profitable capture
  elsewhere that covers the deficit indicates a mutual attack. For a direct offer, taking
  more than the offered piece's face value elsewhere is a material win unless accepting
  actually removed the target's sole defender. Recheck that the target is undefended.
  Same-square recaptures are already included in SEE.

**Does the offer qualify?** A net cost of two qualifies at every rating. One unit qualifies
only with a losing capture (`capture_gain < 0`), for example a rook taking a pawn and then
being exchanged for a bishop. A pure pawn push cannot earn the grade for losing that pawn.
Rating still conditions the expected-points curve.

1. Require at least 0.46 classification EP after the move, even for the first choice.
2. Trust the root search's first choice if a fresh search scores it differently. For other
   moves require no mate transition and at most 0.05 EP loss, the inclusive Good boundary.
3. Remove the move from consideration. Compare the best remaining line with +900 cp, a queen.
   At or above that limit, another move wins decisively. Use PV2 for a played PV1 and PV1 for any other move. Without PV2, conservatively
   use PV1. This prevents a forced win found only by the sacrifice from excluding itself
   when a second line is available.
4. Grading-15 makes one exception to step 3. When the pre-move search reports two distinct
   moves that force mate, the fastest mate can qualify, including an exact tie. For PV1,
   PV2 must also be a positive mate. For any other move its own line must have the same
   positive mate distance as PV1. A slower mate, a centipawn evaluation at the mate ceiling,
   a single line or equal expected points alone cannot establish this exception. All offer,
   safety and quality tests still apply. The rule also applies to the unplayed first choice.
   The [development positions](../spec/grading/mating-sacrifices.json) cover both cases.
5. A decoy passes the same tests, except a declined deflection followed immediately by the
   target capture (or with no continuation recorded) discounts the offer so it grades neither
   Brilliant nor Great. Great retains its own 0.02 loss ceiling and critical-move tests.

**What the coach can prove.** A legal offer counts even if there is no immediate payoff
(`Idea::Sound`). Describe the piece and a possible acceptance. Claim mate only after a legal
mating continuation, and a deflection only when the defender actually abandons its target.
Keep the played and recommended continuations separate. For a non-book move with alternatives,
`best_class` reports an unplayed Brilliant first choice from the same root search. It requires
no extra engine call.

The [reference fixtures](../spec/grading/chesscom-reference-labels.json) distinguish quoted
observations from OpenPly targets. In kjsdiweh, **8.Qxd8+** is still a Miss, and **8.Bxf7+**
stays Best because **8...Ke7** declines the bishop into an immediate **9.Qxd8+**, matching
Chess.com's label. In the Chessigma game, **13.Bf7+** scores +9.38 but **13.Nb5** already scores
+9.04. OpenPly gives Best, while Chessigma's recorded Brilliant stays separate from Chess.com
parity. On **15.Bxf6+ Nxf6**, d8 remains defended and the move offers no net material.

See the [grading-14 experiment](grading-brilliant.md), [grading-15 rule audit](grading-15-brilliant.md)
and [all-class benchmark](grading-parity.md)
for diagnostic counts, limitations and the held-out results.

### 3.7 The grading-6 fit against chess.com's own labels

**Data.** `github.com/Dash1971/open-brilly-finder` (AGPL-3.0, upstream revision `59cab58a`): 77,696
chess.com Game Review labels from 1,005 games together with chess.com's own evaluation after each
move and of its preferred move. The joined table `moves-with-context.csv.gz` (SHA-256
`6edaf4f9034fd21824059c9873203e3ea8754b4866a784597689edfef8423c22`; the unjoined export is
`a8976aa6…d33c0`) adds ratings, SAN and the position before each move. It is **not committed**; the
refit reads it by path (`OPENPLY_OBF_CSV` or `--obf`). The players are strong (mover Elo median
2878, only 92 rows under 1500; 57 % bullet), so the table fits the curve shape, the mate zones and
the Great/Miss/Brilliant conditions, and says nothing about low ratings. Reproduce every number
below with `python crates/openply-analysis/tools/obf_evidence.py` (stdlib only).

**Method.** Games are split 80/20 by a hash of the game id; every figure below is also reported on
the held-out 20 %. "Table agreement" is over the classes that need only the two evaluations (Best,
Excellent, Good, Inaccuracy, Mistake, Blunder, Miss; 62,854 + 1,638 moves): the classifier is run on
`MoveFacts` built from the row (`parity_sweep --obf`). Great, Brilliant, Book and Forced need a
second-best line, a sacrifice or the opening book that the table lacks.

| Rule set | Table, train | Table, held out | spec/parity (owner's 763 / 670 game) |
| --- | --- | --- | --- |
| `grading-5` curve (Lichess, clamp ±1000), new mate and Miss rules | 73.2 % | 73.4 % | 68.9 % |
| One logistic, scale 130 cp, no tail | 87.5 % | 87.8 % | 68.9 % |
| `grading-6` (two-logistic curve, rating term) | **89.0 %** | **89.4 %** | **72.1 % (44/61)** |

(`grading-5` itself scored 65.6 % = 40/61 on spec/parity.) Recall per chess.com class on the held-out
games: Best 100 %, Excellent 98.7 %, Good 89.1 %, Inaccuracy 82.9 %, Miss 72.5 %, Mistake 49.4 %,
Blunder 29.4 %. The Mistake/Blunder confusion is not curve-shaped: chess.com labels 1,000+ moves
Mistake from lost positions (−6 to −15 pawns, 20-250 cp lost) that sit next to identical
Excellent moves, and no feature in the table (cp, ply, capture, check, depth, piece, reply) separates
them, so 89 % is close to the ceiling a per-move rule can reach here (a free monotone EP curve fitted
to maximise agreement reaches 91-92 % on the same labels).

**The curve (grading-6 to grading-15; §3.9 has the current one).** `EP = 0.85 · L(cp / s) + 0.15 · L(cp / 3300)`, `L` the logistic, `s = 125 cp` for a
player rated 2300 or more, a forced mate = ±7000 cp, no clamp. The 125 cp core is what the published
bands imply near equality (0.02 EP at about 11 cp, 0.05 at 29, 0.10 at 58, in the table's balanced
positions); the 3300 cp tail is what keeps a decided position priced (from +9 and above chess.com's Good moves
lose 470-690 cp, and a logistic cannot tell +9 from +13). A single
logistic saturates and scores 87.5 %. Alternatives tried: Lichess's curve (73 %), logistic with
clamp, power and asinh shapes (83-84 %). The previously reported free-form, many-knot monotone fit
reaches 91-92 %; the small, reproducible monotone-table experiment below did not match that and was
rejected.

**Rating.** The table spans 2300-3500 and prefers one curve throughout (best scale 123 in every
rating bucket), so the rating term is anchored at 2300: `scale · exp(0.07 · max(0, 2300 − rating) /
100)`. **`openply-grading-15` uses 0.035**, chosen on reviewed games between players rated 368 to 1207
([report](grading-15-weak-classes.md)), and **`openply-grading-16` uses 0.05** ([report](grading-16.md)), applied
to Stockfish's score before the conversion to Chess.com's;
the rest of this paragraph and the review below record why 0.07
was chosen before. The slope is **not** fitted on this table. Conditioning below the public table's 2300-3500
range is an **extrapolation**, not a validated low-rating fit. The heuristic 0.07 slope was previously
chosen from chess.com's statement that the same eval costs a weaker player less and R9's +1000 /
+2000 Elo experiment. The owner's 763 / 670 game is only a separate domain sanity check, never a
fitting or model-selection set: it sits at 0.07-0.09 (44/61 there, 43/61 at 0-0.05, 42/61 at 0.06
and 0.10, 40/61 at 0.12; `parity_sweep --grid rating_scale_per_100=...`). One game cannot validate
the slope; that needs a corpus of 600-1200 rated games. One 475 / 455 review with Chess.com's own losses
has since given 0.036-0.061 ([report](grading-16.md#more-reviews-found-afterwards)).
`engine_cp_scale` (default 1) converts a local engine's centipawns to chess.com's; R9 §4.6 measured
a slope of 1.68 on 4,251 tactical positions, but the parity plateau is flat from 0.6 to 1.3 and no
default was justified.

**Rating-term review and the 5...b5 mechanism (grading-8).** The term was introduced by commit
`918abfe` from the R9 community PGN-rating experiment, not fitted on the public label table. R10's
accuracy residual is a different, per-game signal and does not identify the label-curve slope. The
only low-rated chess.com-labelled checks available locally give these exact agreements (the public
subset is only five games and excludes Great, Brilliant, Book and Forced):

| `rating_scale_per_100` | Owner 763/670 game, 61 plies | Public sub-1500 rows, 75 eligible of 92 | Public table, train | Public table, held out |
| --- | ---: | ---: | ---: | ---: |
| 0.00 | 42 | **59** | **89.06 %** | 89.41 % |
| 0.03 | 42 | 55 | 89.04 % | 89.41 % |
| 0.05 | 42 | 51 | 89.03 % | 89.41 % |
| 0.06 | 43 | 51 | not swept | not swept |
| 0.07 (shipped) | **45** | 50 | 89.02 % | 89.41 % |
| 0.08 | **45** | 47 | not swept | not swept |
| 0.10 | 42 | 46 | 89.01 % | 89.41 % |

The 32 records in `owner-reviewed.jsonl.gz` and the 486 phase-2 corpus games have per-game accuracy
only and carry no per-move classes; the sole `labels.json` anywhere under that data directory is
empty, so they cannot answer this question. The small public subset favours removing the term, but the only end-to-end fixture
with local MultiPV lines, opening Book and the Great/Miss special rules favours keeping it by three
plies. Removing it would drop the committed `chesscom_parity` ratchet from 45/61 to 42/61, while the
full public table moves by only 0.04 percentage points. The evidence is therefore mixed and too
small to validate a replacement: **0.07 stays provisionally**, with no claim that it is a fitted
low-rating slope. A genuinely stratified per-move corpus is still needed.

For chesscom:187357701396 at rating 674, the factor is `exp(0.07 · (2300 − 674) / 100) = 3.121145`.
For 5...b5 the engine scores are −34 → −220 cp. Lichess display EP is 0.468743 → 0.307878, a
**0.1608649** loss; classification EP is 0.481369 → 0.382449, a **0.0989204** loss, just inside
Inaccuracy. With the rating slope set to zero, classification loss is **0.2448947**, EP after is
0.197273, and the grading-6..8 Miss rule (loss ≥0.20 and EP after ≤0.30) applied; under grading-9
it is a Blunder, as nothing was there to miss. Thus the label was
not produced by the displayed 16.1 %: it was produced by the rating-conditioned 9.892 %. Grading-8
stores and displays that classification loss, so the UI now shows **9.9 % / Inaccuracy** for this
move instead of the contradictory **16.1 % / Inaccuracy**. The exact position and both outcomes
are pinned in `crates/openply-analysis/src/lib.rs`.

**Great.** Always the engine's move (3,686 of 3,686), almost never below −80 cp (1st
percentile −81, 5th −61), and almost never a recapture (6 Greats in 3,027 engine-best recaptures at −80
cp or better, against 3,581 in 21,503 other moves). `great_min_ep = 0.37` (≈ −80 cp) and the recapture
gate implement the two exact facts.

**Only moves (grading-7).** The 77,696-row table has no second-best line, so a deterministic local
sample measured 96 Greats and 96 distinct eval-matched Best controls with Stockfish at depth 18,
MultiPV 3 and two threads. The best-to-second gap medians are **195.5 cp / 0.207 EP for Great** and
**18.0 cp / 0.018 EP for Best**. Of those 192 rows, 94 clear the existing 0.10 EP only-good gap
(71 Great, 23 Best); the confusion below is over exactly those 94 rows. The full-table columns are
all engine-best Great/Best rows, included to separate corpus-wide facts from the unique-good subset.

| Feature | Full Great | Full Best | Unique Great | Unique Best |
| --- | ---: | ---: | ---: | ---: |
| Rows | 3,686 | 29,649 | 71 | 23 |
| Legal moves, median | 35 | 33 | 34 | 37 |
| In check before | 8.4 % | 9.5 % | 12.7 % | 4.3 % |
| Recapture | 0.2 % | 15.4 % | 0 % | 52.2 % |
| Capture | 17.0 % | 33.3 % | 23.9 % | 87.0 % |
| Positive SEE | 6.0 % | 26.0 % | 9.9 % | 73.9 % |
| SEE ≥3 | 1.5 % | 13.5 % | 4.2 % | 47.8 % |
| Eval ≥ +900 cp (full) / EP before ≥0.90 (unique) | 4.8 % | 9.6 % | 29.6 % | 26.1 % |
| Mover Elo, median | 2886 | 2914 | 2485 | 2906 |
| EP before, median | — | — | 0.603 | 0.710 |
| EP second-best, median | — | — | 0.313 | 0.186 |

A blanket check-evasion exclusion is wrong (it loses seven true Greats to remove one false positive
in this sample), and a high-eval cap alone does not separate the classes. Grading-7 therefore excludes
only the routine cases: check evasions with **at least four legal replies, EP before <0.80 and SEE ≤1**;
queen-winning captures (**SEE ≥9**); and decided positions with **EP before >0.80 and second-best
>0.50 EP**. A high-eval move whose alternatives are losing remains Great, and the queen threshold
preserves the hand-confirmed Bxh8 (SEE +5) Great. One legal move was already Forced, and the old
recapture and 0.37 EP floor remain.

| Unique-good confusion | TP Great | FN Great | FP Great | TN Best | Sensitivity | Specificity | Balanced accuracy |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| grading-6 only-move rule | 69 | 2 | 11 | 12 | 97.2 % | 52.2 % | 74.7 % |
| grading-7 exclusions | 57 | 14 | 6 | 17 | 80.3 % | 73.9 % | **77.1 %** |

Raw accuracy falls from 86.2 % to 78.7 % because the enriched sample is 71/23 Great/Best; balanced
accuracy is the selection metric. False Greats fall from 11 to 6 while 12 true Greats become Best,
so this is a precision/recall trade-off rather than a claim of solved parity.
`crates/openply-analysis/tests/great_only_move_corpus.rs` replays the anonymised 94-row fixture and
ratchets balanced accuracy ≥0.77, at most six false Greats and at least 17 true Bests. On spec/parity,
Kb1 becomes Best: overall agreement improves **44/61 (72.1 %) → 45/61 (73.8 %)**, Best recall
18/21 → 19/21, while Great recall stays 3/4. Rxf5+ remains Best locally (second-best only 0.09 EP
worse). The local sample is enriched, strong-player and not corpus-proportional; it supports these
gates, not a low-rating or population-wide recall claim. On the 60-game reference plus scratch-archive
corpus, Great over-calls fall **41.8 → 31.6 per 1,000 moves** (135 → 102 of 3,229), with Brilliant
unchanged at 3.1. The Best coach text now names a check evasion and its balancing defence without
calling it Great.

**Great in grading-15.** The labels of the development games led to these changes, in
`grade::is_great`:

| Rule | Knob | Default |
| --- | --- | --- |
| The engine's first choice after an error of at least this much is Great... | `great_punish_min_gift_ep` | 0.20 |
| ...if it beats the runner-up by this much | `great_punish_gap_ep` | 0.02 |
| ...and the position is worth between these two | `great_punish_min_ep`, `great_punish_max_ep` | 0.60, 0.999 |
| A change of outcome band needs this gap to the runner-up | `great_band_change_gap_ep` | 0.07 |
| Above 0.90 EP, a runner-up above this keeps the win: Best | `great_decided_alternative_ep` | 0.83 |
| A capture winning this much by static exchange is plain to see: Best (was 9) | `great_obvious_capture_min` | 1 |
| Below this rating such a capture is a find after an opponent's 0.10 error... | `beginner_below_rating` | 1000 |
| ...or when it wins this much | `beginner_find_gain` | 5 |

Above 0.90 EP, a king step out of check with fewer than four legal moves is Best, with the grading-18
exception below.

**Great in grading-17.** Below 0.90 EP, an evasion with at least four legal replies can be Great when
it is the engine's first choice, another king move is legal and the runner-up loses more than
`great_check_save_gap_ep` (0.20). The king's only legal move out of check and delivered checkmate are
never Great. See the [report](grading-17.md).

**Great in grading-18.** The same three conditions lift the exclusion of king steps above 0.90 EP with
fewer than four legal replies. Moving a hanging piece is never Great when only one of its moves loses
nothing to a capture by static exchange (`see::only_safe_escape`). The piece hangs if the
opponent could win material by taking it with the move. A trade that covers the recapture counts as
safe, a pawn lost en passant does not, and evasions of check are left to their own rules. See the
[report](grading-18.md).

**Brilliant (grading-6, superseded by §3.6).** Always the engine's move, never below −17 cp: the not-worse floor is EP 0.46, a strict
test (the earlier "or not in the losing band" alternative let 0.35 through). A quarter of chess.com's
Brilliants are played above +9.5, so the "not completely winning" gate stays a decoy-aware rule rather
than a cap; the over-call ceilings in `chesscom_reference.rs` still hold (4.5 Brilliant, 45.2 Great
per 1000 on the reference corpus).

**Miss (superseded by §3.8).** 1,638 labels, never the engine's move, mostly (72 %) after a move that was *not* a Mistake, Blunder or Miss,
82 % landing in a losing position. Grid search over (loss, EP after, EP before) on the table puts the
rule at loss ≥ 0.20 and EP after ≤ 0.30 with no condition on EP before: Miss is a collapse into a
lost position. The WintrChess give-back test (opponent lost ≥ 0.10, move gives back 70-140 %) is
kept behind `miss_give_back_enabled` and off: it explains few of chess.com's Misses. A throw-away of
a forced mate into a clearly worse position is a Blunder in chess.com's labels (15 of 15 below −600
cp), so the Miss rule skips it (`MateChange::Lost`).

**Best by raw score (grading-6, revisited in §3.9).** chess.com calls Bc4 (825 cp, engine line 816) Best, but a raw "played ≥
engine" tie (`best_raw_tolerance_cp`, off) fixes one ply of spec/parity and breaks another (exd4,
Excellent in chess.com's review): net zero, so it stayed off until
grading-16 (§3.9).

**What did not move in the grading-6 fit.** Brilliant/Great over-call ceilings, the former 8.Bxf7+ / 13.Bf7+ targets
(revised in §3.6), Lichess accuracy and `PlyAnalysis` shape stayed fixed. The classification curve above is
unchanged in grading-7; grading-7 bumped `RULES_VERSION` for the Great exclusions above. Grading-8
changes only the stored/displayed loss described above and leaves those label rules and the curve
unchanged.

**Refit.** `cargo run -p openply-analysis --release --example parity_sweep -- --obf
<moves-with-context.csv.gz> --grid rating_scale_per_100=0.04,0.05,0.06 --grid good_max_ep=0.04,0.05 --top 8
--detail --plies`. Without `--obf` it grades only `spec/parity` (or `OPENPLY_PARITY_DIR`); `--knobs`
lists every knob. A larger owner-labelled folder dropped in `spec/parity/<slug>/` is picked up
automatically and refits the rating term.

**Rejected small monotone-table experiment (grading-6 remains the default).** Run
`PYTHONDONTWRITEBYTECODE=1 python crates/openply-analysis/tools/fit_parity_curve.py`. The stdlib-only
script checks the pinned SHA-256, reproduces the Rust grading-6 per-class baseline exactly, uses the
same FNV-1a `game_hash % 5 == 0` held-out games as `parity_sweep`, and coordinate-ascends symmetric
piecewise-linear EP knots. Three fixed knot layouts are fitted and selected by training agreement
only. Held-out games are scored after selection; `spec/parity` is used only as the separate final
low-rating sanity check, never to choose knots or knobs.

| Curve | Table, train | Table, held out | spec/parity sanity check | Decision |
| --- | --- | --- | --- | --- |
| grading-6 baseline | 89.02 % (46,398/52,118) | 89.41 % (11,064/12,374) | 72.1 % (44/61) | current |
| Small monotone table, tail also fitted | 89.70 % (46,748/52,118) | **90.10 %** (11,149/12,374; +0.69 pp) | 72.1 % (44/61) | **Reject:** forced-mate golden regresses |
| Same fit with the >=400 cp tail fixed to grading-6 | 88.71 % (46,235/52,118) | 89.11 % (11,027/12,374; −0.30 pp) | not run: public gate failed | **Reject:** held-out agreement falls |

The tail-fitted candidate clears the +0.5 pp public threshold and does not lower the owner's game,
but it changes the preserved forced-mate transition to +700 cp from **Inaccuracy** to **Good**
(`grade::tests::giving_up_a_forced_mate_is_graded_by_what_is_left`), so it is not adoptable. Preserving
the decided-position tail avoids that regression but loses held-out accuracy. `RULES_VERSION`, the
shipped curve and `MIN_AGREEMENT` therefore stay unchanged. The candidate only moves held-out
Mistake/Blunder recall from 49.4 %/29.4 % to 50.4 %/32.6 %: the curve does not fix the underlying
class-confusion problem. This small-table result also does not reproduce the reported 91-92 %
free-form fit; no ML model was fitted in this lane, and no richer-model generalisation claim is made.

### 3.8 Miss means a missed chance (rules `openply-grading-9`)

`grading-6` through `-8` copied chess.com's labels: any loss ≥ 0.20 that landed at or below 0.30 EP
was a Miss, and so was walking into mate from a position that was not lost. That matched chess.com
(Miss recall 72.5 %), but it named blunders as misses: in the owner's game, 20.Qe3 from a winning
position allowed Qh2# and was labelled Miss, with the coach saying only that it "falls short of
what the engine found". chess.com's own definition is narrower: "fail to capitalize on your
opponent's mistake" (R3 §1.2). The labels seemed not to follow it (72 % of the table's Misses
follow no opponent error), so `grading-9` follows the definition. That gap was a decoding error:
the open-brilly-finder table has Miss and Blunder exchanged (`spec/grading/README.md`, "Miss and
Blunder in open-brilly-finder"). With the names corrected, chess.com's labels agree with
`grading-9`, and every Miss or Blunder count quoted from the table in §3.5 and §3.7 reads with the
two classes swapped.

A Miss is an omission, never a fresh error. All of these hold (`grade::is_miss`, revised in
`openply-grading-15`; a forced mate let go follows §3.5):

| Condition | Knob | Default |
| --- | --- | --- |
| A chance existed: the opponent's previous move lost at least this much | `miss_min_opponent_loss_ep` | 0.10 |
| The mover was not lost even after that error | `losing_below_ep` | 0.35 |
| The move lost more than this (exclusive, so Mistake-sized or worse: exactly 0.10 is an Inaccuracy) | `miss_min_loss_ep` | 0.10 |
| It costs no more than the gift plus this | `miss_overshoot_max_ep` | 0.20 |
| The same when the move also sheds material (§3.10) | `miss_overshoot_material_ep` | 0.10 |
| Not the engine's own move, and not a move that walks into mate | | |

Everything else is graded by its loss band. A collapse with nothing to miss, a move that gives back
more than the gift (equal → opponent's error → you hang a piece and stand worse than before), and
any mate walked into from a position that was not lost are Blunders (or Mistakes, by size).
`miss_on_missed_win` (off) also counts a thrown-away decisive advantage without a forced mate as a
chance. On the corrected label table it does not help (89.59 % training agreement either way at
every `decisive_ep` 0.80-0.95 and `missed_win_ep_after` 0.60-0.80 tried): chess.com labels most of
those drops Mistake, so it stays off.

Effect on parity: the committed chess.com game is unchanged (45/61; its one chess.com Miss was
already graded Mistake). On the corrected label table (`parity_sweep --obf`, 2026-12-19, which
also fixed the sweep's opponent loss, previously always 0), `grading-13` agrees on 89.59 % of
training and 89.95 % of held-out moves; Miss recall is 47.1 % and Blunder 81.4 % on training.

The coach follows the class: a Miss names the chance (the mate, or that the opponent's last move left
something to punish); a move that allows mate in one names the mate (`this allows Qh2#, which is
mate.`) and, from a winning position, says the win was thrown away, whatever an older stored label
says.

---

### 3.9 Candidate explanations and retries

The curve is measured, not fitted to OpenPly's grades (grading-16, [report](grading-16.md)). The
open-brilly-finder table shows Chess.com's own evaluations next to its labels, and with those the
published bands and one curve reproduce 99% of Excellent, Good, Inaccuracy and the larger losses.
`crates/openply-analysis/src/chesscom.rs` holds two tables: that curve, and the conversion from
Stockfish's centipawns to the ones Chess.com shows, which read up to about twice as large for a
clear advantage. `tools/openply-parity/tools/chesscom_curve.py` derives both.

Rating conditioning is 0.05. It divides Stockfish's score before the conversion, so the whole curve
flattens for a weaker player. The bands are the inclusive 0.02 / 0.05 / 0.10 / 0.20 everywhere.

Best is the engine's choice or a move that ties with it: identical in the same search, at least as
good in the search after the move, or within 10 cp in both. Mates tie only when identical, except
that a move that gives checkmate is always Best (`openply-grading-20`). Grading-15
rejected a similar 8 cp rule because it failed the calibration floor on its own; the complete
grading-16 set passes it.

In the real 448-rated fixture, 12.Nxd5+ forces mate in 10. After 12.Bxd5 White still
has +19.11, so the mate table (§3.5) calls the move Good.

Why Not and Your Mistakes use the same plain bands and rating curve as Review. A
single cached search can establish a tie.
Why Not keeps its displayed point comparisons on the display curve and uses the
classification curve for the label and refutation. Only the literal top move gets
the top-choice arrow. Review can override the plain band with Book, Forced, Brilliant,
Great, Miss or mate rules. Retries reuse the original and best-move grades and
check improvement against stored loss. Retries use the same mate table as Review. A retry allowing mate in one from −13.99 is a Mistake,
even though Why Not's plain band is Excellent.

See the [grading-16 report](grading-16.md) and the earlier
[grading-15 experiments](grading-15.md).

### 3.10 Material behind a loss (rules `openply-grading-15` to `-18`)

Evaluation alone cannot tell a Blunder from a Mistake. `material::shed` plays the move and the
engine's reply, follows the line for at most seven plies until no exchange is pending, and returns
the net pawn units the mover is down. `grade::material_class` applies it after the special rules:

| Position before | Loss | Material shed | Class |
| --- | --- | --- | --- |
| any | > 0.20 | none | Mistake |
| any | > 0.20 | at least 1 unit, or no reply line stored | Blunder |
| lost (EP < 0.05) | any, if the score falls by 60 cp or more | at least 2 units | Mistake |
| losing (EP < 0.35) | > 0.05 | at least 2 units | Mistake |

The last two rows apply from 1000 up. Knobs: `blunder_min_material`, `shed_max_ep`,
`shed_min_material`, `shed_min_loss_ep`, `shed_min_loss_cp`, `shed_losing_min_loss_ep`. Results are in the
[weak-class report](grading-15-weak-classes.md).

Since grading-18 a loss above 0.20 counts as shedding nothing when it costs exactly one unit and the
engine's reply and the answer to it are both quiet: no capture, check or promotion. Such a move is a
Mistake, or a Miss within the allowance for losses without material (§3.8). The reply must be the
engine's first choice, and a line shorter than those two moves changes nothing. See the
[report](grading-18.md).

The loss itself is measured twice when the reply was the engine's first choice: after the move and
after that reply. The grade uses the mean. The search before the opponent's move counts for a fifth
of the starting value when it scored that move ([report](grading-17-errors.md)).

## 4. The coach

Deterministic, templated, and specific. No LLM is required, and none is bundled (OpenSkak
decisions log). Structure per move (R1 §6, R2 rec 11):

1. **Header**: "`<SAN>` is a `<class>`" + eval after the move.
2. **Why**: one clause naming pieces and squares (threat allowed, piece lost, mate allowed, tactic
   missed, pawn structure damaged), taken from the engine PV and motif detection. A blunder also
   gets a **cause tag** (R2 rec 3), read from the stored refutation without a new search
   (`crates/openply-analysis/src/cause.rs`). Mate allowed and an undefended piece taken at once come
   first, unless taking it only evens out what the move had just captured. Otherwise the first reply that wins the exchange or more decides, or the first that wins a
   pawn: promotion / miscounted exchange / hung piece / dropped pawn (endgame technique in an
   endgame). A piece that falls later is named by the move that set it up: fork / discovered attack /
   removed defender / pin or skewer / trapped piece, else a tactical sequence. *Other* is left for a
   line too short to read or without a material loss. An analysis stored with *Other* is read again
   from its own lines when it is loaded; the last move of a game has no stored reply and keeps it.
   A move that **delivers checkmate** says why it is mate, read off the final position
   (`crates/openply-coach/src/mate.rs`): what stops the king taking the checker ("The king on g1
   cannot take the queen on h2, because the bishop on c7 protects it"), which defender could have
   taken or blocked but is pinned (and by what), and what covers each square the king could have
   run to, or which of its own pieces stand there. The guard and the covering pieces get orange
   arrows. A position the module cannot account for keeps the plain mate sentence.
   The explanation opens with the **named pattern** when the mate fits one
   (`crates/openply-coach/src/mate_patterns.rs`, tested in both colours and on both wings): the
   opening traps (Fool's, Scholar's, Légal's), the basic endgame mates (king and queen, box mate,
   two bishops, bishop and knight, two knights, Stamma's), and the middlegame patterns: back rank,
   ladder, Opera, epaulette, swallow's tail, dovetail, Cozio's, Damiano's, Damiano's bishop, Lolli's,
   Max Lange's, support (kiss of death), kill box, triangle, railroad, blind swine, Anderssen's,
   Mayet's, smothered, Philidor's Legacy, Arabian, corner, Anastasia's, hook, suffocation, Vuković's,
   double knight, rainbow, Boden's (crossing diagonals), double bishop (parallel diagonals),
   Greco's, Morphy's, Pillsbury's, Blackburne's, Balestra, Réti's, David and Goliath. Tests run most
   specific first. Philidor's Legacy and the railroad mate also read the two moves before the mate.
   How the move delivered the mate gets its own sentence: castling, en passant, underpromotion,
   double check or a discovered check.
3. **Better**: what the better move was and what it achieved ("`Nh5` keeps the tension; your score
   would have been +0.4").
4. **Time** (when relevant): one clause, e.g. "played in 2 s with 4 minutes left" (R4 B.7).
5. **Deeper** (collapsed): threats, plan, piece activity, concepts (DecodeChess-style rows, R2 rec
   11).

Rules: the template set must be large enough that consecutive moves do not repeat sentences: at least
ten phrasings per shared pool, eight per personality pool and four per board fact, chosen from a hash of
the game id so two games do not open with the same lines;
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
- **Landscape**: board column (players and clocks above and below, eval bar flush left by default, graph +
  clock strip under it) | rail 320–440 px (coach card at the top, move list filling the middle,
  controls pinned at the bottom).
- **Move list column**: when a rail of at least 320 px and a list of at least 300 px both fit beside
  the full-size board, the move list gets its own full-height column (300–380 px) on the far right
  and the coach card takes its place in the rail. The board never shrinks for it. With a pinned board, or
  without the room, the list stays in the rail. "Why this grade?" starts open while the list has its
  own column. **Settings → Review layout → Classic** keeps the list in the rail and that panel closed.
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

---

## Owner identity and library results

Linked accounts carry `is_owner`. Accounts from the old schema migrate as owned; the accounts
screen's **This is me** toggle edits the flag. Linking from that screen opts a new account in, while
a direct sync of a previously unknown username leaves it non-owned so scouting an opponent does not
turn their games into the user's games.

A game's owner side is derived at query time from its platform and player names against owned
accounts on the **same platform**, case-insensitively: White, Black, Both, or Neither. Unknown and
over-the-board platforms never match. PGN `Site`/`Link` headers supply the platform when present.
The stored import-time `games.user_color` is only a legacy hint, not the authority (practice
games are the exception: their stored colour names the player who practised). The public
`user_color` remains `Some` only for exactly one owner side, so review orientation, practice,
puzzles and other existing callers do not treat an ambiguous game as one-sided.

The library keeps White won / Black won / Draw and adds **I won**, **I lost**, **I drew**, **Not my
games**, and **Both sides mine**. Personal wins, losses and draws require exactly one owner side;
Both and Neither are excluded from all three and from As White / As Black. Colour-independent
score filters still include them. Rows for Both and Neither show the plain score with a small
"both yours" or "not yours" marker. Insights excludes both cases and reports them as unattributed.
Highest-accuracy and highest-rated sorts use the one owned side, with **White as the documented
fallback for Both and Neither**, matching the previous unknown-side behaviour.

## Practice and play-out games

Games created by **Play out** in Review or **Practise this position** in Train are stored with
`platform = practice`, the tag `practice`, and the colour the user played. They are the user's own
by construction, so their owner side comes from that stored colour rather than a linked account:
a practice row reads **You vs OpenPly Engine**, never "not yours", and its accuracy is the user's.

When the session began inside another game, the record carries `origin { game_id, ply, label }`
(plus the source opponent for a compact row). The review summary, the opening card and the
Library row then say **Ply n from <source game>** (instead of "Unknown opening"), with the source
title linking to that game's review at the same ply. A session started from a bare FEN has no
origin and keeps the ordinary opening behaviour.
Practice games archived before the field existed are repaired once at startup by finding their
start position in the newest earlier game that contains it; a position that is not found is left
without an origin rather than guessed.

Practice games are hidden from the Library by default because they are played from positions the
user has already seen, so their accuracy is not comparable with real games. The filter panel's
**Practice** toggle shows only them; Insights continues to exclude every `practice`-tagged game
from its claims and its archive total.
