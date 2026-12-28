# Principles

Eight practical rules, evaluated move by move from a played game and its stored grading, with the
exact moves that broke them in the Review and the recurring patterns across your games in Insights.

Code: `crates/openply-principles` (the rules), `crates/openply-insights/src/principles.rs` (the
aggregation), `apps/openply/ui/src/ui/principles.ts` (Review), `ui/insightsRender.ts` (Insights).
Rules version: `openply-principles-3`; it is bumped whenever a heuristic or the score formula changes.

## What this is, and what it is not

* It is OpenPly's own rule set. Every heuristic below is written out in full, runs locally and runs
  no engine: it reads the position before and after each move (`shakmaty`) and the grading OpenPly
  already stored for that move (class, expected-points loss, phase).
* It is **not** Chessigma's algorithm, a copy of it, or an attempt to reproduce its numbers.
  Chessigma's principle scores are proprietary and unpublished; nothing here is derived from them.
  The score is OpenPly's own **-100..100 rule score** (below) and is not comparable with anyone
  else's score or with a rating.
* It makes no claim about what is objectively right in a position. A violation is a coaching
  pointer: the grading said the move cost something *and* the board shows the pattern a beginner's
  rule is about. The engine's own preferred move is quoted whenever it is stored.

## Design rules

1. **Conservative.** A move is only a violation when the grading marked it an **inaccuracy or
   worse** (inaccuracy, mistake, miss, blunder) *and* the board shows the specific pattern. The
   same board pattern on a sound move is never reported. A sound defensive, tactical or forced
   move is therefore never flagged for being passive, a recapture, a king move or a pawn capture.
2. **Evidence, not prose.** Every violation links one real played ply and names the piece, the
   squares, the file or the structure that makes the rule apply.
3. **No opening system is invalid.** Fianchetto, hypermodern and flank openings are legal choices;
   the opening rules are written so that they do not call them wrong (see each rule).
4. **A tactic is not a principle.** When the grading attributes a loss to a hung piece or a
   tactic (a miscounted exchange, fork, pin or skewer, discovered attack, trapped piece, removed
   defender or longer sequence), activity, king safety, rooks and pawns leave the move to the tactic.
5. **Deterministic.** The same game and analysis give byte-identical output. Replay stops at the
   first move that is not legal.
6. **Graded moves only.** A move with no stored grading is never judged, so a game without an
   analysis is *not applicable* everywhere.

## Phases

* **Opening rules** (develop, centre, castle) look at a side's moves in the grading's *opening*
  phase, and always at the first eight moves of each side (plies 1-16), whichever is longer.
* **Middlegame rules** (activity, king safety, trades, rooks, pawns) look at every later move, which
  includes the endgame. Rules that make no sense without queens say so below.

## The eight rules

Severity: **lesson** when the grading called the move an inaccuracy, **serious** when it called it
a mistake, miss or blunder. `kept` counts the moves that followed the rule; `observations` is
`kept` plus violations.

### 1. develop (opening): "Develop pieces"

> Bring each knight and bishop into play before moving a piece twice or sending the queen out.

* *Relevant* while the side still has a knight or bishop on its starting square (b1/g1/c1/f1 or
  b8/g8/c8/f8).
* *Kept*: a knight or bishop leaves its starting square on a move the grading did not mark as an
  inaccuracy or worse.
* *Violation*, with at least two minor pieces still at home, on a quiet move (not a capture, not
  a check, not played in check), when the grading marked the move an inaccuracy or worse:
  * the queen leaves its back two ranks;
  * a knight or bishop that already moved moves again, unless it was under real threat (attacked
    by a cheaper piece, or attacked while undefended);
  * an a- or h-pawn is pushed and attacks no enemy piece;
  * a rook moves.
* *Limits*: castling and moves that are themselves development are never violations. A
  developing move that loses material is not reported here (nothing about the *idea* was wrong).

### 2. centre (opening): "Control the centre"

> Fight for d4, e4, d5 and e5 with pawns or with pieces that aim at them, not with flank moves.

* *Centre control* of a side is the number of its pieces and pawns attacking d4, e4, d5 and e5,
  plus two for each of its pawns standing on one of those squares. Pieces that only aim at the
  centre count, so hypermodern set-ups score as well as classical ones.
* *Kept*: a pawn, knight, bishop or queen move that raises the side's centre control, on a move
  the grading did not mark as an inaccuracy or worse.
* *Violation*: a quiet move the grading marked an inaccuracy or worse, by an a- or h-pawn, a b- or
  g-pawn (except the one-step push from the second rank, the fianchetto), the queen, a rook or
  the king, that does not raise the side's centre control, **when** the side has no pawn on d4,
  e4, d5 or e5 **and** the opponent's centre control is at least two higher after the move.
