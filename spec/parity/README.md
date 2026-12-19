# chess.com parity corpus

One folder per real game whose chess.com Game Review labels are known. The parity test
(`crates/openply-analysis/tests/chesscom_parity.rs`) grades every folder and compares OpenPly's
class with chess.com's, ply by ply.

```
spec/parity/<slug>/
  game.json     openply_core::Game (moves, players, ratings, clocks)
  evals.json    openply_core::GameEvals OpenPly grades from (Stockfish, fixed settings)
  labels.json   chess.com's labels, see below
  source.pgn    optional: the PGN as exported
  labels.txt    optional: the labels as typed, before conversion
```

`labels.json`:

```json
{
  "source": "chesscom",
  "game_id": "chesscom:187829337638",
  "note": "free text",
  "counts": { "white": { "best": 13 }, "black": { "best": 8 } },
  "moves": [ { "move": 1, "white": "book", "black": "book" } ]
}
```

Label ids are OpenPly's `MoveClass` ids: `brilliant great best excellent good book inaccuracy
mistake miss blunder forced`. `counts` (the review's summary table) is optional and used as a
cross-check of the per-move rows. A missing `white`/`black` means "not labelled", not "no move".

Evals must be produced with the settings the app uses for a standard review (recorded in
`evals.json` → `profile`); a parity number measured on different evals is not comparable.

A private corpus with the same layout can be graded too: set `OPENPLY_PARITY_DIR` to its root.
The committed corpus carries the ratchet floor; the private one is reported only.

## Provenance of the committed corpus

`kjsdiweh/` is a single public, rated chess.com Live Chess game: game id 187829337638, 10 minutes,
played on 2026-11-23 between ExperiencePoint (the maintainer's account) and kjsdiwehfiuwehfuew.
Anyone can open a finished chess.com game with its moves, clocks, ratings and usernames, and the
committed files contain nothing beyond those public fields:

- `game.json` stores the moves, clocks and ratings, with the players renamed `white` and `black`.
- `evals.json` is OpenPly's own Stockfish analysis of the game (settings recorded in `profile`).
- `labels.json` was transcribed by the maintainer from chess.com's Game Review of that game.
- The as-typed copy in `tools/openply-parity/tests/fixtures/kjsdiweh-labels-as-typed.txt` keeps
  chess.com's PGN headers verbatim (public usernames, `Link`), because the import tests match labels
  to games through those headers.

The folder name is a short form of the opponent's public username. Keep it: tests and tools refer
to it by name. Add a game to the committed corpus only when its record is public and the labels
were read from a review you are allowed to share. Anything else goes in a private corpus through
`OPENPLY_PARITY_DIR`.

## Building a corpus with `openply-parity`

Run the binary through Cargo (`cargo run -p openply-parity -- …`) or invoke the built
`openply-parity` executable directly:

```text
openply-parity import INPUT_DIR --out CORPUS_ROOT [--force]
openply-parity eval CORPUS_ROOT [--depth N] [--multipv N] [--threads N] [--engine PATH] [--force]
openply-parity report CORPUS_ROOT [--csv FILE] [--json FILE]
```

`import` recursively accepts chess.com `.pgn` exports (including multi-game files), typed `.txt`
labels, mixed label/PGN text files, and corpus-shaped `labels.json` files. Typed rows have the form
`N. white-label, black-label`; class names are case-insensitive and common symbols/synonyms (`!!`,
`!`, `?!`, `?`, `??`, `star`, `theory`, `missed win`, and `only move`) are normalized.
Parenthesised notes are retained on the row. A labels file is matched by chess.com game id/Link,
then by file stem, then by an unambiguous same-file pairing. The importer prints a row per game and
every summary-count or PGN-count discrepancy as a warning. Existing folders are left untouched
unless `--force` is passed.

`eval` uses OpenPly's standard depth-18, MultiPV-3 pass by default, with two engine threads and 512
MiB hash. `--depth` and `--multipv` override those search settings; `--threads` accepts 1 or 2. The
engine comes from `--engine`, `OPENPLY_TEST_STOCKFISH`, or `OPENPLY_STOCKFISH`, in that order.
Games with an existing `evals.json` are skipped unless `--force` is passed. Each game's file is
written through a temporary file and renamed, so an interrupted run can be resumed safely.

`report` grades with `openply_analysis::grade_game` and default grading options, then prints overall
and per-game agreement, the chess.com-to-OpenPly confusion matrix, and per-class recall. `--json`
writes the same aggregate data as JSON. `--csv` writes one row per labelled ply with mover POV
scores as `cp:N` or `mate:N`. `multipv_rank` is 1-based or `none`; `multipv_gap_cp` is blank when
both leading lines do not have centipawn scores. Missing ratings, clocks, think times, and optional
expected-points values are blank.
