# Research wave 1: summary and verification ledger

Seven reports (R1–R7, about 270 KB, around 170 cited sources), written 2026-11-23 by research
subagents and then checked by the orchestrator. The decisions they feed are in
[../docs/review-spec.md](../docs/review-spec.md).

| Report | Scope | Size |
| --- | --- | --- |
| [R1](R1-chesscom-review.md) | chess.com Game Review: every component, flow, coach text, limits, 2024–2026 changes | 34 KB, 23 sources |
| [R2](R2-chessigma-and-others.md) | Chessigma in depth, plus Lichess, WintrChess, Chesskit, Aimchess, DecodeChess, En Croissant | 32 KB, 28 sources |
| [R3](R3-classification-taxonomy.md) | Move classes across all platforms: criteria, colours, symbols, UI; accuracy and rating formulas | 48 KB, 37 sources |
| [R4](R4-time-control-and-clock.md) | Time-control categories, clock analytics, audit of OpenSkak's time analytics | 49 KB, 29 sources |
| [R5](R5-chesscom-integration.md) | Premium surfaces, in-page placements, fair-play and Mozilla policy, redirect UX | 39 KB, 19 sources |
| [R6](R6-review-layouts.md) | Portrait/landscape review layouts on every platform, breakpoints, wireframes | 36 KB |
| [R7](R7-openskak-review-audit.md) | Code audit of OpenSkak 1.0.0's review, its reusable parts and its sidebar | 33 KB |

## Verification ledger (checked by the orchestrator against the primary source)

| Claim | Report | Verdict | How it was checked |
| --- | --- | --- | --- |
| Fair Play Policy: "Do not use chess engines, software of any kind, bots, plugins, browser extensions, or any tools that analyze positions during play." | R5 §4.1 | **Confirmed verbatim** | Fetched chess.com/legal/fair-play |
| Fair Play Policy: "Do not perform any automated analysis or "blunder checking" of your games in progress." | R5 §4.1 | **Confirmed verbatim** | Same page |
| Fair Play Policy carve-out: "it does not apply to your games that are not against other users, such as … bots" | R5 §4.5 | **Confirmed verbatim** | Same page |
| Account action on suspicion: "if we determine or suspect that you have violated …" | R5 §4.5 | **Confirmed verbatim** | Same page |
| chess.com: "Coach is now always at the top of the screen" (2024 Game Review redesign) | R1 §3, R6 | **Confirmed verbatim** | Fetched chess.com/news/view/game-review-design-update |
| chess.com Expected Points bands: Best 0.00, Excellent ≤0.02, Good 0.02–0.05, Inaccuracy 0.05–0.10, Mistake ≤0.20, Blunder above | R3 §1.1 | **Confirmed** | Fetched the support.chess.com classification article (updated 2026-02-09) |
| chess.com Miss definition ("fail to capitalize on your opponent's mistake …") | R3 §1.2 | **Confirmed verbatim** | Same article |
| Apple HIG (macOS): "Avoid placing controls or critical information at the bottom of a window." | R6 §6.2 | **Confirmed via mirrors** | Apple's page is JS-only to the extractor; the sentence is quoted identically by several independent HIG mirrors |
| Mozilla: native-messaging data falls under the add-on consent rules; "Leaking local or user-specific information to … other applications (e.g. through native messaging) is prohibited" | R5 §4.4 | **Quote confirmed; R5's reading downgraded** | Fetched the Extension Workshop add-on policies. The clause sits under privacy protocols, and §6 makes native-messaging data subject to consent and control. It constrains the **whole** bridge (consent, disclosure, opt-in), not specifically during-game analysis. Treat it as a consent requirement, not a ban |
| OpenSkak bug: Black's think times are biased by White's (one shared clock pointer over an alternating series) | R4 §4.3 | **Confirmed in code** | `src/core/pgn.ts:228-232` passes every ply's clock into `deriveThinkTimes`; `src/core/clock.ts:126-142` keeps a single `previous` across both colours |
| OpenSkak bug: `critical` (the only saving move) is treated as a severe grade | R7 §2.3 | **Confirmed in code** | `src/ui/format.ts:154` `SEVERE_GRADES = ["blunder", "mistake", "miss", "critical"]` |
| OpenSkak bug: the retry drill ignores the promotion piece | R7 | **Confirmed in code** | `src/ui/views/review.ts:284` compares `uci.slice(0, 4)` |

Not independently re-checked: per-site screenshots, Chessigma's DOM values (R2 drove the live site
itself), the Lichess source-file details in R3/R4 (cited with file paths, cheap to re-check when the
Rust grading is written), and chess.com's tier limits (R1).

## Corrections applied to the reports' proposals

- **No emoji in the taxonomy.** R3 §9 suggests emoji glyphs (thumbs-up, book). The spec uses drawn
  SVG badges only.
- **No meme tiers by default.** R3 §9 adopts Chessigma's Sigma and Clown; R2 recommends against
  copying Chessigma's renaming. The spec keeps chess.com's names, and Sigma/Clown are an open
  question for the maintainer.
- **Portrait coach placement.** R3 §10.7 puts the coach under the eval graph in portrait; R6 puts it
  above the board. R6 wins, because it is first in reading order and matches the chess.com app
  precedent without its board overlay.
- **In-game opponent card (R5 S1).** R5 calls clock-only scouting during a live game "zero exposure".
  That is too strong: the Fair Play Policy also forbids help from "any other person" and from
  resources, and a live dossier on the opponent is gray. The spec makes it post-game and
  profile-page only by default.

## Cross-cutting findings

1. **The coach at the top is settled.** chess.com moved the coach to the top in 2024 and says so;
   Chessigma does the same; Apple's guideline backs it. Feedback beside the board; controls may sit
   at the bottom, feedback may not.
2. **During-game analysis of human games is prohibited by the plain text** of chess.com's Fair Play
   Policy, whatever the process separation or sealing. Bot games are explicitly carved out.
   Post-game is untouched.
3. **chess.com publishes almost no grading maths.** Only the EP band table and prose criteria for
   Brilliant, Great and Miss. Lichess, WintrChess and Chesskit are open source and give exact,
   citable formulas. OpenPly's grading must be documented and benchmarked, because "parity" with an
   unpublished model cannot be proven.
4. **Chessigma's lead is cross-game, not per-move:** skill ratings per area, a clock report, a
   conversion report, a "why you blunder" taxonomy, an opening report and a tactics collection.
   These fit OpenPly's local archive better than any web tool.
5. **OpenSkak 1.0.0 is solid plumbing with a thin surface** (R7): the parity surface scores about
   4/10 and coaching depth about 3/10. Roughly 2,300 lines of pure TypeScript are reusable. The
   review UI (about 2,400 lines) should be rewritten, not patched.
6. **Real bugs in shipped OpenSkak.** The clock-derivation bias makes every time statistic for Black
   wrong; `critical` is punished as a blunder-like grade; the drill accepts the wrong promotion
   piece. All three are small, testable fixes.
