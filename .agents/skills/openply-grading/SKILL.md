---
name: openply-grading
description: Diagnose disputed OpenPly move classes, expected-point losses, grading parity failures or unsupported coach explanations. Use when changing grade_game, rule thresholds, golden fixtures or tactical alternatives.
---

# Reproduce one disputed ply

Record the starting position, ply, side to move, played move, stored engine lines before and after, and observed grade and note. Use fixed evaluations so a new engine search cannot change the example.

## Find the first divergence

- **Correct facts, wrong class.** Inspect the grade module in `crates/openply-analysis/src` and the precedence in `spec/grading/README.md`. Add a minimal `MoveFacts` case in `spec/grading/cases.json`. Check the class and overridden band. For a threshold, test the edge and values on either side outside rounding tolerance.
- **Wrong facts or history.** Trace `grade_game` in `crates/openply-analysis/src/lib.rs`. UCI scores use the side to move. Compare both positions from the mover's perspective. Displayed `ep_before` and `ep_after` can use a different curve from classifier `ep_loss`. Test with a game sequence, using `spec/grading/short-game.json` as a model. For a missed follow-up, include the intervening reply and a truncated-line control.
- **Right class, misleading note.** Follow `coach_notes` into `crates/openply-coach/src/ply.rs` and `lesson.rs`. Replay the played and recommended branches separately from the same pre-move board. Verify each reply is legal in its branch. Keep later SAN moves as text and make only the playable first alternative interactive. Test the claimed payoff and a missing or illegal continuation where the claim must disappear.

## Maintain the shared contract

For changed thresholds, precedence or formulas, bump `RULES_VERSION` and follow the versioning section of `spec/grading/README.md`. Find consumers with `rg 'rules_version|openply-grading-' spec/grading crates/openply-analysis`. Check versioned corpora including `great-only-move-corpus.json`. Explain changed expectations from the chess position or rule before editing them. Preserve external reference labels. Leave grading versions alone for wording-only changes.

Run relevant checks from the root.

```sh
cargo test --locked -p openply-analysis --test golden_cases --test grade_game_golden
cargo test --locked -p openply-analysis --test chesscom_parity -- --nocapture
cargo test --locked -p openply-analysis -p openply-coach
```

Report the before and after grade or note and the negative control. For parity claims give the corpus, matched plies and denominator. Limit conclusions to that sample.
