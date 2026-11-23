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
- Use here: `openply-analysis/src/book.rs` embeds the five volumes with `include_str!` and plays
  each line once to build an EPD → opening map (`std::sync::OnceLock`).

Do not edit these files by hand. To update, re-download the same five files from a newer upstream
commit, update the commit hash here, and re-run the crate's tests (`book::tests` pin a handful of
lines: King's Pawn Game, Sicilian Defense, Najdorf, Ruy Lopez and the Morphy Defense).
