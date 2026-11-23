# Import fixtures

Everything here is a real recording, not invented data. The servers are only ever reached from the
`#[ignore]`d live tests in `tests/live.rs`; the rest of the suite serves these files from a
`127.0.0.1` listener (`tests/support/mod.rs`).

| file | source | what it pins |
| --- | --- | --- |
| `lichess/thibault.pgn` | Lichess PGN export, 10 games of `thibault` (2026-11-21 and earlier), CRLF as downloaded | Lichess header set (`Event` "rated blitz game", `Site` `…/game/<id>`, `GameId`, `UTCDate`/`UTCTime`, `WhiteElo`, `ECO`/`Opening`, `Termination`), `{ [%clk H:MM:SS] }` after every move, a multi-game collection |
| `lichess/thibault.ndjson` | `GET https://lichess.org/api/games/user/thibault?max=3&pgnInJson=true&clocks=true&opening=true&moves=true` (2026-11-23), verbatim | the NDJSON export shape: `id`, `speed`, `rated`, `createdAt`, `players.*.user.name/title` + `rating`, `opening.eco/name/ply`, `pgn` with clocks |
| `chesscom/archives.json` | `GET https://api.chess.com/pub/player/erik/games/archives` (2026-11-23), trimmed to the four newest months | the archive list format: `{"archives": ["https://api.chess.com/pub/player/<user>/games/<year>/<month>", …]}`, oldest first |
| `chesscom/2026-11.json` | `GET …/player/erik/games/2026/11` (2026-11-23), trimmed to three games: one daily, one rapid, one bullet, all other keys verbatim | the monthly archive shape: `url`, `pgn`, `uuid`, `time_class`, `time_control`, `rated`, `start_time`/`end_time` (seconds), `white`/`black` with `username` + `rating`, `rules` |
| `pgn/chesscom_{daily,rapid,bullet}.pgn` | the `pgn` field of those three archive entries, byte for byte | chess.com PGN conventions: `[Site "Chess.com"]`, `[Link "https://www.chess.com/game/live/<id>"]`, `[CurrentPosition …]`, `[Timezone "UTC"]`, `[UTCDate]`/`[UTCTime]`/`[StartTime]`, `[EndDate]`/`[EndTime]`, `TimeControl` `600` / `60+1` / `1/604800`, `{[%clk 0:09:52.8]}` with a tenth of a second, and daily clocks whose hour field counts days (15:07:20) |

Two observations from the recordings that the code and tests depend on:

- chess.com **live** archive entries carry `end_time` but no `start_time`; the PGN's
  `UTCDate`/`UTCTime` is the better start time there, so `end_time` is only a last resort.
- chess.com daily games put a per-move allowance in `TimeControl` (`1/604800` = one week a move),
  and their `%clk` readings run past 24 hours.

Recorded on 2026-11-23. To refresh a file, re-run the same public request with the `OpenPly/…`
User-Agent and keep the body unchanged.
