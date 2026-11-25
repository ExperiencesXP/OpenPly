# R9 — chess.com Game Review: what is actually known about the Expected Points model

Scope: only what R3 does **not** already cover. R3 §1 has the official taxonomy, the band table and the special-class
rule text; this report is about the **maths, the mate/decided-position behaviour, the measured thresholds people have
found, the engine settings, and the version history**.

Research window: ~25 minutes, single pass, no logins. Date: 2026-11-25.

Evidence grades (same convention as R3):

- **[official]** — chess.com's own help centre / news / terms page.
- **[official-staff]** — a chess.com employee or the Torch maintainer speaking on the forum or in a blog bio.
- **[source]** — code or data in a named public repository.
- **[community]** — forum post, Reddit-style write-up, clone vendor page, or blog by a non-chess.com author.
- **[analysis]** — my own arithmetic on data quoted above it, labelled with what it assumed.
- **`[unverified]`** — asserted nowhere I could find; stated as a gap, not as a fact.

---

## 0. The ten findings that matter for reproducing the labels

1. **The curve is not public, and no one has published a fit.** The strongest statement of this is from a competitor
   that tried: "The inputs and classification boundaries are public; the fitted conversion model is not."
   [chessgrader.com/methodology][community]. Everything circulated as "chess.com's formula" is Lichess's curve
   (k = 0.00368208) or its predecessor (k = 0.004) with chess.com's name attached — including in Rust crates that
   claim the constant "Matches the value used by Lichess / chess.com analysis." [docs.rs/lazychess][source].
2. **The only community numbers that look chess.com-calibrated contradict a plain logistic.** A 2024 forum post
   tabulates EP against evaluation: `0,00 -M1 / 0,01 -M2 / 0,02 -M4 / 0,03 -M8 / 0,04 -M16 / 0,05 -M32 / 0,10 -15 /
   0,20 -7 / 0,30 -3 / 0,40 -1 / 0,99 +M2 / 1,00 +M1` [chess.com forum, Aug 8 2024][community]. Read as the
   *losing* side's EP (a pawn down ≈ 0.40, three down ≈ 0.30, seven down ≈ 0.20), the implied logistic slope falls
   monotonically from k ≈ 0.00406 at ±1 pawn to k ≈ 0.00092 at ±32 — i.e. **chess.com's curve is flatter in the
   mid-tails than any single logistic** [analysis]. Treat as a hint, not a fit: one post, no stated method.
3. **Band semantics confirmed, and the useful unit conversion:** at k = 0.004 the published bands correspond to
   roughly **20 cp (Excellent) / 50 cp (Good) / 101 cp (Inaccuracy) / 212 cp (Mistake)** of eval drop *near
   equality* [analysis]. That is the number to test OpenPly's curve against locally.
4. **Rating enters twice, in opposite directions.** Chess.com's own text: EP is "based on their rating and the engine
   evaluation" [official]. A controlled experiment — edit the PGN's `Elo` tags, +1000 and +2000 — moved the same
   first-seven moves from `3 Book, 2 best, 3 excellent, 2 good, 2 inaccuracies, 1 mistake` to
   `3 Book, 2 best, 1 excellent, 3 good, 3 mistake, 2 misses` at 2700 [community/Duckfest]. Same experiment, the
   opposite way: `-4.25` → `-M5` is a **Blunder** at 700, a **Mistake** at 1600, an **Inaccuracy** at 2700.
   So: harsher for strong players in balanced positions, *milder* for strong players in decided positions.
5. **Mate scores saturate, and that is the whole explanation for "slow mate = Inaccuracy".** Missing mate-in-1 but
   still mating: "22. Bxg7 is given an inaccuracy (because it misses the mate in 1 but you still have a forced
   mate). It is not a Blunder nor a Missed Win because you still have a forced mate available." [community]. A
   2025 write-up states the mechanism: "The fact that the loss changed from a finite eval to a forced checkmate does
   not make it a blunder" [chess.com blog][community]. Any forced mate ≈ EP 1.00, so M4→M1 for the opponent, or
   M1→M9 for yourself, is a delta of ~0 and can only be nudged into a band by the curve's residual.
