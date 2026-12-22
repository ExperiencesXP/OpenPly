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

`master-book.txt` lists 21,535 positions that at least 35 games between rated players reach in the
Lichess broadcasts, <https://huggingface.co/datasets/Lichess/tournament-chess-games> at revision
`03e83b60448d1e648f84186c08a2763bac628cdd`, and that the files above lack.

- Licence: the dataset is CC BY-SA 4.0 (<https://creativecommons.org/licenses/by-sa/4.0/>), credited to
  Lichess. The list is offered under the same licence.
- Changes: only move sequences were read. They were counted by the position they reach within the
  first 36 plies, and positions below 35 games were dropped. The list has no players, events, results
  or counts.
- Use here: a move between two book positions is graded Book, and these count as book positions. Opening names and explorer
  moves do not use it.
- Regenerate it with `tools/openply-parity/tools/master_book.py --download DIR --games DIR --write`, then
  regenerate `grading-book.txt`, which is relative to it.

`grading-book.txt` lists positions where Chess.com's Game Review disagrees with the files above
about the Book label. It is derived from the public labels in
<https://github.com/Dash1971/open-brilly-finder> (AGPL-3.0) and holds positions only, with no
players, game ids or links. The 191 held-out benchmark games are excluded. It changes the Book
grade and nothing else: opening names and explorer moves still come from the files above.
Regenerate it with `tools/openply-parity/tools/grading_book.py --obf CHECKOUT --write`.