* *Limits*: it never calls a pawn or piece move to the centre wrong, and a flank move while the
  opponent does not yet hold the centre is not reported. The advice names a legal central pawn
  push when one existed, as a pointer rather than a recommendation.

### 3. castle (opening): "Castle early"

> Castle once your minor pieces are out, and do not give up castling for nothing.

There is no fixed move number: castling is not mandatory when the king is safe.

* *Kept*: the side castles on a move the grading did not mark as an inaccuracy or worse.
* *Violation*, on a quiet, non-checking move the grading marked an inaccuracy or worse:
  1. a king move that ends every remaining right to castle while both queens are on the board;
  2. from move 5 on, with the king still on e1/e8, castling legal *right now*, at most two minor
     pieces undeveloped, no pawn of its own left on the e-file and an enemy rook on the board,
     any move that is not castling.
* *Limits*: a king that stays with a pawn on the e-file, or a rook move that loses only one
  side's castling, is not reported.

### 4. activity (middlegame): "Active pieces"

> Keep knights, bishops and rooks on squares where they have room to move.

* A piece's *room* is the number of squares it attacks that are not occupied by its own side and
  not attacked by an enemy pawn.
* *Kept*: a quiet knight, bishop or rook move on a move the grading did not mark as an inaccuracy
  or worse, after which the piece has at least two more squares than before.
* *Violation*: a quiet, non-checking knight, bishop or rook move, not played in check, graded an
  inaccuracy or worse, after which the piece has at least **three fewer** squares than before,
  when the piece was not under real threat before the move and the grading does not blame a hung
  piece or a one-move tactic.
* *Limits*: a retreat from an attack, a capture and a check are never reported. It does not
  judge long-term piece placement, only a clear loss of room on a move that already cost
  something.

### 5. king_safety (middlegame): "Guard your king"

> Do not strip the pawns in front of your king while enemy pieces aim at it.

* *Shield*: own pawns on the king's file and the two neighbouring files, one or two ranks in front
  of the king. *Attackers*: enemy queen, rooks, bishops and knights attacking the king's square or
  a square next to it.
* Only considered while the king is on its own first three ranks and the enemy queen is on the
  board; castling is never judged here.
* *Kept*: a move the grading did not mark as an inaccuracy or worse, played while at least two
  attackers aim at the king, after which the shield has not shrunk.
* *Violation*: a quiet pawn or king move graded an inaccuracy or worse that makes the shield
  smaller, when at least two attackers aim at the king afterwards, the side was not in check and
  the grading does not blame a hung piece or one-move tactic (mates are not excluded).
* *Limits*: no judgement of pawn storms against the *opponent's* king, of open lines to a king in
  the centre, or of endgame king activity.

### 6. trades (middlegame): "Trade wisely"

> Only trade when the exchange is sound, and avoid trading down when you are behind.

* Uses a static exchange evaluation over **legal** recaptures (so a pinned piece does not defend
  and x-rays appear when they should), in the grading's material scale (P1 N3 B3 R5 Q9).
* *Kept*: any capture (recaptures included) on a move the grading did not mark as an inaccuracy
  or worse.
* *Violation*: a capture by a piece (never a pawn, never en passant), graded an inaccuracy or
  worse, not a recapture, not played in check, when
  * the exchange on that square loses material (static exchange below zero), or
  * the exchange is even, the side is at least two pawn units behind in material, and the captured
    piece is worth at least a knight (trading down while behind).
* *Limits*: pawn captures and recaptures are never reported; a capture that sacrifices material on
  purpose is not reported unless the grading also called the move bad.

### 7. rooks (middlegame): "Rooks on open files"

> Put rooks on files without your own pawns, and keep them off closed files.

* *Kept*: a quiet rook move on a move the grading did not mark as an inaccuracy or worse, to a
  different file on which the side has no pawn (open or half-open).
* *Violation*: a quiet, non-checking rook move graded an inaccuracy or worse onto a file that
  holds one of the side's own pawns, when the same rook had a legal quiet move to a file without
  its own pawns on a square no enemy piece attacks, the destination is not on the enemy's second
  rank, the rook was not under threat and the grading does not blame a tactic.
* *Limits*: rook lifts, seventh-rank invasions, captures and checks are never reported. The file
  state is read from the actual board; nothing is assumed from the pawn structure of the opening.

### 8. pawns (middlegame): "Keep pawns together"

> Do not create isolated or doubled pawns, or split your pawns into more islands, for nothing.

* *Isolated*: no own pawn on a neighbouring file. *Doubled*: more than one own pawn on a file.
  *Islands*: runs of adjacent files that hold an own pawn.