6. **Decided positions are excused on purpose, by staff statement.** "A move can be categorized as good or excellent
   (though it shouldn't be best) even if it allows mate, if the previous position was still losing, regardless of the
   move played. That's by design." [official-staff, Martin_Stahl, Dec 30 2022]. This is the +12-position
   Good/Excellent behaviour, stated as policy.
7. **The wire protocol has been captured**, which is the closest thing to a spec: `"caps2": true, "depth": 18,
   "engineType": "stockfish16 nnue", "strength": "Fast", "tep": { "classificationv3": true, ... }`
   [plowsec.github.io, Sep 5 2024][community]. Note **`classificationv3`**, not v2, in 2024.
8. **Engine/settings:** server-side "always modern engines (at the moment Stockfish 18) with the full NNUE. This
   includes Game Review" [official, 2026-08-03]; node-budgeted, not depth-budgeted, since Stockfish 16 in Jul 2023
   [official]; "diminishing returns in engine quality as depth gets past the low 20's" [official]. A 1,005-game
   capture in Nov 2026 "reported depth 18 on typical moves" [source].
9. **Quick review ≠ Game Review, and Game Review itself has strength levels:** "the Game Over Modal runs a quick
   version of Game Review on your device" vs "processed on our servers"; "Only Diamond members have access to Deep
   and Maximum engine strength" [official]. Since ~Sep 2026 a **Torch-Human** engine option appears in Game Review
   settings [community/staff].
10. **There is a usable ground-truth corpus.** 77,696 chess.com-labelled moves with "class …, evaluation, search
    depth and Chess.com's preferred move" from 1,005 games reviewed on 2026-11-22, published as CSV
    [Dash1971/open-brilly-finder] [source]. This is the asset to fit or validate an EP curve against; nothing else
    public pairs chess.com labels with chess.com evals at that scale.

---

## 1. The shape of the EP curve

### 1.1 What chess.com says (all of it)

> "Expected Points uses data science to determine a player's winning chances based on their rating and the engine
> evaluation, where 1.00 is always winning, 0.00 is always losing, and 0.50 is even."
> — [support.chess.com/en/articles/8572705][official], updated 2026-02-09

> "If the expected points lost by a move is between a set of upper and lower limits, then the corresponding
> classification is used"
> — same page [official]

That is the entire published description. No functional form, no constants, no fitted parameters, no statement of
*how* rating enters (slope? offset? a per-band adjustment? a curve family keyed on rating bands?). `[unverified]`

### 1.2 The band table as the community transcribes it

The version with explicit inclusive/exclusive bounds, which the HTML extraction on the official page destroys:

> "Best: 0 ≤ change ≤ 0 / Excellent: 0 < change ≤ 0.02 / Good: 0.02 < change ≤ 0.05 / Inaccuracy: 0.05 < change ≤
> 0.10 / Mistake: 0.10 < change ≤ 0.20 / Blunder: 0.20 < change ≤ 1.00"
> — [chess.stackexchange.com/questions/41396][community]; identical table in [chess.stackexchange.com/questions/46791]

### 1.3 Candidate curves people have used, and what their constants are

| Curve | Constant | Provenance | Claimed to be chess.com's? |
|---|---|---|---|
| `EP = 1/(1+e^(-k·cp))`, k = 0.004 | 0.004 | "winning chances = 50 + 50 * (2 / (1 + exp(-0.004 * centipawns)) - 1)"; "+1 (100 centipawns) translates to a 60% winning chance" [chess.stackexchange 34328][community] | asserted, never sourced |
| `EP(cp) = 1 / (1 + e^(-0.004 · cp))`, cp clamped ±2000 | 0.004 | "Mate scores map straight to the limits: 1.0 for a winning mate, 0.0 for a losing one" [chess.day/articles/expected-points-winning-chances][community] | asserted |
| Lichess 2022 curve | 0.00368208 | fit "by scipy on 75k positions from 2300+ rapid games (lila PR #11148); was 0.004 before. cp clamped to ±1000" [reynoldsnlp MOVE_CLASSIFICATION.md][community] | explicitly **not**: that table's chess.com row reads "unpublished" |
| lazychess Rust crate | 0.0035 | "Matches the value used by Lichess / chess.com analysis." [docs.rs/lazychess][source] | asserted |
| WintrChess | 0.0035 | `shared/src/lib/reporter/expectedPoints.ts` [reynoldsnlp doc][community] | no |
| Chesskit, En Croissant | 0.00368208 | copy Lichess [reynoldsnlp doc][community] | no (their class names differ too) |

**Conclusion:** the "chess.com = 0.004 sigmoid" claim is folklore. It is repeated by at least five independent
sources and sourced by none, and the one project that explicitly reports chess.com's constant as unknown lists
0.004 nowhere in its own table.

### 1.4 The one empirical EP↔eval table

Verbatim, from a reply in a chess.com forum thread asking how to convert the eval bar to a win percentage:

```
0,00 -M1
0,01 -M2
0,02 -M4
0,03 -M8
0,04 -M16
0,05 -M32
0,10 -15
0,20 -7
0,30 -3
0,40 -1
0,99 +M2
1,00 +M1
```
— [chess.com/forum/view/game-analysis/how-to-calculate-the-percentage-of-winning-using-the-evaluation-bar-84746595,
Aug 8 2024][community]. The poster adds: "I dont know how to use Elo to calculate expected points, i hope this helps".

Reading it as the **losing** side's EP (so `-1` pawn ⇒ 0.40, symmetric with `+1` ⇒ 0.60):

| eval | EP | implied k if logistic |
|---|---|---|
| −1 | 0.40 | 0.00406 |
| −3 | 0.30 | 0.00282 |
| −7 | 0.20 | 0.00198 |
| −15 | 0.10 | 0.00147 |
| −32 | 0.05 | 0.00092 |

[analysis: k = −ln((1−EP)/EP)/cp]. Two things follow. First, EP(−1 pawn) = 0.40 is *lower* than a logistic's 0.60 at
the same point — the curve is steeper at the centre. Second, the implied slope keeps falling, which no single-parameter
logistic can do. A curve of this shape is what you get from **fitting real game outcomes** rather than a sigmoid:
the tails are fatter than logistic, which is exactly Regan's empirical finding (below). If this table is real, then
OpenPly's Lichess-curve EP will systematically under-penalise mid-tail eval swings and over-penalise near-equal ones
relative to chess.com — which matches the reported disagreement pattern (§1.6).

### 1.5 The academic basis for rating dependence

The only published, refereed statement of *why* the cp→expectation slope should depend on rating:

> "The nasty problem---for me---is that the slope of the v-to-e curve depends on the absolute rating level R, in a
> way that the diff-to-e curve does not."
> — Regan, CSE702 lecture notes (CSE702S25Week3B.pdf), [cse.buffalo.edu/~regan][academic]

> "The figures have about the same ratio of B, which suggests that values are 60% more vivid to 2600s-rated players
> than to 1600s-rated players."
> — Regan, "Rating Computer Science Via Chess", [cse.buffalo.edu/~regan/papers/pdf/ReganLNCS10000.pdf][academic]

Regan's fit is a *generalised* logistic with nudged asymptotes: `e = A + (1 − 2A)/(1 + e^(−Bv))` with
"A ∼ 0.025", fitted on "over 100,000 positions played by players rated 2000±10", `R² > 0.9999`. The two parameters
that a chess.com-equivalent model must therefore have are (i) a slope B that grows with rating and (ii) a
non-zero asymptote A. Chess.com's EP does not state A, and its 1.00/0.00 endpoints imply A = 0 — so chess.com's
curve is *not* Regan's, but Regan tells you the sign and rough magnitude of the rating term.

Note the "60% more vivid" figure is the only quantitative rating-scaling claim in the literature and it is between
two specific rating mileposts (1600 → 2600). It is not chess.com's parameter. `[unverified]` for chess.com use.

### 1.6 What a careful clone admits about the fit

> "Chess.com publishes the V2 system's inputs and label boundaries, but not its fitted expected-points model, exact
> CAPS2 accuracy formula, search settings, or Brilliant detection."
> — [chessgrader.com/methodology][community]

> "The inputs and classification boundaries are public; the fitted conversion model is not. ChessGrader therefore
> uses a conservative approximation … Lower ratings use a slightly flatter evaluation-to-score curve than master
> ratings."
> — same page [community]

And the measured cost of not having the curve, which is the most useful number in this whole report:

> "Individual move labels: 65% exact agreement. Across 15 games and 406 moves walked out of chess.com's own Game
> Review interface, ChessGrader assigns the identical label on 264 of them. Most of the remaining disagreement sits
> on the Excellent / Good / Best boundary — the region where centipawn loss alone does not separate the classes —
> rather than on mistakes and blunders"
> — same page [community]

65 % label agreement with a *careful* approximation, with the error concentrated in the two cheapest bands, is the
realistic target for OpenPly. It also says something about where to spend effort: the 0.02/0.05 seams matter far
more than the 0.10/0.20 seams.

---

## 2. Mate scores and decided positions

### 2.1 Mate is a point mass, not a number

The design consequence of "1.00 is always winning, 0.00 is always losing": every forced mate collapses onto the same
EP. Two implementations make this explicit:

- "Mate scores map straight to the limits: `1.0` for a winning mate, `0.0` for a losing one." [chess.day][community]
- `Evaluation::Mate(v) => { if *v > 0 { 1.0 } else { 0.0 } }` [docs.rs/lazychess][source]

So the *distance* to mate is invisible to the ladder unless the engine supplies it separately. That is why the
observed behaviour is what it is:

> "22. Bxg7 is given an inaccuracy (because it misses the mate in 1 but you still have a forced mate). It is not a
> Blunder nor a Missed Win because you still have a forced mate available."
> — [chess.com forum, "Missed Win", Alramech, Feb 3 2022][community]

> "I have confirmed that in your case on move 22, there was a mate in one but you made a move which was a mate in
> nine. It is classified as an inaccuracy"
> — same thread [community]

**M1 → M9 is an Inaccuracy, not a Miss or a Blunder, because both positions have EP ≈ 1.00.** The label comes from
whatever small residual the model assigns: a mate-distance term (chess.com's accuracy method explicitly "adjust[s]
for things like mate-distance" [Say Chess / chess.com answers, quoted in R3 §2]), or simply the difference between a
saturated 1.00 and a truncated 0.98. `[unverified]` which of the two, and the mechanism is never documented.

The symmetric case, from a 2025 chess.com blog post working through a puzzle:

> "This eval is dependent on White finding the optimal 1. Qg3 … In the puzzle, the creator chose 1. fxg5, which
> allows a forced -M4 … But did the projected outcome change? No: White was losing before he moved and he was losing
> after he moved."
>
> "The interface considers 1. fxg5 to be a mistake, not a blunder, because the projected outcome before the move was
> a loss for White and the projected outcome after the move was STILL a loss for White."
>
> "The fact that the loss changed from a finite eval to a forced checkmate does not make it a blunder"
> — [chess.com/blog/EnPassantFork/2025-06-15-no-that-wasnt-a-blunder][community]

(−4.19 → −M4 = **Mistake**, not Blunder. Same shape as the Duckfest −4.25 → −M5 example, where the label is
rating-dependent: Blunder at 700, Mistake at 1600, Inaccuracy at 2700.)

### 2.2 Allowing mate in a lost position is excused, stated as policy

> "A move can be categorized as good or excellent (though it shouldn't be best) even if it allows mate, if the
> previous position was still losing, regardless of the move played. That's by design."
> — Martin_Stahl (chess.com staff), [chess.com/forum/view/help-support/buggy-position-evaluation-in-game-review-on-the-app,
> Dec 30 2022][official-staff]

This is the single most important sentence for OpenPly: it is a deliberate *floor* on severity when EP_before is
already at the bottom of the scale. It also means "allows mate" must **not** be a standalone Blunder override the
way it is on Lichess (`MateCreated` → Blunder unless already ≤ −999 cp / ≤ −700 cp). Chess.com's version keys off
EP_before alone, not off a mate flag.

### 2.3 Why a +12 position still yields Good/Excellent

Directly stated by the same staff member, in the other direction:

> "-11 is completely losing for white and -4 is still completely losing. The site does not define that as a
> blunder."
> — Martin_Stahl, [chess.com/forum/view/game-analysis/why-does-the-engine-sometimes-label-what-seems-to-be-an-obvious-blunder-as-only-an-inaccuracy,
> Apr 2023][official-staff]

And the arithmetic behind it, from a user who reverse-engineered one case:

> "In this position the evaluation dropped from + 8.1 to + 5.8 when white played 23. Qg6 instead of 23. Nd2. It's
> marked as an inaccuracy, not as a blunder because white's winning chances, as predicted by the chess.com algorithm,
> decreases by more than 5% but less than 10%."
> — [chess.com/blog/Duckfest/game-review-common-confusion][community]

So a 2.3-pawn drop in a +8 position costs 5–10 EP points, i.e. Inaccuracy; a 2-pawn drop in a +12 position can cost
under 2 and be Excellent. Under a k = 0.004 logistic, EP(+8.1) − EP(+5.8) = 0.003 — *Best*. chess.com scoring that
same drop as 0.05–0.10 is the strongest single piece of evidence that **its curve is much flatter at the top than a
k = 0.004 logistic** [analysis]. This is consistent with §1.4's implied k ≈ 0.0015 at ±15 pawns.

---

## 3. Great, Miss, Book — measured thresholds

### 3.1 Great

Official rule (R3 §1.1 has the full text): "turning a losing position into an equal one, an equal position into a
winning one, or finding the only good move in a position", "more generous … for new players".

What people have measured, as *win-chance-gap-to-second-best* — the only operationalisation that reproduces the label:

| Implementation | "Only good move" test | Source |
|---|---|---|
| WintrChess "Critical" (= Great) | second-best must lose ≥ **0.10 EP**; must be top move; not a capture of free material; not already winning with the 2nd line (≥ +7.00); not in check; not a queen promotion | [reynoldsnlp MOVE_CLASSIFICATION.md §4.1][community], from `wintrchess` `classify/lib/classifications/critical.ts` |
| freechess "Great" | only when punishing an opponent's blunder with a **≥ 150 cp** gap to second best | same doc, §4.1 (freechess) |
| Patzer | MultiPV-3, great when second-best gap **≥ 150 cp** | [github.com/SikamikanikoBG/patzer release v3.2.0][source] |
| Chesslab | "'only good move' gap loosened slightly (**12%**)" | [github.com/Daytoo77/chesslab][source] |
| Chesskit "Perfect" | ≤ 2 win% lost, **not a simple recapture** (this move and the previous one land on the same square), and either flips the outcome (>10 win%, crossing 50%) or the best alternative is **> 10 win%** worse | [reynoldsnlp doc §4.2][community] |
| ChessGrader | second-best line **≥ 18%** worse; "or the precise punish that turned a lost or equal game — verified at depth" | [chessgrader.com/methodology][community] |

So the public field spans **0.10 EP / 10 win% / 12 / 18 win% / 150 cp / 200 cp** for the same gate. Nothing converges,
which is itself the finding: the threshold is not separable from the curve. Great is not a band — it is
`best-move AND (gap_to_second ≥ g)`, with g between 0.10 and 0.18 in win-chance terms.

Behaviour actually observed on chess.com, with no published threshold:

- "Great means there was only one good move, and you played it. Miss means there was only one good move, and you
  didn't." — [chess.com forum, Feb 14 2025][community]
- The gate is **not** purely gap-based: "not all moves that are the only good move are called great. … in this
  position taking the Rook (Rxc8) is the only move, but won't be classified as great. Just as best" — magipi,
  [chess.com/forum/view/game-analysis/why-great-move, Apr 2024][community]. This is the strongest available evidence
  that there is a hidden second condition (plausibly "must change the result band", i.e. the official "losing→equal"
  / "equal→winning" clause).
- Obvious recaptures do get Great, and staff defend it: "It's really hard to program obviousness, or hard to see.
  There's also a balancing act in the process where if the definition is too strict brilliant moves will be so rare
  as to be non-existent." — Martin_Stahl, [chess.com/forum/view/site-feedback/brilliant-moves-arent-all-that-brilliant,
  Apr 12 2023][official-staff].

### 3.2 Miss

Official: "fail to capitalize on your opponent's mistake and miss the opportunity to gain a winning position, often
resulting in an equal or worse outcome. **The engine evaluation required to determine a winning, equal, or losing
position varies according to the player's rating**" [official]. No numbers, ever.

Only operationalised rule found:

> WintrChess: "`prev.winPercentLoss >= 0.10` (the opponent's error) **and** `current.winPercentLoss` between 70 % and
> 140 % of that error" — i.e. you gave back most of the gift but not catastrophically more
> — R3 §4.1, [wintrchess-lib miss-move.ts][source]; restated at [reynoldsnlp doc §4.1][community]

Two independent clones instead key Miss off an absolute band:

- Chesslab: "a clearly winning move was available (winBefore ≥ 65) and the played move dropped to equal-or-worse
  (winAfter ≤ 52), **or** a forced mate was thrown away" [github.com/Daytoo77/chesslab][source].
- reynoldsnlp's extension: "the opponent's previous move lost ≥ 0.10, leaving the mover winning (≥ 0.75), and the
  reply loses ≥ 0.10 and gives it back (≤ 0.55) without itself being a Blunder" [MOVE_CLASSIFICATION.md §7][community].

Observed chess.com behaviour that constrains it:

- Missing **mate-in-1** while still winning is **not** Miss — it is Inaccuracy (§2.1), because you are still winning.
- Missing mate-in-1 from a *still-winning-but-not-forced-mate* position was reported as Inaccuracy, and the thread's
  own answer is that a Miss requires ending "equal or worse": "You're still massively winning after the king move, so
  the overall evaluation is still winning."
  [chess.com/forum/view/game-analysis/game-review-q-what-even-is-a-missed-win][community]
- "Missed Win isn't a classification anymore. There is a Miss which is slightly different than the old Missed Win"
  [chess.com forum, Sep 19 2025][community] — the rename is real and the semantics narrowed.

**Net:** Miss = (a big opportunity existed) ∧ (you are now equal or worse) ∧ (you are not being graded Blunder for
the same move). The "equal or worse" clause is what separates it from the mate cases and is the piece OpenSkak's
mate-only implementation is missing.

### 3.3 Book

There is no list and chess.com says so:

> "No, there's no available list of what the Game Review process flags as book moves"
> — Martin_Stahl, [chess.com/forum/view/chess-openings/list-of-book-moves, Jun 3 2024][official-staff]

> "The requirements for most book moves here are that they are played since minimum number of times by mater level
> players, though I don't know the specific amount of games to qualify."
> — Martin_Stahl, [chess.com/forum/view/chess-openings/what-counts-as-a-book-move, Nov 18 2024][official-staff]

So Book is a **master-game-frequency test against chess.com's own opening database**, not an ECO list and not a
"first N plies" rule. Consequences users report: "Some awful openings are on the list (Bongcloud, Wayward Queen)
while some reasonable openings are not (Danish Gambit)" [same thread][community]; and the V2 overhaul explicitly
*removed* lines: "We've added known opening moves to the 'book' classification and are removing moves that are bad"
[official news, 2023-03-17].

The only measurable thing is the observed span: theory can run "all the way to move 15" and in practice the last
book move is where the review's first key move sits — "The first key move is usually the last book move"
[official, How does Game Review work?]. Clones' proxies for the same idea, for comparison only: ChessGrader "up to
move 8", ChessDesk "first ten plies", reynoldsnlp "resulting position is a named opening", MiraBellierr "first 50
plies" — a 42-ply spread, which is why nobody's Book counts match chess.com's.

---

## 4. Which engine, which depth, and whether the labels differ

### 4.1 The captured request (the closest thing to a spec)

```json
"options": {
    "caps2": true,
    "depth": 18,
    "engineType": "stockfish16 nnue",
    "strength": "Fast",
    "tep": { "ceeDebug": false, "classificationv3": true, "userColor": "white",
             "lang": "en_US", "speechv3": true }
}
```
— [plowsec.github.io/chessdotcom-python-game-review.html, Sep 5 2024][community], captured from
`wss://analysis.chess.com/` via `action: "gameAnalysis"`.

Three facts fall out: **depth 18**, **Stockfish 16 NNUE**, **strength "Fast"**, and a **`classificationv3`** flag.
The reply for the same move carries `"score": 0.16, "depth": 40, "eval": { "cp": 16, ... }` — the reported depth
climbing to 40 while the request asked for 18 is consistent with chess.com's post-Stockfish-16 **node-based** budget
(§4.2) with a PV-extension or a deeper confirmation search on key moves. `[unverified]` which.

A second, independent capture of the same protocol in 2026 reports the same depth: "Ours reported depth 18 on
typical moves." — [open-brilly-finder METHODS.md][source]

### 4.2 Node-based, not depth-based, since Stockfish 16

> "We achieved this by changing the architecture of Game Review and standardizing the number of nodes (chess
> positions the engine 'sees' and evaluates while calculating variations) the engine analyzes for each move"
> — [chess.com/news/view/stockfish-16-on-chesscom, Jul 22 2023][official]

