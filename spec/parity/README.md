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