* *Kept*: a pawn move or capture the grading did not mark as an inaccuracy or worse that does not
  worsen the structure and either supports a pawn, joins two islands, removes an isolated pawn or
  leaves the moved pawn connected.
* *Violation*: a pawn move or capture graded an inaccuracy or worse that raises the number of
  isolated pawns, doubled pawns or islands (reported in that order of priority), not in check and
  with no hung-piece or one-move-tactic cause.
* *Limits*: promotions are skipped. Whether a structural weakness is exploitable is not judged
  beyond the grading already calling the move bad; an exchange that wins something concrete is
  already sound in the grading and so is never reported.

## Score, status and severity

For one side and one rule, with `kept` followed moves, `lessons` and `serious` violations and
`observations = kept + lessons + serious`:

```
score = round(100 * (kept - 1 * lessons - 2 * serious) / observations), clamped to -100..100
```

`score` is `null` when `observations` is zero. Status: **not applicable** with no observations;
**kept** with no violation; **broken** when the score is below zero; otherwise **mixed**.

The score is a within-game summary of one rule for one side. It is not a rating, not a percentile
and not comparable between rules (their observation counts differ).

## Review

* **Summary -> Deeper insight -> Principles**: two groups (Opening, Middlegame), both players side
  by side, status and score per principle. A principle expands to its rule, how many checked moves
  followed it and every violation; each violation is a button that jumps to that ply.
* **Step-through**: when the current ply has a violation, a compact "Principle: ..." card with the
  explanation and advice sits at the top of the coach card (landscape rail and portrait alike),
  above the coach's own feedback. In portrait it folds to one line until opened.
* The data is `ReviewBundle.principles` (`GamePrinciples`), produced by the Rust crate in
  `bundle.rs`. The browser preview ships the Rust engine's results for its three fixture games
  (`apps/openply/ui/fixtures/principles/`, regenerated with
  `cargo run -p openply-principles --example eval_json -- <game+analysis.json>`); there is no
  second engine in TypeScript.

## Insights

The loader evaluates the principles for the **archive owner's side** of every analysed game
(practice games are excluded, as for every other insight) and the report carries one row per
principle (`principles: PrincipleInsight[]`, always in the eight-rule order, empty when no
analysed game carries data).

| Field | Meaning |
| --- | --- |
| `games` | games where the rule was checked at least once |
| `observations`, `violations` | checked moves and the ones that broke the rule, summed |
| `games_with_violations` | games with at least one violation |
| `violation_rate` | `violations / observations` |
| `recent_rate`, `previous_rate` | the same rate over the newer and the older half of those games (split by game count, newer half rounded up) |
| `kind` | `weakness` at a rate of 20% or more, `strength` at 5% or less, both only from 20 observations; otherwise `observation` |
| `trend` | `improving` / `worsening` when the two halves differ by at least 8 points, `steady` otherwise, only with at least 10 observations in *each* half; otherwise none |
| `status` | `emerging` below 20 observations; `established` from 20; `resolved` when the older half had at least 20 observations at 20% or more and the newer half has at least 10 observations at 10% or less; `stale` when the newest game behind it is more than 90 days older than the newest game in the report |
| `examples` | at most three, one per game: serious before lesson, then the larger expected-points loss, then the newer game; each is `{game_id, ply, san, title, explanation, started_at}` |

Everything is descriptive. There is **no population baseline**: the cut-offs above are fixed
descriptive thresholds on the owner's own counts, not a comparison with other players, and no
rule is called a weakness or a strength below 20 observations. Strengths are reported as well as
weaknesses (a clean rule with 20 or more observations is a strength). The filters (speed, colour,
period) apply to the principle rows exactly as to the rest of Insights, because the report is
computed from the filtered games.

The UI shows the rows in a Principles panel after "Focus next": a card per rule with the rule
sentence, the violation rate with its sample size and a progress bar towards 20, the newer and
older halves, the trend only when the model has one, and the examples. An example is a link to
`#/review/<game id>?ply=<ply>`; the review route's optional `ply` opens the step-through on that
move, while a plain link or "Start review" still starts at the start position.

## Known limitations

* The rules are heuristics read off the board. They cannot see plans, only the pattern each rule
  names, and they only speak after the grading already said the move cost something.
* A partial (fast-pass) analysis grades fewer moves as inaccuracies, so it reports fewer
  violations; deeper passes refine them in place with the rest of the bundle.
* Games that start from a custom position are evaluated from that position; the opening window
  is still the first eight moves of each side.
* King safety needs the enemy queen on the board; endgame king activity and passed pawns are not
  covered.
* Scores of different rules are not comparable, and a rule with few observations in a game gives
  a coarse score (one violation in one observation is -100 or -200 clamped).