> "Game Review doesn't use Depth anymore, using a node base process instead."
> — Martin_Stahl, [chess.com/forum/view/game-analysis/game-review-what-exactly-is-the-search-depth, Jun 28 2023][official-staff]

The same news post introduces the strength ladder that still exists in 2026: "when you're using the Fast setting for
Game Review. You can also use the Standard setting to get a higher-quality analysis". The node count itself is not
published; a clone's estimate is "~1M–4M nodes/position), effective depth ~18–22" [chess-lens repo, `[community]`
inference, marked as "best public knowledge"].

### 4.3 The server engine in 2026

> "Chess engines that Chess.com runs server side are always modern engines (at the moment Stockfish 18) with the full
> NNUE. This includes Game Review and Cloud Analysis (which determines the move classifications and accuracy scores
> you see on the events page as well as Chess.com broadcasts)."
>
> "Our research has found diminishing returns in engine quality as depth gets past the low 20's."
> — [support.chess.com/en/articles/9462780-how-do-the-chess-engines-on-chess-com-work, 2026-08-03][official]

That "low 20's" line is the closest chess.com comes to justifying depth 18.

### 4.4 Quick review vs full review vs strength levels — all produce different labels

> "the Game Over Modal runs a quick version of Game Review on your device, giving you an immediate overview of the
> game. We always display the engine's initial evaluation without altering it. In contrast, when you run a full Game
> Review, it is processed on our servers. This deeper analysis can sometimes update or change the data"
>
> "Only Diamond members have access to Deep and Maximum engine strength."
> — [support.chess.com/en/articles/11845102-why-did-my-move-classification-change-in-game-review, 2025-07-25][official]

