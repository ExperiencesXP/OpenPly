# Lichess CC0 starter puzzles

`lichess-starter.csv` contains 300 puzzles selected deterministically from the public Lichess puzzle database. It is bundled so training works offline without downloading the full database.

- Source: https://database.lichess.org/lichess_db_puzzle.csv.zst
- Source snapshot checked: 2026-11-25 (`Last-Modified: Sun, 01 Nov 2026 07:57:40 GMT`)
- Full compressed size reported by the server: **309,751,173 bytes**
- Source header: `PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags,DailyDate`
- Licence, quoted verbatim from https://database.lichess.org/: **“Database exports are released under the Creative Commons CC0 license. Use them for research, commercial purpose, publication, anything you like. You can download, modify and redistribute them, without asking for permission.”**

Only a 16 MiB compressed prefix was used to build this small set; the multi-hundred-MiB database is not bundled. At most 200,000 rows were read. Candidates were partitioned into five rating bands (0–1199, 1200–1499, 1500–1799, 1800–2199, 2200+) and the themes mateIn1, mateIn2, fork, pin, skewer, hangingPiece, backRankMate, discoveredAttack, deflection, trappedPiece, endgame, and opening. Up to five puzzles per band/theme pair were selected by ascending SHA-256 of PuzzleId; any shortfall was filled by the same deterministic ordering. The CSV rows are sorted by rating, then hash and id.

Lichess's setup-move convention is preserved: the FEN is before the opponent's first move in `Moves`; the second move starts the user's solution. Puzzle ids, source game links and opening tags are retained for attribution and traceability.
