# R3 — Move-classification taxonomy: chess.com, Chessigma, Lichess, open-source clones

Sources checked: 37. Date: 2026-11-23.

Evidence grades used throughout: **[official]** = the platform's own help/terms/news page; **[source]** = the
project's own code on GitHub (file path cited); **[community]** = forum/blog clone that reproduces
platform behaviour; **`[unverified]`** = my inference, with the reason stated.

---

## 1. chess.com

### 1.1 The model: Expected Points (Classification V2)

| Item | Value | Source |
|---|---|---|
| Model name | "Classification V2 … Expected Points Model" | [1] |
| Definition | "Expected Points uses data science to determine a player's winning chances **based on their rating** and the engine evaluation, where 1.00 is always winning, 0.00 is always losing, and 0.50 is even." | [1] |
| Classified quantity | expected points **lost** by the move (`EP_before − EP_after`, mover's POV) | [1] |
| Curve | not published; rating-conditioned; fitted from game outcomes (chess.com says only "uses data science") | [1] |

The published cutoff table, as rendered by the help-centre page [1] (the HTML table loses some cells in
extraction; the missing cells are restored from a verbatim copy of the same table quoted on
chess.stackexchange [34] and match the 2021–2023 values):

| Classification | Lower | Upper |
|---|---|---|
| Best | 0.00 | 0.00 |
| Excellent | 0.00 | 0.02 |
| Good | 0.02 | 0.05 |
| Inaccuracy | 0.05 | 0.10 |
| Mistake | 0.10 | 0.20 |
| Blunder | 0.20 | 1.00 |

Boundary convention: the table is printed with inclusive-looking limits that overlap at every seam.
Version 1 of this table (community transcription, [34]): "Best: 0 ≤ change ≤ 0, Excellent: 0 < change ≤ 0.02,
… Blunder: 0.20 < change ≤ 1.00" — i.e. lower-inclusive, upper-inclusive on the *harsher* band.
**This is not stated on the official page**, so an implementation must pick and document one convention.

Special classes (rules outside the EP bands) [1]:

| Class | Official rule text |
|---|---|
| Great | "moves that were critical to the outcome of the game, such as **turning a losing position into an equal one, an equal position into a winning one, or finding the only good move** in a position." Plus: "we are more generous in what we call a Great Move for new players compared to higher-rated players." |
| Brilliant | "always the best or nearly best move … We replaced the old Brilliant algorithm with a simpler definition: a Brilliant move is when you find a **good piece sacrifice**. … You should **not be in a bad position** after a Brilliant move[;] You should **not be completely winning** even if you hadn't found the move. We are also more generous in defining a piece sacrifice for newer players." |
| Miss | "when you fail to capitalize on your opponent's mistake and miss the opportunity to gain a winning position, often resulting in an equal or worse outcome. The engine evaluation required to determine a winning, equal, or losing position **varies according to the player's rating**." |

Earlier, stricter Blunder definition still visible in the 2023 launch note: "a blunder must not only drop
the position's evaluation significantly but **also lose material or allow checkmate**" [4]. The current
help page reduces Blunder to the EP band alone [1]; which of the two is live in 2026 is
`[unverified]` — the two statements are inconsistent and chess.com has not published a retraction.

### 1.2 Per-class table (chess.com)

Colour provenance legend: **[css]** = chess.com's own CSS custom properties as dumped from the live site
by a user blog [8]; **[community]** = a clone/glossary that reproduces the badge colours [7][35];
**[brand]** = chess.com brand green, used for the site's own accent.

| Class | Symbol / glyph | Icon shape | Colour (hex) | Criterion | Rating-dependent | Notes |
|---|---|---|---|---|---|---|
| Brilliant | `!!` | filled circle, white `!!` | `#26C2A3` (aqua-300, [community][7][9]); token `--color-classification-brilliant: var(--color-aqua-400)` = `#109888` in the dark theme [css][8] | best or near-best **and** a piece sacrifice that is sound; not losing afterwards; not already completely winning | **yes** — sacrifice "generosity" scales with rating [1] | token exists as aqua-400, but every screenshot reproduces aqua-300; treat `#26C2A3` as the badge colour and `#109888` as the dark-theme token |
| Great | `!` | filled circle, white `!` | `#749BBF` (slate, [community][7]); token `--color-classification-great: var(--color-slate-400)` [css][8] | critical to the result: losing→equal, equal→winning, or the only good move | **yes** [1] | "Sacrifices are not great moves" [community][36] |
| Best | none (star icon) | star | `#81B64C` (green-400, [css][8] = chess.com brand green) | played the engine's first choice | no | same green as Excellent |
| Excellent | thumbs-up 👍 | thumbs-up | `#81B64C` (green-400 [css][8]); one clone reports `#96BC4B` [community][35] | EP loss 0 < x ≤ 0.02, not the top move | no | |
| Good | check ✓ | check mark | `#95B776` [css][8][7] | EP loss ≤ 0.05 | no | |
| Book | book icon | open book | `#D5A47D` (token `--color-classification-book: var(--color-skin-400)`; hex from clone [community][35]) | position is in chess.com's curated opening book; "we are removing moves that are bad" [4] | no | "Book moves are always scored as best" in accuracy [6] |
| Forced | none seen | – | `--color-classification-forced: var(--color-green-400)` [css][8] | single legal move | no | `[unverified]`: the token exists but I found no help-page text or screenshot of a "Forced" badge on chess.com; one community list claims it [36] |
| Inaccuracy | `?!` | filled circle, `?!` | `#F7C631` (gold-300 [css][8][7]) | 0.05 < EP loss ≤ 0.10 | indirectly (EP curve is rating-conditioned) | |
| Mistake | `?` | filled circle, `?` | `#DD7C2C` [css][8]; `#FFA459` [community][7] | 0.10 < EP loss ≤ 0.20 | indirectly | two live values disagree; the CSS token is the more authoritative one |
| Miss | ✗ (X) | X | `#FF7769` (all three sources agree [css][7][35]) | failed to punish the opponent's error / missed a tactic or mate, ending equal or worse | **yes** [1] | introduced 2023; "treat them like puzzles from your own games" [4] |
| Blunder | `??` | filled circle, `??` | `#FA412D` (red-400 [css][8][7]) | EP loss > 0.20 | indirectly | 2023 text adds "and lose material or allow mate" [4] |
| Skill | – | – | `--color-classification-skill: var(--color-blue-300)` [css][8] | unknown | – | `[unverified]` — token only, no documented meaning; may belong to a different feature sharing the palette |
| Tricky | – | – | `--color-classification-tricky: var(--color-purple-300)` [css][8] | unknown | – | `[unverified]`, same caveat |

Official one-line definitions, useful as coach-text seeds [2]:

> "Brilliant: a great move that involves a piece sacrifice · Great: the only good move in a certain
> position—everything else would worsen a player's position significantly · Best: the same move the
> chess engine would play · Excellent: a move that is almost as good as the best move, but it could be
> slightly worse · Good: a move that is not as good as the best or excellent choices but doesn't make a
> player's position bad · Book: a move that's part of opening theory · Inaccuracy: a move that makes the
> player's position slightly worse · Mistake: a bad move that makes the player's position worse ·
> Blunder: a terrible move that makes the player's position significantly worse · Miss: a move that
> misses the opportunity to capitalize on the opponent's mistake"

### 1.3 What the UI attaches (chess.com)

| Attachment | Behaviour | Source |
|---|---|---|
| Coach speech bubble | persistent card with the move explanation; scrollable; names the opening on the first key move; names specific pieces and threats since 2023 | [3][4] |
| Visual explanations | coach draws arrows and highlights squares over the board; hover/click a highlighted word | [3][4] |
| Best-move display | "Show Arrows → Best Move arrows, Coach visualizations, both, or neither"; inside the coach bubble a button offers "Show Fork, Show Lost Piece, Show Checkmate, Show Idea, and more … click 'Best' to see the strongest move" | [3] |
| Retry | "If a key move could have been better, you'll have the chance to 'Retry' the move" — inside the coach bubble, i.e. retry is offered per key move, not per class | [3] |
| On-board badge | "Show Move Classification On Board — Show or hide move classification icons, such as Mistake or Blunder" | [3] |
| Key-move highlighting | "Highlight Key Moves For: you, your opponent, or both" | [3] |
| Report card | performance rating ("an estimate of your level of play based on that single game") + per-phase grades **displayed as move-classification icons**; hovering the icon shows accuracy for that phase | [4] |
| Summary table | counts per class are shown with the badges; the eval graph carries class dots for noteworthy classes only | [7] (clone) |
| Sounds / animation | `[unverified]` — reviewers report distinct review sounds per class, but I found no official statement or source file | – |
| Classification instability | the game-over modal runs a *faster* local analysis than full Game Review, so a badge can change class; mobile vs web and Diamond depth settings also change it | [3] |

---

## 2. chess.com accuracy (CAPS / CAPS2) and performance rating

| Item | Value | Source |
|---|---|---|
| Name | CAPS = "Computer Accuracy Precision Score"; current = CAPS2 | [5] |
| Published method | per-move grade into **five** buckets — "best, excellent, inaccuracy, mistake, or blunder, where each has its own score. **Book moves are always scored as 'best'.** We then mostly **average** everything" | [6] (chess.com's written answers to Say Chess) |
| Adjustments | "smooth out the edges by adjusting for things like **mate-distance** and **reducing the penalty for multiple blunders**" | [6] |
| Distribution | "the majority of scores now fall mostly between 50 and 95" | [5] |
| Not published | bucket point values, mate-distance term, blunder-repetition discount, engine depth ("varies based on player strength and settings") | [5][6] |
| Deliberately excluded | move difficulty, opponent strength, time spent | [6] |
| CAPS1 (2017) | based on count of top moves, inaccuracies, blunders, and "patterns of strength (our own algorithm that determines the sequencing)" | [6] |
| Performance rating ("game rating") | no published formula. Announced with the 2023 report card as "an estimate of your level of play based on that single game" [4]. Community-verified behaviour: the estimate is **anchored to the players' existing ratings** — editing `[WhiteElo]`/`[BlackElo]` in the PGN changes it, and an estimate cannot be produced with no Elo tags at all | [community] forum reports [3]–[4] in §Sources |

That anchoring is the single most important behavioural fact about chess.com's game rating and it is
**not** documented by chess.com.

---

## 3. Lichess

Lichess has **three** classes only, and no positive classes at all. This is a taxonomy choice, not an
omission: judgement is a function of *winning-chance delta*, and a move that does not lose winning chances
is simply unannotated.

### 3.1 Judgements and thresholds — `modules/tree/src/main/Advice.scala`

| Class | Glyph | Threshold (winning-chance delta, 0..1 scale) |
|---|---|---|
| Inaccuracy | `?!` (`Glyph.MoveAssessment.dubious`) | ≥ 0.10 |
| Mistake | `?` (`Glyph.MoveAssessment.mistake`) | ≥ 0.20 |
| Blunder | `??` (`Glyph.MoveAssessment.blunder`) | ≥ 0.30 |

```scala
private val winningChanceJudgements = List(
  .3 -> Advice.Judgement.Blunder,
  .2 -> Advice.Judgement.Mistake,
  .1 -> Advice.Judgement.Inaccuracy
)
```
Criterion in code: `delta = (currentWinningChances - prevWinningChances)` folded to the mover's colour;
the first threshold with `d <= delta` wins, so 0.30+ is Blunder [10]. Author's note on the choice of
0.1/0.2/0.3: "My selections of .1, .2, .3 … are arbitrary. I originally tried .05, .1, .3" [15].

Mate overrides [10]:
```scala
case MateCreated if prevPovCpOrZero < -999 => Inaccuracy
case MateCreated if prevPovCpOrZero < -700  => Mistake
case MateCreated                            => Blunder
case MateLost if povCpOrZero > 999          => Inaccuracy
case MateLost if povCpOrZero > 700          => Mistake
case MateLost                               => Blunder
case MateDelayed                            => None
```
i.e. allowing mate is a Blunder unless you were already losing by ≥7 pawns (then Mistake) or ≥10 (then
Inaccuracy); losing a forced mate is handled symmetrically.

PGN attachment: `Annotator.annotateTurns` writes `glyphs = Glyphs.fromList(advice.judgment.glyph :: Nil)`
plus `advice.makeComment(true)` and a variation of the engine's first 20 moves — so **Lichess's export
attaches the glyph, the judgement word, the eval, and the best line** [16]. Comment shape:
`"(0.17 → 0.05) Inaccuracy. Nf3 was best."` [16].

### 3.2 Win% — `modules/analyse/src/main/WinPercent.scala`

```scala
def fromCentiPawns(cp: Eval.Cp) = WinPercent { 50 + 50 * winningChances(cp.ceiled) }
private[analyse] def winningChances(cp: Eval.Cp) = {
  val MULTIPLIER = -0.00368208 // https://github.com/lichess-org/lila/pull/11148
  2 / (1 + Math.exp(MULTIPLIER * cp.value)) - 1
} atLeast -1 atMost +1
```
[12]; the multiplier comes from a regression over "tens of thousands of lichess games" [14], not from
Stockfish's own win-chance model [15]. Mate maps to `Cp.ceilingWithSignum`, i.e. ±CEILING → 0/100 % [12].

### 3.3 Accuracy — `modules/analyse/src/main/AccuracyPercent.scala`

Per move [11]:
```scala
if after.value >= before.value then 100d
else
  val winDiff = before.value - after.value
  val raw = 103.1668100711649 * Math.exp(-0.04354415386753951 * winDiff) + -3.166924740191411
  raw + 1 // uncertainty bonus (due to imperfect analysis)
.atMost(100).atLeast(0)
```
Note the **`+1` "uncertainty bonus"** — most reimplementations (including OpenSkak and Chesskit) drop it
and land about a point below Lichess.

Game accuracy [11]:
1. `windowSize = ((cps.size - 1) / 10).squeeze(2, 8)`;
2. prepend `windowSize - 2` copies of the first window, then add all `sliding(windowSize)` windows;
3. weight per move = `standardDeviation(WinPercent.raw(window)).squeeze(0.5, 12)`;
4. `weightedMean` of the per-move accuracies with those weights, and `harmonicMean` of the same values;
5. final = `(weighted + harmonic) / 2` — "a mean of volatility-weighted mean and harmonic mean".

Published description matches [13]: "Divide the game into sliding windows … Compute the volatility … weighted
mean … harmonic mean … Take the average of the volatility weighted mean and the harmonic mean".

Benchmark population: "We use games among 2300-rated players as a benchmark to determine empirical winning
chances" [13].

Lichess also computes `phaseAccuracies` (opening/middlegame/endgame) by re-running `gameAccuracy` on each
phase's slice [11] — the same per-phase idea chess.com displays as icons [4].

### 3.4 What Lichess attaches in the UI

| Attachment | Behaviour | Source |
|---|---|---|
| Move-list glyph | `?!`, `?`, `??` only | [10][16] |
| PGN | glyph + `Inaccuracy.`/`Mistake.`/`Blunder.` + `X was best.` + 20-ply variation | [16] |
| Best move | shown as a variation after the bad move, not as a separate "Best" class | [16] |
| Retry | none | [10] (no such concept) |
| Summary | per-player accuracy + inaccuracy/mistake/blunder counts + average centipawn loss `[unverified]`: this is the observed UI but I did not find a source line for the counts | – |
| Colours | glyph colour only (no filled badge); no per-class palette published | `[unverified]` |

**No Brilliant, Great, Critical, Best, Excellent, Good, Book or Forced class exists on Lichess.** Marking
`1. e4` "book" is an opening-name label on the game, not a per-move class.

---

## 4. Open-source clones

### 4.1 WintrChess (`WintrCat/wintrchess-lib`, AGPL-3.0) — the most complete published classifier

Class list, `src/classify/types/Classification.ts` [19]:
```
brilliant, critical, best, excellent, okay, inaccuracy, mistake, blunder, miss, theory, forced, risky
```
`risky` is declared and has constants but is never emitted: "I left in the code but never had time to
implement is the 'Risky' classification … The icon and constant values are already there, but the
classifier does not distribute it" [23].

Thresholds, `src/classify/lib/wpl-classify.ts` [18] — **Win% loss as a 0..1 fraction**:

| Class | Upper bound on WPL |
|---|---|
| best | < 0.01 |
| excellent | < 0.035 |
| okay | < 0.07 |
| inaccuracy | < 0.10 |
| mistake | < 0.20 |
| blunder | else (≤ 1) |

Precedence, `src/classify/classify.ts` [17]: `forced` → `theory` → `miss` → (`best` if the played move
equals the previous node's top move, else mate-to-mate rule, else WPL band) → and only **if** the result is
`best`, upgrade to `brilliant` or `critical`. So no special label can ever attach to a non-best move.

| Special class | Rule (file) |
|---|---|
| Brilliant [20] | move must be "important" (not in check, not a queen promotion, after-move win% below win%(+700cp), and not winning anyway with the second-best move — `important-move.ts` [21]); after-move eval ≥ 0 (never brilliant if you end up worse); at least one of your pieces hanging with `minimumMaterialLoss: 2`; the total hanging material must not *decrease* versus the previous position (kills "moving to safety" brilliants); every capture of a sacrificed piece must not itself lose ≥ max(2, value−1) material or allow mate-in-1; the moved piece must not have been trapped (desperado); not all hanging pieces may be trapped |
| Critical [21] | needs a second engine line; important; played the top move; not a capture of free material; top-vs-second WPL ≥ **0.085** ("in between an inaccuracy and mistake") |
| Miss [22] | reciprocal rule: `prev.winPercentLoss >= 0.10` (the opponent's error) **and** `current.winPercentLoss` between **70 % and 140 %** of that error — i.e. you gave back most of the gift but not catastrophically more |
| Theory | position FEN (board part) present in the bundled openings map |
| Forced | exactly one legal move |

WintrChess has no rating input anywhere in `classify`, and its own TODO list confirms there is **no
estimated-Elo / performance-rating implementation** and that accuracy "is too high" [23].

### 4.2 Chesskit (`GuillaumeSD/Chesskit`, AGPL-3.0)

Class list, `src/types/enums.ts` [25]:
```
Blunder, Mistake, Inaccuracy, Okay, Excellent, Best, Forced, Opening, Perfect, Splendid
```
Colours, `src/constants.ts` [24] — the only open-source project found with a full palette:

| Class | Hex |
|---|---|
| Opening | `#dbac86` |
| Forced | `#dbac86` (same as Opening) |
| Splendid | `#19d4af` |
| Perfect | `#3894eb` |
| Best | `#22ac38` |
| Excellent | `#22ac38` (same as Best) |
| Okay | `#74b038` |
| Inaccuracy | `#f2be1f` |
| Mistake | `#e69f00` |
| Blunder | `#df5353` |

Criteria, `src/lib/engine/helpers/moveClassification.ts` [26], evaluated in this order:

| Class | Rule |
|---|---|
| Opening | position (board part) matches `src/data/openings`; also sets the displayed opening name |
| Forced | `prevPosition.lines.length === 1` (engine returned a single line, used as a proxy for one legal move) |
| Splendid | win% loss ≤ 2 **and** `getIsPieceSacrifice(fen, playedMove, bestPv)` (material walk of played move + best PV; pawn-only swaps of ≤1 don't count; the mover must end down material) **and** not losing (win% ≥ 50 for White / ≤ 50 for Black) **and** the alternative line was not already ≥ 97 % winning |
| Perfect | win% loss ≤ 2, not a simple recapture, not losing/not already winning, **and** either "changed the game outcome" (crosses 50 % with > 10 gain) or "only good move" (≥ 10 better than the best *alternative* line) |
| Best | `playedMove === prevPosition.bestMove` |
| Excellent / Okay / Inaccuracy / Mistake / Blunder | win% delta > −2 / −5 / −10 / −20 / worse (win% **points**) |

Accuracy (`accuracy.ts` [27]) is a faithful port of Lichess's per-move formula (including `rawAccuracy + 1`),
with weights = `ceilsNumber(std, 0.5, 12)` over a window of `ceilsNumber(ceil(n/10), 2, 8)`, and final =
`(weightedMean + harmonicMean(moveAcc, floor 10)) / 2` — Lichess's aggregation, harmonic floored at 10.

Estimated Elo (`estimateElo.ts` [28]) is the only published clone implementation:
```
elo(cpl)        = 3100 * exp(-0.01 * cpl)
cpl(elo)        = -100 * ln(min(elo,3100)/3100)
gameCpl         = clamp(delta cp, 0..1000) averaged per side
if no rating: elo(cpl)
else: cplDiff > 0 ? rating * exp(-0.005 * cplDiff) : rating / exp(-0.005 * -cplDiff)
```
Note it is **explicitly anchored to the supplied rating**, reproducing chess.com's observed behaviour, and
it is CPL-based rather than accuracy-based. Its own source cites a Lichess *forum post* as provenance, so it
is a heuristic, not a derivation.

---

## 5. Chessigma

Chessigma is not open source and publishes no thresholds. Its public statements are self-contradictory,
which matters for anyone copying it.

| Source | Claimed label set |
|---|---|
| Founder's technical post, 2025-05-15 [31] | Sigma, **Awesome**, Best, **Nice**, **Ok**, **Theoretical**, **Strange**, **Bad**, Clown |
| `llms-full.txt`, current [30] | 9-level: "Sigma, Brilliant, Great, Best, Good, Inaccuracy, Mistake, Blunder, Clown" |
| Product page [33] | "Move grades classify every move into one of six categories: Brilliant, Great, Good, Inaccuracy, Mistake, and Blunder" |
| Brilliant explainer [32] | "9-level grading system … from Sigma (the absolute best) down to Clown (the worst)" |

What is actually established:

- All grades are **centipawn-loss based**: "Each grade is calculated from centipawn loss relative to the
  engine's best move" [30]; "Centipawn loss (CPL): difference per move compared to the best line. We use
  this number to classify moves" [31-adjacent guide].
- Accuracy is **not** Lichess's: "Chessigma uses a centipawn-based calculation with Stockfish's raw
  evaluation … The move grades are based on the same engine output but the thresholds vary" [33].
- Depth: "For most moves we stop at depth 14 … When a position matches the Lichess opening book, we reuse a
  cached evaluation that can reach depth 50" [31]. Engine: Stockfish 16/17 wasm, client-side [30][31].
- Sigma is the top class and is *not* defined as a sacrifice: "the 'Sigma' rating captures exceptional moves
  that may or may not involve sacrifices, focusing instead on overall quality and depth" [32].
- "Theoretical" = book [31]; "Brilliant" is retained as a separate class in the llms/product copy, so
  Chessigma appears to run **two parallel taxonomies** (Sigil-style creative names and chess.com-style
  names) depending on surface.

| Aspect | Status |
|---|---|
| Exact CPL thresholds per class | **not published** — `[unverified]` |
| Icons | not published; UI shows colour-coded grades on the eval graph [30] |
| Colours (hex) | **not published** — `[unverified]` |
| Rating dependence | no evidence of any; grading is CPL-based and the accuracy is CPL-based |
| Game rating / estimated Elo | none found; they ship an *Elo calculator* (FIDE/chess.com/Lichess K-factors) for post-game rating change, which is a different thing [30] |
| UI extras | eval graph, opening identification, "engine's best move for every position" [30]; "Critical moments flag the specific positions where the game swung" [33] |

Chessigma's genuine additions over chess.com are therefore **taxonomic, not algorithmic**: a distinct
"catastrophic" bottom tier (Clown) below Blunder, a "Strange"/"Bad" middle tier between Inaccuracy and
Mistake, a "Nice/Ok" split inside Good, and an explicit "Theoretical" class.

---

## 6. Cross-platform criteria comparison

EP loss (chess.com, 0..1 of expected points) vs win% loss (Lichess/Chesskit/WintrChess, in percentage
points) are **different units** — a chess.com 0.10 EP ≈ 10 win% points only near equality.

| Class | chess.com | Lichess | Chesskit | WintrChess | Chessigma |
|---|---|---|---|---|---|
| Brilliant | best/near-best + sound piece sacrifice, sound after, not already winning | — | "Splendid": win% loss ≤2 + sacrifice, not losing, alt line not ≥97 % | best + ≥2 material hanging, not worse after, sacrifice must be real, not trapped/desperado | "Sigma" (exceptional, sacrifice optional) |
| Great | critical to result / only good move, rating-scaled | — | "Perfect": outcome-changing or only-good-move, win% loss ≤2 | "Critical": top move, top-vs-2nd gap ≥ 8.5 WPL, not free capture | "Great" / "Awesome" |
| Best | engine top move | — | played `bestMove` | played `top.move` | engine top line |
| Excellent | EP loss ≤ 0.02 | — | win% loss ≤ 2 | WPL < 0.035 | "Best"/"Nice" |
| Good | EP loss ≤ 0.05 | — | "Okay": win% loss ≤ 5 | "okay": WPL < 0.07 | "Good"/"Ok" |
| Book | curated opening book | — (opening tag only) | FEN in openings table | FEN in openings map | "Theoretical" |
| Forced | token exists, undocumented | — | `lines.length === 1` | one legal move | — |
| Inaccuracy | EP loss ≤ 0.10 | winning-chance delta ≥ 0.10 | win% loss > 5 | WPL ≥ 0.10 | "Strange"/"Inaccuracy" |
| Mistake | EP loss ≤ 0.20 | delta ≥ 0.20 | win% loss > 10 | WPL ≥ 0.20 | "Bad"/"Mistake" |
| Miss | failed to punish opponent error; rating-scaled | — | — (PR adding it was rejected) | opponent's WPL ≥ 0.10 and yours 70–140 % of it | — |
| Blunder | EP loss > 0.20 | delta ≥ 0.30 | win% loss > 20 | WPL ≥ 0.20 | "Clown"/"Blunder" |
| Rating-dependent | **yes**, whole model | no | no (Elo estimate is) | no | no |

## 7. Accuracy and rating formulas side by side

| | chess.com | Lichess | Chesskit | WintrChess |
|---|---|---|---|---|
| Per-move | 5 buckets with hidden point values, mate-distance term, repeated-blunder discount [6] | `103.1668·e^(−0.04354·Δwin%) − 3.1669 + 1`, clamped 0..100 [11] | Lichess port incl. `+1` [27] | own; author says "too high" [23] |
| Game | "mostly average everything" [6] | `(volatility-weighted mean + harmonic mean)/2` [11][13] | same as Lichess, harmonic floored at 10 [27] | weighted, not published |
| Book moves | scored as Best [6] | no book concept | Opening class, scored like any move | theory class |
| Performance rating | anchoring on both players' Elo, formula secret [4] + community tests | none | `3100·e^(−0.01·ACPL)` blended with the supplied rating [28] | none ("roadmap") [23] |
| Per-phase | opening/middlegame/endgame icons with hover accuracy [4] | `phaseAccuracies` computed in source [11] | not implemented | not implemented |

---

## 8. Where OpenSkak's grading deviates or is incomplete

All paths are relative to the OpenSkak repository (`<openskak-repo>`).

1. **No rating dimension anywhere.** `GradeSignals` (`src/analysis/ep/grade.ts:157-174`) has no rating
   field and the EP curve has no rating parameter (`src/analysis/ep/curve.ts:28-43`). chess.com's entire V2
   model is "based on their rating" [1]. This is a structural, not a tuning, gap: every label comparison
   against chess.com is invalid until it exists or is explicitly declared out of scope.
2. **The EP curve is Lichess's win% reused, not chess.com's curve, and the promised calibration does not
   exist.** `curve.ts:80-90` registers `LICHESS_WIN_PERCENT_EP_CURVE` with provenance "Not Chess.com's
   fitted, rating-dependent Classification V2 model", while `design.md:107-110` mandates fitting the curve
   ourselves and publishing the artifact. No such artifact is in the repo.
3. **No `forced` class is ever displayed.** Forced detection exists (`pipeline.ts:115`, `forced` flag), and
   `design.md:185` excludes forced moves from accuracy, but `gradeMove` (`grade.ts:418-457`) has no forced
   branch — a single legal move is graded Best/Excellent like any other. Chesskit emits `Forced`; chess.com
   ships a `--color-classification-forced` token.
4. **`Great` can never reward a save.** `STRICT_RULES.great.minEpBefore = 0.55` (`grade.ts:250`) requires the
   mover to be already winning before the move; chess.com's Great explicitly covers "turning a losing
   position into an equal one" [1]. Chesskit's equivalent (`getHasChangedGameOutcome`) accepts both
   directions.
5. **`Great`/`Critical` are dead without multipv.** `onlyMoveDrop` returns null when `secondBestEp` is null
   (`grade.ts:351-354`), so with a single PV neither label can fire. Chesskit works around the same problem
   by falling back to `lines.length === 1` → Forced, and WintrChess refuses Critical outright
   ("too few engine lines to detect critical").
6. **`Miss` in the strict model only fires on a missed mate.** `evaluateMiss` (`grade.ts:393-410`) requires
   `mateAvailableBefore > 0` and rejects `playedBest`; `acceptMissedWin` is refined-only. chess.com's Miss is
   primarily "fail to capitalise on your opponent's mistake" [1], which OpenSkak therefore labels Blunder or
   Inaccuracy. WintrChess implements exactly the missing rule as a 70–140 % give-back test.
7. **Brilliant is a different algorithm with hardcoded, non-rating heuristics.** `grade.ts:242-258`:
   `minOfferedValue: 3`, `adequatelyDefended` rejection, `minEpAfter: 0.55`, `maxEpBefore: 0.92`,
   `maxEpLoss: 0.02`. chess.com's two published conditions map to the last two, but its "good piece
   sacrifice" is rating-scaled and its soundness test is not "cheapest attacker" logic. Also, the comment at
   `grade.ts:27-45` correctly disclaims parity — but `design.md:112-114` still promises "strict parity by
   default", which the code does not deliver.
8. **`theory` vs `book` is an internal split with no UI meaning.** `grade.ts:425-429` returns `theory` when
   `book.theory` is true, `book` otherwise. Every other platform shows one Book class; two classes need two
   colours, two symbols and two coach strings, and `design.md:92-118` defines neither.
9. **`critical` has no counterpart on chess.com or Chessigma.** It is borrowed from WintrChess. Keeping it is
   fine, but it is an OpenPly-only class and therefore needs its own documented definition; today it exists
   only as `STRICT_RULES.critical` (`grade.ts:251-256`) plus a precedence slot (`grade.ts:438-442`).
10. **The aggregate accuracy is not Lichess's formula, though design.md implies it is.** `accuracy.ts:104-108`
    defaults to `method: "blend", harmonicWeight: 0.75` and `accuracy.ts:141-142` computes
    `0.75·harmonic + 0.25·arithmetic`. Lichess is `(volatility-weighted mean + harmonic)/2` with weights
    `squeeze(0.5, 12)` and a sliding-window standard deviation [11]. `design.md:116` says "Lichess's
    published formula, cited" — true for the per-move term only. The module's own header
    (`accuracy.ts:16-19`) is honest about this, so the design doc is the thing that is wrong.
11. **The per-move accuracy drops Lichess's `+1` uncertainty bonus** (`accuracy.ts:71` vs
    `AccuracyPercent.scala`'s `raw + 1`), so every OpenSkak accuracy is ~1 point below Lichess's for the same
    input. Chesskit includes it.
12. **No performance rating, no per-phase grading.** Nothing under `src/analysis/` computes an estimated
    Elo or phase accuracies; chess.com ships both in the report card [4] and Lichess computes
    `phaseAccuracies` [11]. Chesskit's `estimateElo.ts` is a ready-made reference implementation.
13. **No presentation metadata at all.** `Grade` is a bare string union; there is no colour, icon, coach-text
    pattern, retry eligibility or summary-count table in `src/analysis/ep/*` or in `design.md` §7. Parity work
    has been done on the numbers and none on the surface, which is where users actually compare products.
14. **Two sources of truth for the bands.** `EP_LOSS_BANDS` (`grade.ts:72-79`) and `EP_LOSS_BOUNDARIES`
    (`grade.ts:82-89`) duplicate the same numbers, and `gradeFromEpLoss` (`grade.ts:97-102`) uses only the
    second. They agree today; they will drift.
15. **Boundary convention is chosen but not matched to chess.com.** `grade.ts:18-26` picks
    lower-inclusive/upper-exclusive with `best` = exactly 0. Reasonable and documented, but chess.com's own
    transcription is lower-inclusive/upper-inclusive on the harsher band [34], so a move at exactly 0.02 or
    0.05 will differ by one class. Pick one and record it in the comparability stamp
    (`design.md:87-90`) so cross-platform diffs are explainable.

---

## 9. Proposed canonical OpenPly taxonomy

One row per class. Design rules: (a) every class has a criterion expressed in **EP loss** (0..1, rating-
conditioned curve) with an optional **special rule** on top; (b) special rules are evaluated in the order
shown and always record the band they overrode; (c) colour = chess.com token family so screenshots look
familiar, with `#26C2A3` for Brilliant (the colour users recognise) rather than the dark-theme token;
(d) symbols keep chess annotation glyphs where one exists.

| # | Class | Symbol | Colour | Criterion (EP loss unless stated) | Rating-dep. | UI behaviour |
|---|---|---|---|---|---|---|
| 1 | **Sigma** (= Brilliant, tier 2) | `!!` + ring | `#109888` ring on `#26C2A3` | Brilliant **and** sacrifice ≥ 5 (rook+) or ≥ 2 minor pieces, **and** the only move within 0.02 EP, **and** depth ≥ 22 | yes | rare "once a season" badge; shareable; distinct sound; coach text names the material given and the refutation of each capture |
| 2 | **Brilliant** | `!!` | `#26C2A3` | played best/near-best (≤ 0.02) **and** a sound piece sacrifice (≥ 3, pawns only if rating < 1600) **and** EP after ≥ 0.55 **and** EP before ≤ 0.92 (not already winning) | yes | filled badge; coach bubble explains the sacrifice + the line; arrows to each attacker; counted in summary |
| 3 | **Great** | `!` | `#749BBF` | ≤ 0.02 **and** (only-good-move: best alternative drops ≥ 0.10 EP, or the move flips the result band equal↔winning/losing) | yes (threshold scales) | badge + "the only move" phrasing; best-move arrow shown by default |
| 4 | **Critical** (OpenPly only) | `!` + chevron | `#5C8BB0` | ≤ 0.02 **and** not a free capture **and** top-vs-2nd gap ≥ 0.085 EP-equivalent, in a position that is *not* already decided (0.15 < EP < 0.85) | no | separate toggle (default on); used by the insights engine as a "turning point" marker |
| 5 | **Best** | ★ | `#81B64C` | played the engine's first choice (tie-break: any move equal within 0.005) | no | star; no coach bubble by default (nothing to teach); counted |
| 6 | **Excellent** | 👍 | `#81B64C` | 0 < loss ≤ 0.02, not the top move | no | thumbs-up; coach line only if a named alternative exists |
| 7 | **Good** | ✓ | `#95B776` | ≤ 0.05 | no | check; silent |
| 8 | **Book** | 📖 | `#D5A47D` | position in the opening book (curated, ECO-tagged); book moves never get a worse class | no | book icon; shows ECO + name; link to the line; **not** retry-eligible; counted separately from quality |
| 9 | **Forced** | ⇢ | `#D5A47D` | exactly one legal move (or one legal recapture in a forced sequence) | no | forced arrow; excluded from accuracy by default; not retry-eligible; counted but greyed |
| 10 | **Inaccuracy** | `?!` | `#F7C631` | ≤ 0.10 | indirect | amber; coach text "this lets them …"; retry-eligible |
| 11 | **Mistake** | `?` | `#DD7C2C` | ≤ 0.20 | indirect | orange; retry-eligible; included in "key moves" |
| 12 | **Miss** | ✗ | `#FF7769` | opponent's previous move lost ≥ 0.10 EP **and** this move gives back 70–140 % of that gain (or missed mate / missed forced win) — evaluated before the bands | yes | coral X; coach text names the punishment that existed; retry-eligible; **counted separately from Blunder** |
| 13 | **Blunder** | `??` | `#FA412D` | > 0.20, and (material lost or mate allowed) when the stricter test is enabled | indirect | red; strong sound; retry-eligible; appears on the eval graph |
| 14 | **Clown** (Chessigma's bottom tier, adopted) | `??` + skull | `#B3342F` | > 0.50, or any move that turns a won position (EP ≥ 0.80) into a lost one (EP ≤ 0.30) | no | separate row in the summary; drives the "worst move" card and the drill queue; never used for trash talk in coach text (neutral phrasing) |

Deliberately **not** adopted: chess.com's undocumented `Skill`/`Tricky` tokens (§1.2), Chessigma's parallel
creative names (Sigma-as-top vs Brilliant-as-top — resolved by making Sigma a tier of Brilliant), and the
`theory`/`book` split (collapsed into one class with an ECO subtitle, per §8.8).

Summary table order (the order chess.com and chess.day both use): Sigma, Brilliant, Great, Critical, Best,
Excellent, Good, Book, Forced, Inaccuracy, Mistake, Miss, Blunder, Clown.

---

## 10. Implications for OpenPly / OpenSkak

1. **Put rating into the grading signature before anything else.** `grade(signals, rating)` where rating
   selects the EP curve *and* the Brilliant/Great/Miss generosity. Store it in the engine-profile stamp so
   old reviews stay reproducible (this is the same argument as `design.md:87-90`).
2. **Ship the curve calibration artifact.** Bucket public chess.com games by eval *and rating band*, measure
   points scored, fit, publish with method + residuals. Without it every "parity" claim in §1 is
   unfalsifiable, and OpenSkak's own `curve.ts` provenance text admits the current curve is Lichess's.
3. **Add `Forced` and `Miss` as first-class classes in the type union, the palette and the summary table** —
   both are currently missing (forced) or mate-only (miss). Miss needs WintrChess's 70–140 % give-back rule;
   it is the single highest-value special rule because it is the one class that praises the opponent's error
   *and* your failure in the same card.
4. **Implement Brilliant against chess.com's two published conditions, not against a material table alone**:
   (i) after the move you are not worse, (ii) before the move you were not already completely winning, plus a
   sacrifice test that walks the PV (Chesskit's `getIsPieceSacrifice` is a clean reference) rather than
   counting "hanging pieces" after the move. Support "best or nearly best" as a 0.02 EP tolerance.
5. **Report two accuracies and label them honestly**: `accuracy_lichess` (per-move term *with* the `+1`
   bonus, `(volatility-weighted + harmonic)/2`, phase splits) and `accuracy_openply_strict` (Lichess
   arithmetic minus forced moves). Never call the current blend "Lichess's formula" in UI copy
   (`accuracy.ts:16-19` vs `design.md:116`).
6. **Add the report card**: per-phase grades rendered as classification icons with hover accuracy (chess.com
   [4], Lichess `phaseAccuracies` [11]) and a performance rating. For the rating, use Chesskit's
   `3100·e^(−0.01·ACPL)` shape, anchored to the players' Elo, and label it "estimate" in the UI. It is the
   only published clone implementation and it reproduces chess.com's anchoring behaviour.
7. **Where the coach card goes**: the brief forbids bottom-of-screen coach text. Put the classification badge
   + coach line in a panel anchored to the board's top-right in landscape and beneath the eval graph in
   portrait, with the retry button *inside* that card (chess.com puts Retry inside the coach bubble [3], and
   copying that placement is what makes retry discoverable).
8. **Retry eligibility rule**: offer retry for Inaccuracy/Mistake/Miss/Blunder only, and only when a strictly
   better move exists (not for Forced/Book). chess.com's phrasing "if a key move could have been better" [3]
   encodes exactly this.
9. **Keep `Critical` but hide it by default.** It is OpenPly's differentiator for turning-point detection and
   it feeds the insights engine, but no competitor's users expect it, so it must be an opt-in icon layer
   rather than a 14th row in the always-visible summary.
10. **Do not copy chess.com's badge colours blindly into dark mode.** Their own tokens swap aqua-300 →
    aqua-400 (`#26C2A3` → `#109888`) for contrast [8]. OpenPly needs both a light and dark value per class,
    or Brilliant will fail contrast on a dark board.

## 11. Gaps and uncertainties

- chess.com's EP curve, the rating conditioning, the "completely winning" cutoff, the piece-sacrifice
  generosity curve and the Great threshold are all **unpublished**. Everything in §1 is a description of
  published *text*, never of published *maths*.
- The official cutoff table's Mistake/Blunder lower bounds and Blunder's upper bound were lost in HTML
  extraction from [1]; I restored them from [34] (`[community]`). The values are consistent across every
  secondary source seen.
- chess.com `Forced`, `Skill` and `Tricky` exist only as CSS custom-property names in a user's CSS dump
  [8]; no official documentation or screenshot was found. Treated as undocumented.
- chess.com sounds/animations: no source found; marked `[unverified]`.
- Chesskit's `Forced` detection uses "engine returned one line" rather than "one legal move"; this is a proxy
  and will mislabel positions where the engine was configured for a single PV.
- WintrChess thresholds are read from `wintrchess-lib` (the library, "not currently in use on the live
  WintrChess deployment" [23]) — the live site may still run the older `freechess` classifier. Colours and
  icons for WintrChess are **not** documented here: I did not locate its client-side palette.
- Chessigma publishes two incompatible label sets (§5) and no thresholds, colours or icons. Its review page
  is a client-rendered SPA; I did not attempt to reverse-engineer the bundle. All Chessigma criteria are
  therefore `[unverified]`.
- Reddit's `r/ComputerChess` "How chess.com classifies moves" writeup returned HTTP 403 and could not be
  read; it is cited second-hand by [37] and I did not rely on it.
- Lichess's on-screen summary counts and glyph colours are observed UI behaviour, not sourced code;
  marked `[unverified]` in §3.4.
- **Clone UI attachments are not covered**: whether Chesskit or WintrChess show the best move by default,
  offer retry, play per-class sounds, or count classes in a summary is undocumented in their repos and I did
  not run either app. Only their classification logic, colours (Chesskit) and accuracy/Elo maths are asserted
  here. chess.com and Lichess's attachments are the two the design can safely copy.

## 12. Sources

1. https://support.chess.com/en/articles/8572705-how-are-moves-classified-what-is-a-blunder-or-brilliant-etc — "How are moves classified? What is a 'blunder' or 'brilliant,' etc.?" (updated 2026-02-09) [official]
2. https://www.chess.com/terms/game-review — "Game Review - Chess Terms" [official]
3. https://support.chess.com/en/articles/8584089-how-does-game-review-work — "How does Game Review work?" (2026-09-25) [official]
4. https://www.chess.com/news/view/chesscom-launches-game-review-v2 — "Announcing New Game Review Features…" (2023-03-17) [official]
5. https://support.chess.com/en/articles/8708970-how-is-accuracy-in-analysis-determined — "How is accuracy in Analysis determined?" (2025-06-21) [official]
6. https://saychess.substack.com/p/what-chess-players-need-to-know-about — Say Chess, "What Chess Players Need to Know About Chess.com's Accuracy Score" (2024-05-17), quoting chess.com's written answers [community, quotes official]
7. https://chess.day/articles/move-symbol-glossary — "What Do the Symbols on My Review Mean?" (nine badges + hexes, display order) [community]
8. https://www.chess.com/blog/Burning_Jayden/chess-secret-code-part-2 — user CSS dump of `--color-classification-*` tokens and the aqua/slate/green/gold/skin/red scales (2026-11-23) [community]
9. https://www.chess.com/forum/view/community/what-colour-are-brilliant-moves — thread giving `#26c2a3` for Brilliant (2025–2026) [community]
10. https://github.com/lichess-org/lila/blob/master/modules/tree/src/main/Advice.scala — judgments 0.3/0.2/0.1, mate overrides [source]
11. https://github.com/lichess-org/lila/blob/master/modules/analyse/src/main/AccuracyPercent.scala — per-move accuracy (`+1` bonus), game accuracy aggregation, `phaseAccuracies` [source]
12. https://github.com/lichess-org/lila/blob/master/modules/analyse/src/main/WinPercent.scala — win% logistic, MULTIPLIER −0.00368208 [source]
13. https://lichess.org/page/accuracy — "Lichess Accuracy metric" (formulas, 5-step game accuracy, 2300-rated benchmark) [official]
14. https://github.com/lichess-org/lila/pull/11148 — win-chance regression (cited in `WinPercent.scala`) [source]
15. https://github.com/lichess-org/lila/pull/5337 — "server analysis determines judgements based on winning chances" (threshold rationale: ".1, .2, .3 … are arbitrary") [source]
16. https://github.com/lichess-org/lila/blob/master/modules/analyse/src/main/Annotator.scala — PGN glyph + comment + variation attachment [source]
17. https://github.com/WintrCat/wintrchess-lib/blob/master/src/classify/classify.ts — precedence: forced → theory → miss → best/WPL → brilliant/critical [source]
18. https://github.com/WintrCat/wintrchess-lib/blob/master/src/classify/lib/wpl-classify.ts — `DEFAULT_WPL_THRESHOLDS` 0.01/0.035/0.07/0.10/0.20 [source]
19. https://github.com/WintrCat/wintrchess-lib/blob/master/src/classify/types/Classification.ts — class list incl. unused `risky` [source]
20. https://github.com/WintrCat/wintrchess-lib/blob/master/src/classify/lib/classifications/brilliant-move.ts — hanging-material sacrifice test [source]
21. https://github.com/WintrCat/wintrchess-lib/blob/master/src/classify/lib/classifications/critical-move.ts and `lib/important-move.ts` — 8.5 % WPL gap, "important" gate, 700 cp ceiling [source]
22. https://github.com/WintrCat/wintrchess-lib/blob/master/src/classify/lib/classifications/miss-move.ts — 70–140 % give-back rule [source]
23. https://github.com/WintrCat/wintrchess/blob/master/docs/contributing.md — "not currently in use on the live deployment"; `risky` unused; missing estimated Elo; accuracy "too high" [source]
24. https://github.com/GuillaumeSD/Chesskit/blob/main/src/constants.ts — `CLASSIFICATION_COLORS` [source]
25. https://github.com/GuillaumeSD/Chesskit/blob/main/src/types/enums.ts — `MoveClassification` enum [source]
26. https://github.com/GuillaumeSD/Chesskit/blob/main/src/lib/engine/helpers/moveClassification.ts — Opening/Forced/Splendid/Perfect/Best and −2/−5/−10/−20 win% bands [source]
27. https://github.com/GuillaumeSD/Chesskit/blob/main/src/lib/engine/helpers/accuracy.ts — Lichess port incl. `+1`, window/weights, harmonic floor 10 [source]
28. https://github.com/GuillaumeSD/Chesskit/blob/main/src/lib/engine/helpers/estimateElo.ts — `3100·e^(−0.01·ACPL)` and rating anchoring [source]
29. https://github.com/GuillaumeSD/Chesskit/blob/main/src/lib/engine/helpers/winPercentage.ts — lila win% port, cp clamped ±1000 [source]
30. https://www.chessigma.com/llms-full.txt — current self-description: 9-level system, CPL-based grades, best move per position [official]
31. https://www.chessigma.com/blog/how-chessigma-analysis-works — "Understanding our move labels" (Sigma/Awesome/Best/Nice/Ok/Theoretical/Strange/Bad/Clown), depth 14–50 (2025-05-15) [official]
32. https://www.chessigma.com/blog/brilliant-move-chess — "9-level grading system", Sigma "may or may not involve sacrifices" (2026-03-16) [official]
33. https://www.chessigma.com/products/analysis — six-category description, CPL-based accuracy (self-contradicting §5) [official]
34. https://chess.stackexchange.com/questions/41396/ — verbatim copy of chess.com's cutoff table with the inclusive/exclusive convention [community]
35. https://www.vibecodeapp.com/templates/chess-3d — clone spec: badge glyphs (star/thumbs-up/check/book/X) and hexes incl. Book `#d5a47d` [community]
36. https://www.chess.com/blog/tf0ch/all-types-of-moves-in-game-review — user list of every badge incl. Forced and Interesting (2025-08-12) [community]
37. https://github.com/tausiq2003/analyze-chess — clone citing the r/ComputerChess "How chess.com classifies moves" writeup (403 on direct fetch) [community]