> "Why did the game-over screen say I had a Brilliant move, but Game Review doesn't? … a move initially marked as
> Brilliant may later be classified differently after the full review."
> — [support.chess.com/en/articles/8584089-how-does-game-review-work, 2026-09-25][official]

So there are at least **four** distinct analysis settings in production — quick/on-device, Fast, Standard, and
Diamond Deep/Maximum — and chess.com states plainly that the same move can get a different label in each, and
between web and mobile. Anyone comparing OpenPly to chess.com must record *which* setting produced the reference.

### 4.5 Torch-Human in Game Review (2026)

Newer than anything in R3, and it changes the engine answer:

- A user, Sep 2 2026: "it has 2 options for the game review chess engine, stockfish or torch human"
  [chess.com/forum/view/help-support/thing-in-chess-com-game-analysis-settings-what-is-it][community]
- A user, Oct 20 2026: "my review setting is to use Torch Human as the engine"
  [chess.com/forum/view/game-analysis/weird-review-output][community]
- Torch's maintainer, in his own chess.com bio: "Maintainer and lead-developer of Torch … Also do work on things
  like Game Review (Optimizations, **Torch-Human**, …)" [chess.com/blog/AndrewGrantEthereal][official-staff]
- Torch's stated design goal was exactly this: "we're going to use that to provide humans a better experience when
  reviewing their games -- avoiding giving confusing engine lines that are only marginally better than what a strong
  player would have done." — AndrewGrant, [talkchess.com/viewtopic.php?t=83917, Jun 18 2024][official-staff]

