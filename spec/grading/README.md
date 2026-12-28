# Grading golden fixtures

Cross-repo contract for move grading: OpenPly (this workspace, Rust) and OpenSkak (TypeScript) run
the same files and must produce the same answers (PLAN §3.4, spec §3.3 "shared fixtures"). Neither
repository imports the other.

| File | What it pins |
| --- | --- |
| `cases.json` | The classifier alone: `MoveFacts` → `MoveClass` + the band it overrode. Every class and every band edge. |
| `plain-bands.json` | Shared mover ratings, centipawn scores and plain bands for Review, Why Not and Your Mistakes. |
| `short-game.json` | The whole `grade_game` pipeline: a real miniature with hand-built multi-PV evaluations, expected classes, expected points, accuracies, estimates, phases and clocks. |
| `real-brilliant-cases.json` | Real chess.com Brilliant labels and their stored multi-PV evals; currently the ignored-danger 17...Bg5 case. |
| `mate-rules.json` | Raw Stockfish score before and after → class, for every forced-mate transition. Review (Rust) and Your Mistakes (TypeScript) both run it. |
| `obf-dev-subset-games.json.gz`, `obf-dev-more-games.json.gz` | Development games with Chess.com labels and frozen Stockfish 18 lines, for choosing rules. Never the held-out games. The second is rebuilt with `tools/openply-parity/tools/dev_games.py`. |
| `mating-sacrifices.json` | Two real development positions with multiple winning mate lines. One rook sacrifice is fastest and the other ties for fastest. |

## Rules the fixtures encode

