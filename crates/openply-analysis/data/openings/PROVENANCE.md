# Vendored opening data

`a.tsv` .. `e.tsv`, `COPYING.txt` and `README.md` are byte copies from
<https://github.com/lichess-org/chess-openings> at commit
`48a8c0e733facfdc9a3723fe882e51ec28014074` (2026-11-20).

- Data set: "Chess opening names", an aggregated collection of ECO code, English name and a
  representative line per named opening. Files are split by ECO volume.
- Licence: CC0 1.0 Universal (`COPYING.txt`). The upstream README states that, "as a collection of
  facts, this data set is in the public domain" and that whatever the curation effort earns is
  released under CC0.
- Format: tab-separated, header `eco\tname\tpgn`, one opening per line, `pgn` in SAN with move
  numbers.
- Use here: `openply-analysis/src/book.rs` indexes every position and next move in the five
  volumes. It uses the final positions as the source of ECO codes and opening names.

Refresh the vendored files from a newer upstream commit and update the commit hash here.

`continuations.pgn` contains OpenPly's selected extensions in standard algebraic notation.
Each non-comment line starts from the initial position. These lines add positions and next moves
while taking their opening names from the vendored data. Run `cargo test -p openply-analysis book`
to check that the lines can be replayed and that the book indexes their moves.

`grading-book.txt` lists positions where Chess.com's Game Review disagrees with the bundled book
about the Book label. It is derived from the public labels in
<https://github.com/Dash1971/open-brilly-finder> (AGPL-3.0) and holds positions only, with no
players, game ids or links. The 191 held-out benchmark games are excluded. It changes the Book
grade and nothing else: opening names and explorer moves still come from the files above.
Regenerate it with `tools/openply-parity/tools/grading_book.py --obf CHECKOUT --write`.