Also relevant: a staff comment on a 2026 mislabel — "Fast and Standard can miss things. Run the review out of Beta
and see if that's different." [chess.com/clubs/forum/view/bug-game-review-says-allowing-checkmate-was-best,
Oct 2026][official-staff]. Game Review was in beta in late 2026.

**Practical reading for OpenPly:** in 2026 the honest comparison target is *Stockfish-class engine, node budget that
lands near depth 18–20, MultiPV ≥ 2 for the Great/Brilliant gates*, and a note that a Torch-Human reference will
disagree on "best move" in sharp positions for reasons that have nothing to do with the EP curve.

### 4.6 How far chess.com's evals are from a local Stockfish

The only quantitative bridge I found, measured on 4,251 positions that produced Brilliants:

> "Chess.com's evaluations against Stockfish 18's on 4,251 candidates: correlation 0.97, slope 1.68."
>
> "Stockfish's top move at 200,000 nodes is Chess.com's top move for 71% of the 1,189 Brilliants."
> — [open-brilly-finder METHODS.md][source] (Stockfish 18, 1 thread, 64 MB, 200k nodes)

A slope of **1.68** means chess.com's centipawns run ~1.7× a 200k-node Stockfish 18's on those (tactical, sacrifice-
heavy) positions. Do not apply it blindly — the sample is selected — but it explains why feeding chess.com's own
numbers into a Stockfish-calibrated curve, or vice versa, shifts every band boundary.

