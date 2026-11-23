# Game identity golden cases

`cases.json` is generated from OpenSkak's own TypeScript implementation, not hand-computed.
It pins `openply_core::ids` to the exact behaviour of `openskak/src/core/ids.ts` so a game pushed
by the extension, imported from a chess.com/Lichess API and pasted as PGN resolves to one id.

Contents:

| key           | what it pins                                                                  |
| ------------- | ----------------------------------------------------------------------------- |
| `hashCases`   | `hashString` (UTF-16 code units, 24 hex chars) on ASCII, Unicode and 4 KiB input |
| `cases`       | `gameIdentityForParsed`: id, source, external id, alternates, canonical key     |
| `storedCases` | `contentGameIdsForStoredGame`: undated plus UTC-dated content ids               |
| `envelope`    | `openskak.game.v1` / `openskak.games.v1` payloads emitted by `export.ts`        |

The `cases` set covers 35 inputs: plain and Unicode/emoji player names, name case and whitespace
normalisation, a missing and an unknown date, non-standard start FENs (black to move, middlegame),
empty and single-move games, a 160-ply game, all three results, and chess.com/Lichess links with
`/white` and `/black` suffixes, query strings, fragments, mobile subdomains, numeric-only paths and
non-game hosts.

## Regenerating

```sh
node spec/link/fixtures/ids/generate.mjs
```

The script bundles `src/core/ids.ts` and `src/core/export.ts` with the esbuild that is already
installed in the OpenSkak checkout (nothing is installed or written in that repository) and
rewrites `cases.json` plus `crates/openply-core/tests/fixtures/openskak.game(s).v1.json`. Set
`OPENPLY_OPENSKAK_DIR` when the checkout lives elsewhere.

`crates/openply-core/tests/ids_golden.rs` loads `cases.json` and fails on any mismatch, so an
upstream identity change shows up as a failing Rust test rather than a silent archive split.
