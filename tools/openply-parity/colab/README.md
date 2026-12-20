# Under-1500 review sample

Both PGN Elo tags must be positive and below 1500. The sample is disjoint by Chess.com live game ID and by the full sequence of UCI moves. Players can recur, including across splits. This is a convenience sample with many games from the same few accounts.

| Source | Split | Games | Plies | Explicit labels | Player Elo |
| --- | --- | ---: | ---: | ---: | ---: |
| Complete transcripts | Development | 11 | 661 | 661 | 390–830 |
| Complete transcripts | Test | 5 | 617 | 617 | 783–830 |
| Partial PGN marks | Development | 12 | 687 | 160 | 368–1207 |
| Partial PGN marks | Test | 6 | 420 | 58 | 240–1019 |

## Sources and split

[under1500.csv](under1500.csv) pins public source files by repository, commit, path and SHA-256. Resolve each source relative to `https://raw.githubusercontent.com/`. A separate PGN digest identifies a sibling `partita.pgn` for transcripts without an embedded PGN. No upstream code runs. The importer strips player names, links, comments, timestamps and variations.

- The complete panel uses all 16 non-historical [ChessProfessor transcripts](https://github.com/carlopognant-spec/ChessProfessor/tree/6004046e4d3b571790270c5dc71da340035959ff/Partite) from `Confermate` and `Validazione/Confermate`. Keep the author's five reserved validation games in test. These are human transcriptions of Chess.com reviews. Check every ply and SAN against the PGN before accepting the Italian category. The development sample includes 21 Blunders, 29 Misses and 64 Inaccuracies.
- The separate diagnostic uses public Chess.com analysis PGNs from 2025–26 found through GitHub code search for `chess.com/analysis/game/live/` in PGN files. Keep only the main line and explicit review glyphs or effects. In these exports $1, $2, $3, $4, $6 and $9 mean Great, Mistake, Brilliant, Blunder, Inaccuracy and Miss. Unmarked moves have unknown labels. Precision, F1 and gate decisions require the complete panel.
- For the additional games, group by whether the higher Elo reaches 1000. Sort each group by SHA-256 of UTF-8 `20261220:<live game ID>` and reserve the first floor(n/3) games for test. No label enters the split. During collection, game IDs and move sequences were checked for overlap with the earlier OpenPly samples, including the independent replay in [grading-15](../../../docs/grading-15.md).

The full-label gates cover a narrow rating range. Treat small changes as tentative and report the two panels separately. Keep test grading sealed until one candidate has been frozen on development data.