---

## 5. Did the classifications change over time? Dated history

Yes, at least five times, and the "V2" name is used for two different changes.

| Date | Change | Source |
|---|---|---|
| 2021-03-30 | The **old** Brilliant rule is described by the CEO: "The previous way of delivering on Brilliancies was a little bit about what the engine didn't expect and found later... as it parsed through the line." | [chess.com/forum/view/game-analysis/erik-confirms-what-makes-a-move-brilliant][official-staff] |
| **2021-10 / 2021-10-28** | Great Move introduced; Brilliant redefined as a sacrifice. The help page revision of **2021-10-28** already contains the full **ClassificationV2 Expected Points** description and the EP band table | [chess.com/article/view/chess-com-month-in-review-october-2021][official]; the revision text quoted in full at [chess.com/forum/view/game-analysis/erik-confirms-what-makes-a-move-brilliant] ending "Last updated on October 28, 2021" |
| 2022-11-09 | Announced to all members: "Brilliant Moves must now sacrifice material in some way and must be the best, or nearly the best, move"; "New Great Move … denoted by a classy blue outline" | [chess.com/news/view/chesscom-releases-new-game-review][official] |
| 2022-12-07 | "New miss and blunder classifications: The improved blunder classification is more human, in that it must be a bad move that also loses material or allows checkmate. **Miss is a new classification (and a replacement for Missed Win)**" | [chess.com/article/view/chesscom-update-november][official] |
| 2023-03-17 | "Announcing New Game Review Features": report card + performance rating, visual explanations, "New move classifications for 'miss' and 'blunder'", "We have completely overhauled our book move database" | [chess.com/news/view/chesscom-launches-game-review-v2][official] |
| 2023-07-22 | Stockfish 16 default; Game Review switched from depth to a **standardised node count**; Fast/Standard settings appear | [chess.com/news/view/stockfish-16-on-chesscom][official] |
| 2024-07-08 | Torch available on the Analysis page (not Game Review) | [chess.com/news/view/torch-engine-available-on-chesscom][official] |
| 2024-09 | Wire payload carries `classificationv3: true` | [plowsec.github.io][community] |
| 2025-07-25 | Help article dedicated to why a classification changes between quick and full review | [support.chess.com/en/articles/11845102][official] |
| 2026-02-09 | Current help page revision ("With Classification V2, Chess.com has adopted an Expected Points Model") | [support.chess.com/en/articles/8572705][official] |
| 2026-08-03 | Server engines documented as Stockfish 18 full NNUE, "includes Game Review" | [support.chess.com/en/articles/9462780][official] |
| 2026-09→10 | "Torch Human" selectable as the Game Review engine; Game Review in beta | [chess.com forum, Sep 2 2026][community]; [AndrewGrantEthereal bio][official-staff] |

Two consequences for OpenPly's documentation:

1. **"Classification V2" ≠ "Game Review V2".** Classification V2 (the EP model) was live by **October 2021**. Game
   Review V2 (the labelled launch with Miss, recalibrated Blunder, report card, new book) is **Nov 2022 – Mar 2023**.
   R3 §1.1 conflates them slightly by citing the 2023 post for the "blunder must lose material" rule — that rule is
   correctly 2022-11/2023-03, but the EP bands it sits in are a year older.
2. **The internal classifier version is 3, not 2** (`classificationv3` in the 2024 payload). So the model OpenPly is
   chasing is at least one revision past the documented "V2", with no published changelog. Whether v3 is a curve
   change or only the coach/`speechv3` bundle is `[unverified]`.

### 5.1 One live contradiction worth recording

The Blunder definition has **two simultaneous official versions** in 2026:

- Classification page (2026-02-09): Blunder is the 0.20–1.00 EP band, no material condition [official].
- Game Review page (2026-09-25): "Blunder — A very bad move that **also loses material or the game**" [official].

R3 flagged this from the 2023 news post; it is still unresolved in the current help centre, so OpenPly must pick one
and document the choice. The 2022-11/2023-03 "must lose material or allow checkmate" condition is corroborated by
staff ("confirmed by staff member Martin_Stahl") per [reynoldsnlp MOVE_CLASSIFICATION.md §3.2][community], and the
2023 thread on "obvious blunders" shows community regulars reading the site's behaviour in the same two-category
terms ("often blunders are defined as changing evaluations by two categories") alongside staff's "-11 … is still
completely losing" reply — i.e. the material-loss condition and the pure-EP band both describe what people see.

---

## 6. What this means for OpenPly, concretely

1. **Stop calling the 0.004/Lichess curve "chess.com's".** Every source that does is unsourced. Publish two curves:
   `ep_lichess` (0.00368208, cited) and `ep_openply_fit` (ours, with method + residuals), and stamp which one produced
   a review.
2. **Calibrate against the published corpus, not against intuition.** The 77,696-move chess.com label table with
   evaluations ([open-brilly-finder, `chesscom-review-moves.csv.gz`][source]) lets you fit the curve by maximising
   band agreement instead of guessing k. This is the single highest-value experiment available and it needs no
   chess.com account.
3. **Two-parameter curve, not one.** The evidence (Regan's B scaling with rating, the implied-k table in §1.4, and
   the +8.1→+5.8 = Inaccuracy observation) says a single k cannot reproduce chess.com at both ends. Minimum viable:
   `EP(cp, rating)` = a logistic whose slope scales with rating **and** whose top is not 1.0 for non-mate eval, so
   that large drops in decided positions still cost a few points. Chess.com's own ±12-position behaviour requires
   that the curve not be flat there.
4. **Mate must be handled as a separate axis, before the ladder.** Rules that reproduce the observed cases:
   forced mate ⇒ EP 1.00/0.00 regardless of distance; slow-mate while still mating ⇒ at most Inaccuracy (never
   Miss/Blunder); allowing mate while EP_before is already at the floor ⇒ cap at Good (staff: "by design");
   allowing mate from a live position ⇒ Blunder. Do **not** copy Lichess's ±999/±700 cp carve-outs — chess.com keys
   off EP, not cp.