- **Band edges are upper-bound inclusive** (spec §3.1, chess.com's table overlaps at every seam):
  Best requires the first choice or an identical score from the same search.
  `<= 0.02` Excellent, `<= 0.05` Good, `<= 0.10` Inaccuracy, `<= 0.20` Mistake,
  otherwise Blunder. Implementations should allow about `1e-9` of slack so that an intended edge
  (`0.60 - 0.58`) does not fall through binary rounding.
- **Precedence** runs from Forced → Book → mate created → Brilliant → Great → Miss → mate lost,
  delayed or shortened → material → loss bands. Each override records
  the band it replaced (`expected_overridden_band`).
- **Expected points** in `MoveFacts` use the rating-conditioned classifier curve from the mover's
  perspective. The game fixture's displayed position values use Lichess's win-percentage curve.
- **Forced moves are excluded from accuracy** in both methods; book moves score as best in the
  chess.com-style accuracy (chess.com states both).
- **Accuracies**: the Lichess method is `(volatility-weighted mean + harmonic mean) / 2` with the
  `+1` per-move term; the values in `short-game.json` were computed from a line-by-line port of
  `AccuracyPercent.scala`, independently of the Rust code.

## Consuming

Rust (`crates/openply-analysis/tests/`): `golden_cases.rs` builds a `MoveFacts` per case and calls
`classify`; `grade_game_golden.rs` deserializes the game and its evals with `serde` and calls
`grade_game`. Both use `include_str!`, so a missing or malformed fixture fails the build.

TypeScript (OpenSkak): parse the same JSON, build the equivalent signals object, and compare class
ids. Class ids are the canonical lowercase names in `openply_core::MoveClass::id` (`brilliant`,
`great`, `best`, `excellent`, `good`, `book`, `inaccuracy`, `mistake`, `miss`, `blunder`, `forced`).

## Real-game mate cases

`real-mate-cases.json` holds two real chess.com games (names removed) with their stored Stockfish
evaluations, graded end to end by `crates/openply-analysis/tests/mate_rules_real_games.rs`. They pin
the forced-mate rules of `docs/review-spec.md` §3.5. Allowing mate in one from -13.99 is a Mistake,
12.Bxd5 giving up mate in 10 for +19.11 is Good, and a non-engine move that loses raw score beyond the
EP ceiling is Excellent, not Best. OpenSkak should replay the same file.

## The chess.com reference set and calibration

`chesscom-reference-games.json` holds real games (names removed where requested) with the stored
multi-PV Stockfish evaluations; `chesscom-reference-labels.json` holds what a reviewer called
specific plies of them:

| Key | Meaning |
| --- | --- |
| `label_source` | Who said it: `chesscom` (the reviewer OpenPly reproduces) or, for a recorded disagreement, another one such as `chessigma`. Default `chesscom`. |
| `chesscom` / `chessigma` | The quoted labels, with a `note` when the quote needs context. Never asserted for a non-`chesscom` source. |
| `target` | What OpenPly must produce: `played_label` for the move played, `best_move_label` for the engine's alternative (`PlyAnalysis::best_class`). Defaults to the `chesscom` block. |
| `checks` | Other plies in the same game. `not` lists forbidden classes and `sacrifice` checks for any positive offer, including one pawn unit. |
| `why` | Why the case exists, quoted in the failure message. |

`crates/openply-analysis/tests/chesscom_reference.rs` replays every case and also measures the
over-call rate of Brilliant and Great per 1000 graded moves over the whole `spec/grading` corpus
plus a scratch archive copy named by `OPENPLY_TEST_ARCHIVE`. A case whose `label_source` is not
`chesscom` documents a difference between reviewers: the harness prints both and asserts only the
`target`.

## Versioning

`rules_version` is `openply-grading-20` and must equal `openply_analysis::RULES_VERSION`. Any change to
a threshold, the precedence or a formula bumps both, and the fixtures change with it — a corpus that
still passes after a rule change without an edit is evidence that the rule did not change.

### What a version bump means for users

A `RULES_VERSION` bump is treated like a schema migration: rare, batched and documented.

- Every bump needs an entry in `GRADING_HISTORY` (`crates/openply-analysis/src/lib.rs`) with
  plain-English highlights; the app shows them in the one-time "Grading updated" dialog.
- Stored engine evaluations are the source of truth, so regrading never reruns Stockfish. The
  dialog's "Update N games now" regrades every game with evals for its own analysis profile in
  batches (`regrade_stale_games`); games without those evals are explicitly marked as needing fresh
  engine analysis instead of being offered a no-op update. "Later" keeps lazy regrade-on-open and
  shows an Insights banner.
- Users with no analysed games under an older version never see the dialog.
- There are no legacy grading versions and no switch back to old ones.

### Checkmates and trapped pieces in `openply-grading-20`

Set `is_engine_best` for a move that gives checkmate, whichever mate the first line shows. A slower
mate than the first line's still follows the mate table. For `sacrificed_material`, a piece is
trapped only when the opponent could win material by taking it where it stands. In check, being
attacked is enough. An even trade no longer names a Blunder's cause.

### Chess.com-style accuracy in `openply-grading-19`

No move class changes. Only the Chess.com-style accuracy is computed differently. The version is new
because stored accuracies are recomputed only when it changes. See the
[report](../../docs/accuracy-chesscom.md).

### Only safe escape, king steps and late pawns in `openply-grading-18`

Set `only_safe_escape` if the move saves a hanging piece and no other move of that piece avoids losing
material to a capture by static exchange. It excludes the move from Great and changes nothing
else. OpenPly looks for it on best moves only. Use false when the board is unavailable, when the mover is in
check and for king moves.

The grading-17 exception for check evasions (first choice, `other_king_reply`, runner-up more than
0.20 EP worse) now also covers king steps above 0.90 EP with fewer than four legal replies.

Pass a `material_lost` of 0 when a loss above 0.20 EP costs exactly one unit and the first two moves of the
reply line are legal and quiet (no capture, check or promotion). The move is then a Mistake, or a Miss
with the 0.20 allowance for losses without material. See the [report](../../docs/grading-18.md).

### Material in lost positions in `openply-grading-17`

Below 0.05 classifier EP, a loss of two or more material units can turn a
small loss into a Mistake. Compare the played line with the saved best
line from the same board, using the existing seven-ply material window
for each. When the best line also sheds at least as much, set the cost
for this penalty to zero and keep the ordinary band. A missing best
continuation cannot waive the penalty. A best line that loses less leaves
the full penalty in place. The [paired trials](../../docs/grading-17-trials.md)
show where the rule helps and where it misses real Mistakes.

### Losses near a band edge in `openply-grading-17`

After a reply that was the engine's first choice, the loss is the mean of the search after the move
and the search after the reply. The search before the opponent's move adds a fifth of the starting
value when it scored that move. In a lost position the material penalty also needs a drop of
60 centipawns. In `short-game.json` this moves the band under ply 4 (Nc6, Book) from Excellent to
Good. See the [report](../../docs/grading-17-errors.md).

### Great eligibility in `openply-grading-17`

Set `other_king_reply` if a legal king move other than the move under review exists
while in check. For a block, any legal king move qualifies. Use false when the
information is missing. In an undecided position, waive the routine check-evasion
exclusion for the engine's literal first choice if this flag is set and the runner-up
loses strictly more than 0.20 EP (1e-9 slack). All other Great conditions still apply.

Set `only_king_move` if the move answers a check with the king's only legal move. This
excludes it from Great whatever the evaluation or the number of blocks. Use false when the
legal moves are unavailable: a false `other_king_reply` alone does not prove it.

`engine_choice` is the engine's literal first choice. When a case omits it, it equals
`is_engine_best`, which also covers ties.

Set `delivers_mate` only if the resulting board is checkmate. This excludes the move
from Great while preserving earlier classifications such as Forced or Brilliant.
A forced mate in an engine line alone leaves Great available. Use false when
the resulting board is unavailable.
See the [validation report](../../docs/grading-17.md).

### Ignoring a new threat in `openply-grading-17`

A near-best move can offer a stationary piece that the opponent just
attacked. Require the previous board to confirm the piece was not already
exposed. Captures, promotions and positions without that history still
need the literal first choice for a pre-existing offer. Repeated offers
remain excluded even for the first choice. Keep the existing safety,
material, loss and alternative checks. See the [move trials](../../docs/grading-17-trials.md).

### Brilliant in `openply-grading-15`

Grading-15 changes only the decisive alternative test. A verified sacrifice can still
qualify when it finds the fastest forced mate and another move also mates. Use two
distinct moves from the original pre-move search. For the first choice, require a
positive mate on the second line as well. A different move must tie the first line's
exact positive mate distance. Apply this to both the played move and the recommended
move. Without raw lines, retain the usual alternative test. The pure `MoveFacts`
interface has no evidence of a second mate.

### Grading-14 rules retained outside the mating exception

- Price a piece offer with legal static exchanges, including promotion gains and the move's
  capture. A pawn loss, even a pawn that just promoted, cannot qualify on its own. A static
  offer survives a declined capture and a line with no immediate payoff (`Idea::Sound`).
- A direct offer can save another piece. A stationary offer must preserve total exposure and
  cannot have been available on the opponent's previous turn. Ignoring an existing threat
  requires the literal first choice. Check evasions can offer only the moved piece. Exclude
  trapped pieces and immediate material offsets as described in [§3.6](../../docs/review-spec.md#36-brilliant-moves-openply-grading-15).
- Require two net pawn units at every rating, or one with a losing capture on the exchange
  square. The first choice tolerates disagreement between searches. Other moves must lose at
  most 0.05 classification EP with no mate transition. All need at least 0.46 EP after.
- Exclude a decisive alternative even for a decoy. Use PV2 for the first choice and PV1 otherwise,
  falling back to PV1 when there is only one line. The limit is the rating-conditioned value of
  +900 cp (until `-16` also 0.95 EP).
- Declined decoys such as **8.Bxf7+** stay Best when declining the offer immediately ends the
  idea; accepted decoys can still qualify. **13.Bf7+** is Best because 13.Nb5 also wins by a queen.
  The quoted labels remain unchanged. **17...Bg5** still earns Brilliant and **10.e5** stays Excellent.

See the [development ablations and held-out audit](../../docs/grading-brilliant.md).

### Earlier versions

`-13` keeps a missed opportunity alive through one engine-confirmed capture and recapture
when the original continuation still applies. The opportunity expires after that turn.
`-11` recognises a pre-existing threat ignored with another piece (Coni35's 17...Bg5 leaves the f5
bishop to Rxf5) but only when the played move is the engine's literal first choice. Newly created
sacrifices keep the near-best tolerance; kjsdiweh's second-line 10.e5 stays Excellent. The real game
and chess.com's label are in `real-brilliant-cases.json` and `chesscom-reference-labels.json`.
`-10` fixes four implementation bugs without changing a band or a class rule: the endgame phase
threshold leaves pawns out of the material count (as documented); chess.com-style accuracy reads the
stored classification loss (`PlyAnalysis::ep_loss`, docs/review-spec.md §3.3) and scores Brilliant
and Great as Best; the static sacrifice signal also works for a move played in check (only the moved
piece can be the offer there); and a checkmated or stalemated position is scored from the board even
when an eval source stored a line (`Mate(0)`) for it.
`-9` makes Miss a missed chance only (an opponent's gift handed back, or a forced mate let go,
with no new damage; docs/review-spec.md §3.8). A collapse with nothing to miss, and any mate walked
into from a position that was not lost, is graded by its loss (usually Blunder). Cases that changed
with it: the `miss_*` family (rewritten; the loss floor is exclusive, so `miss_floor_is_exclusive`
stays an Inaccuracy and `miss_just_above_the_floor` is a Miss), `collapse_with_nothing_to_miss_is_a_blunder`, and
`short-game.json` ply 6 (Nf6, allowing Qxf7#: Miss → Blunder with cause `mate`).
`-8` stores the tuned classification EP loss on each ply for display and accuracy. Lichess before/after display EP and Lichess accuracy are
unchanged; this is a storage/display correction, not a new label band.
`-7` excludes Great on routine check evasions (at least four legal replies, below 0.80 EP and at
most a pawn of SEE gain), queen-winning captures, and positions above 0.80 EP whose second-best is
above 0.50 EP. `great-only-move-corpus.json` ratchets the public-label confusion measurement.
`-6` replaced the classification EP with a chess.com-fitted two-logistic curve, rating-conditioned
and unclamped, moved every threshold into `GradeTuning` (a parity sweep varies them without
recompiling), rewrote the mate rules, Miss (a collapse into a losing position) and the Great gates
(no recapture, not below 0.37 EP) from chess.com's own labels, and retired the give-back Miss
(docs/review-spec.md §3.7). Cases that changed with it: the `miss_*` family, `blunder_deep`,
`blunder_total_collapse`, `brilliant_allowed_at_the_equal_edge`, three new `great_*` cases.
`-4` added the static-exchange sacrifice signal, the second-best "already winning" gate on Brilliant
and the `best_class` counterfactual (docs/review-spec.md §3.6).

## Provenance

- Bands and special-class criteria: chess.com's published help pages (research/R3 §1.1, §1.2), which
  are quoted with their URLs in the rationale of every case.
- Miss: WintrChess wants 70–140 % of the gift returned (`wintrchess-lib`, R3 §4.1). OpenPly has no
  floor since grading-15, and a ceiling of the gift plus 0.10 EP (0.20 when no material goes).
- Sacrifice guards (moving to safety, desperadoes, already-winning): WintrChess
  `classify/lib/classifications/brilliant-move.ts`, `lib/important-move.ts` and
  `utils/analysis/exchanges.ts`, reimplemented on shakmaty; static exchange evaluation per
  chessprogramming.org.
- Expected-points curve: Lichess `WinPercent.scala` via `scalachess` `eval.scala`.
- Accuracy: Lichess `AccuracyPercent.scala` plus `scalalib` `Maths.scala`.
- The Scholar's Mate miniature in `short-game.json` is a real game; its evaluations and clocks are
  synthetic and marked as such in the file.
- `chesscom-parity-kjsdiweh.json` and `spec/parity/kjsdiweh/` come from one public rated chess.com
  Live Chess game (id 187829337638, 2026-11-23), played on the maintainer's own account. Chess.com
  shows the moves, ratings and usernames of finished games to anyone, and the PGN carries only those
  public fields. The per-move labels were transcribed by the maintainer from chess.com's Game Review
  of that game. See `spec/parity/README.md` for what each copy keeps.
- Real games in the other files keep only moves, ratings, clocks and engine evaluations, with the
  players named `white`/`black`. The one exception is the original chess.com PGN of the public game
  in `real-brilliant-cases.json` (Coni35 vs ExperiencePoint, chess.com game 188914880156), whose
  headers are public on chess.com. No email, account data or other private information is stored.

`chess.com` and `Lichess` publish no maths for their closed parts (the EP curve's rating
conditioning, CAPS2, the performance rating). Anything OpenPly had to choose is documented as
OpenPly's own choice in the module docs and in the case rationales.

## Public move-class benchmark

See the [all-class report](../../docs/grading-parity.md). From a Git checkout with Python 3.12
and the pinned Rust toolchain, run `python tools/openply-parity/tools/benchmark.py --check`.
The Python job publishes `target/parity/report.md` and `report.json` as the **grading-parity**
artifact. Use `--out DIR` to choose another directory.

The headline sample is `obf-heldout-games.json.gz`: all 191 open-brilly-finder games originally reserved for evaluation
(and inspected to develop grading-17) (FNV-1a-64(game_id) % 5 == 0), with all 14,904 Chess.com labels and frozen
Stockfish 18 depth-18 MultiPV-3 lines. Every game comes from a Brilliant-gallery account, so
Brilliant and Great are overrepresented. Rebuild it with `tools/openply-parity/tools/obf_heldout.py`
(see its docstring); the lines are scored as a separate sample and never pooled into the headline.

The Rust helper grades all three calibration games, using their original ratings and cached evaluations.
The game sample joins the complete kjsdiweh transcription to `missed-brilliant-bxf7` by ply
and the additional Bg5 label by case, ply and SAN. Alternative moves, internal targets and
unlabelled plies are excluded. The Chessigma observation is shown separately. The second sample
runs the Great/Best feature rows through the classifier with the golden test's defaults.
Its case names identify the source rows. Those inputs lack board positions and exact engine
builds. The combined figures pool counts across these two differently selected samples.

Precision is TP / calls, recall is TP / reference count, F1 is 2 TP / (calls + reference count),
and over-calls are 1,000 × FP / labelled sample size. Undefined ratios are null in JSON.
The JSON includes separate matrices and metrics for each sample.

CI compares every [expected, predicted] pair in `parity-baseline.json`, including additions and
removals. Inspect the printed changes and FENs before acknowledging an intentional change with
`--update-baseline`. Explain the affected positions in the PR and refresh the published Markdown
from the committed grader. Preserve the external labels. Never update the baseline just to pass CI.

### Miss and Blunder in open-brilly-finder

open-brilly-finder's `ccjoin.py` decodes Game Review's numeric class with its own table in the
order of Chess.com's UI (`8: mistake, 9: miss, 10: blunder`); Chess.com publishes no names for
these codes. Chess.com's own evaluations in the same table show that 9 and 10 are the other way
round. Over all 1,005 games, scored with those evaluations and the upstream label text:

| Situation | Upstream `miss` | Upstream `blunder` | Chess.com's definition says |
| --- | ---: | ---: | --- |
| Walks into a forced mate from −1.00 or better | 61 | 7 | Blunder: nothing was there to miss |
| Gives up a forced mate and stays at +3.00 or better | 0 | 51 | Miss: a win let go |
| Gives back an opponent's loss of at least 0.25 EP, ending no more than 0.05 EP below the position before it (Lichess curve) | 102 | 415 | Miss: failing to punish a mistake |

On the training games, 57 % of the upstream `blunder` rows come straight after an opponent's move
that lost at least 0.10 EP, against 21 % of the upstream `miss` rows. Held-out examples (the
fixture's own Stockfish lines): `obf-heldout-022` ply 51 Rxe4+ walks into mate in 9 from −0.06
and `obf-heldout-079` ply 68 Re3 allows mate in one from +2.96 (both upstream `miss`), while
`obf-heldout-006` ply 17 9.fxe5 hands back the gift of 8...g6 (+0.65 → +1.78 for White), ending
at +0.46 (upstream `blunder`).

The held-out fixture (`obf_heldout.py freeze`) and the label-table sweep (`parity_sweep --obf`)
therefore exchange the two names when reading upstream labels; every other class is used as
published. The upstream file and its SHA-256 are unchanged. Not yet corrected: `obf_data.py`,
`fit_parity_curve.py` and `obf_evidence.py` (which pin `grading-6` counts on the uncorrected
labels), `tools/openply-ml` and its committed models, and the Miss and Blunder counts quoted in
`docs/review-spec.md` §3.5 and §3.7.

The baseline change that brought this in touched exactly the 727 held-out rows labelled Miss or
Blunder (291 + 436): only their `expected` class changed, and no prediction did. Held-out
agreement went from 8,371 to 8,641 of 14,904.