5. **Great needs a second condition beyond the gap,** or it will over-fire exactly where users complain: require
   (a) played the top move, (b) gap_to_second ≥ g, and (c) either the result band flips (losing→equal,
   equal→winning) or the second-best is itself an error. The Rook-capture counterexample ("won't be classified as
   great. Just as best") is the test case.
6. **Miss must require "ends equal or worse".** That single clause explains every reported false-Miss and separates
   Miss from the mate cases.
7. **Book is a frequency test, not a ply count.** Match against a master-game database with a minimum-games
   threshold; document that the threshold is ours, since chess.com's is unpublished and its list cannot be obtained.

---

## 7. Gaps and uncertainties (what is still unknown after this pass)

- **The EP curve's functional form and every constant.** No chess.com statement, no credible fit, no leaked
  formula. The "0.004 sigmoid" is folklore with five independent unsourced repeats.
- **How rating enters.** No source states whether it is a slope, a per-band offset, a curve family keyed on rating
  bands, or a lookup table. Regan's B-scaling gives the sign and one magnitude ("60% more vivid" 1600→2600) but is
  not chess.com's parameter.
- **The "completely winning" / "winning" / "equal" thresholds** used by Brilliant, Great and Miss. All unpublished;
  clones use 0.65/0.75/0.52/0.55-ish EP with no common value.
- **The one EP↔eval table in §1.4** is a single forum post with no stated method, and its orientation (losing side
  vs winning side) is my inference. It is the only quantitative curve data found and should be re-verified against
  the open-brilly-finder CSV before being trusted.
- **Whether `classificationv3` differs from V2 in the curve** or only in the coach/`speechv3` payload. Unknown.
- **Node budget for each strength level** (Fast/Standard/Deep/Maximum). Never published; "~1M–4M" is a clone's guess.
- **Reddit could not be searched usefully** in this pass — r/chess and r/chessbeginners results were dominated by
  unresolved "why is this an inaccuracy" threads with no methodology. Every useful community datapoint came from
  chess.com's own forums or from repositories. The r/ComputerChess "How chess.com classifies moves" writeup that R3
  could not fetch (403) was not retried.
- **Book thresholds** (minimum master games) — staff explicitly say they do not know the number.

---

## 8. Sources

**chess.com official**

1. https://support.chess.com/en/articles/8572705-how-are-moves-classified-what-is-a-blunder-or-brilliant-etc — EP definition, band table, Great/Brilliant/Miss text (updated 2026-02-09) [official]
2. https://support.chess.com/en/articles/8584089-how-does-game-review-work — class one-liners incl. "Blunder … also loses material or the game"; quick-vs-full FAQ (2026-09-25) [official]
3. https://support.chess.com/en/articles/11845102-why-did-my-move-classification-change-in-game-review — on-device quick analysis vs server review; Diamond Deep/Maximum (2025-07-25) [official]
4. https://support.chess.com/en/articles/9462780-how-do-the-chess-engines-on-chess-com-work — server engines "Stockfish 18 … full NNUE. This includes Game Review"; "diminishing returns … past the low 20's" (2026-08-03) [official]
5. https://support.chess.com/en/articles/8708936-what-is-analysis-depth-what-does-it-mean — depth vs Cloud Analysis (2025-03-15) [official]
6. https://www.chess.com/news/view/chesscom-launches-game-review-v2 — Miss + recalibrated Blunder + book overhaul (2023-03-17) [official]
7. https://www.chess.com/news/view/chesscom-releases-new-game-review — "Brilliant Moves must now sacrifice material…"; "New Great Move" (2022-11-09) [official]
8. https://www.chess.com/article/view/chesscom-update-november — "New miss and blunder classifications … replacement for Missed Win" (2022-12-07) [official]
9. https://www.chess.com/news/view/stockfish-16-on-chesscom — node-standardised Game Review, Fast/Standard (2023-07-22) [official]
10. https://www.chess.com/news/view/torch-engine-available-on-chesscom — Torch on Analysis page (2024-07-08) [official]
11. https://www.chess.com/article/view/chess-com-month-in-review-october-2021 — Great Move added, Brilliant changed (Oct 2021) [official]
12. https://www.chess.com/terms/book-move-chess — "If two players play a game whose first 10 moves have been played before, then those first 10 moves are considered book moves" [official]

**chess.com staff statements (forum)**

13. https://www.chess.com/forum/view/help-support/buggy-position-evaluation-in-game-review-on-the-app — "A move can be categorized as good or excellent … even if it allows mate, if the previous position was still losing … That's by design" (2022-12-30) [official-staff]
14. https://www.chess.com/forum/view/game-analysis/why-does-the-engine-sometimes-label-what-seems-to-be-an-obvious-blunder-as-only-an-inaccuracy — "-11 is completely losing … The site does not define that as a blunder" (2023-04) [official-staff]
15. https://www.chess.com/forum/view/game-analysis/game-review-what-exactly-is-the-search-depth — "Game Review doesn't use Depth anymore, using a node base process instead" (2023-06-28) [official-staff]
16. https://www.chess.com/forum/view/site-feedback/brilliant-moves-arent-all-that-brilliant — "It's really hard to program obviousness, or hard to see" (2023-04-12) [official-staff]
17. https://www.chess.com/forum/view/chess-openings/list-of-book-moves — "No, there's no available list of what the Game Review process flags as book moves" (2024-06-03) [official-staff]
18. https://www.chess.com/forum/view/chess-openings/what-counts-as-a-book-move — book = master-game frequency, number unknown (2024-11-18) [official-staff]
19. https://www.chess.com/forum/view/game-analysis/erik-confirms-what-makes-a-move-brilliant — CEO on the old Brilliant rule (2021-03-30); thread also carries the 2021-10-28 help-page revision verbatim [official-staff]
20. https://www.chess.com/clubs/forum/view/bug-game-review-says-allowing-checkmate-was-best — "Fast and Standard can miss things. Run the review out of Beta" (2026-10) [official-staff]
21. https://www.chess.com/blog/AndrewGrantEthereal — Torch maintainer's bio: "do work on things like Game Review (Optimizations, Torch-Human, …)" [official-staff]
22. https://talkchess.com/viewtopic.php?t=83917 — Torch pivots to powering review features, multi-line extraction (2024-06-18) [official-staff]

**Reverse engineering / data**

23. https://plowsec.github.io/chessdotcom-python-game-review.html — captured `gameAnalysis` websocket payload: depth 18, "stockfish16 nnue", strength Fast, `classificationv3: true` (2024-09-05) [community/source]
24. https://github.com/Dash1971/open-brilly-finder — 77,696 chess.com-labelled moves with evaluation and preferred move; 8,298 Brilliants; methods and CSV [source]
25. https://github.com/Dash1971/open-brilly-finder/blob/main/studies/brilliant-exchange-2026-11-22/METHODS.md — "reported depth 18 on typical moves"; eval slope 1.68 vs Stockfish 18; 71 % top-move agreement; Brilliant is always the top move [source]
26. https://github.com/SailingSF/chesslens-core — "Parameters are calibrated against chess.com using Stockfish 16.1 with 1M-node searches"; `tests/optimize_classification.py` grid-searches sigmoid constants and Elo scaling against chess.com CSVs [source]
27. https://raw.githubusercontent.com/SailingSF/chesslens-core/main/analysis/expected_points.py — Elo-scaled sigmoid: `k = k_base · (0.85 + 0.6·σ(0.008·(elo−1500)))`, and a `draw_sensitivity_factor` multiplying EP loss in draw-heavy positions [source]
28. https://github.com/reynoldsnlp/chess.com.puter/blob/main/MOVE_CLASSIFICATION.md — comparative table of k constants (Lichess 0.00368208, WintrChess 0.0035, chess.com "unpublished"); Great/Miss/Brilliant rules per clone; WintrChess second-best ≥ 0.10 EP [community]
29. https://github.com/Daytoo77/chesslab — "Confirmed the win% model (50+50*(2/(1+e^(-0.00368208·cp))-1))"; Miss rewritten to winBefore ≥ 65 / winAfter ≤ 52; Great gap 12 % [source]
30. https://github.com/SikamikanikoBG/patzer — release notes: MultiPV-3, Great gap ≥ 150 cp, "Mate-aware win-drop stops +M3 → +M2 sequences bleeding into accuracy" [source]
31. https://docs.rs/lazychess/latest/src/lazychess/classifications/expected_points.rs.html — `CP_GRADIENT: f64 = 0.0035` with comment "Matches the value used by Lichess / chess.com analysis"; mate → 1.0/0.0 [source]

**Empirical / observational**

32. https://www.chess.com/blog/Duckfest/game-review-common-confusion — +1000/+2000 Elo PGN experiment with class counts; "+8.1 to +5.8 … marked as an inaccuracy"; −4.25→−M5 Blunder at 700 / Mistake at 1600 / Inaccuracy at 2700 (2024-10-15) [community]
33. https://www.chess.com/blog/EnPassantFork/2025-06-15-no-that-wasnt-a-blunder — "loss changed from a finite eval to a forced checkmate does not make it a blunder"; "4 classes of errors … inaccuracy, mistake, miss, and blunder" (2025-06-15) [community]
34. https://www.chess.com/forum/view/game-analysis/how-to-calculate-the-percentage-of-winning-using-the-evaluation-bar-84746595 — the only EP↔eval table found (§1.4) (2024-08-08) [community]
35. https://www.chess.com/forum/view/game-analysis/missed-win-23 — "22. Bxg7 is given an inaccuracy (because it misses the mate in 1 but you still have a forced mate)" (2022-02) [community]
36. https://www.chess.com/forum/view/game-analysis/game-review-q-what-even-is-a-missed-win — missing mate-in-1 while still winning is not a Miss [community]
37. https://www.chess.com/forum/view/game-analysis/why-great-move — "not all moves that are the only good move are called great … Just as best" (2024-04) [community]
38. https://www.chess.com/forum/view/game-analysis/can-someone-explain-how-this-is-a-great-move-1 — "Great means there was only one good move … Miss means there was only one good move, and you didn't" (2025-02) [community]
39. https://www.chess.com/forum/view/help-support/thing-in-chess-com-game-analysis-settings-what-is-it — "2 options for the game review chess engine, stockfish or torch human" (2026-09-02) [community]
40. https://chessgrader.com/methodology/ — "The inputs and classification boundaries are public; the fitted conversion model is not"; Great = second-best ≥18 %; 65 % label agreement over 406 moves [community]
41. https://chess.day/articles/expected-points-winning-chances — `EP(cp) = 1/(1+e^(-0.004·cp))`, ±2000 clamp, mate → limits [community]
42. https://chessdesk.app/chess-move-classifications — Great = "18+ win% ahead of the second best" (ChessDesk's own), explicit "ChessDesk implements [Lichess] … Chess.com now uses a separate Expected Points model" [community]
43. https://chess.stackexchange.com/questions/34328/what-is-the-difference-between-a-brilliant-move-and-the-best-move — "winning chances = 50 + 50 * (2 / (1 + exp(-0.004 * centipawns)) - 1)"; "+1 … translates to a 60% winning chance" [community]
44. https://chess.stackexchange.com/questions/41396/is-there-a-way-to-get-blunders-mistakes-and-inaccuracies-using-stockfish — the band table with inclusive/exclusive bounds [community]
45. https://cse.buffalo.edu/~regan/ChessSeminar/CSE702S25Week3B.pdf — "the slope of the v-to-e curve depends on the absolute rating level R"; generalised logistic with A ≈ 0.025, R² > 0.9999 on 100,000 positions [academic]
46. https://cse.buffalo.edu/~regan/papers/pdf/ReganLNCS10000.pdf — "values are 60% more vivid to 2600s-rated players than to 1600s-rated players" [academic]
