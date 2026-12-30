# openply-mcp

Lets an AI agent get a finished chess game annotated: every move graded by your own Stockfish, with
the comments of OpenPly's coach. It is a small program that speaks the
[Model Context Protocol](https://modelcontextprotocol.io) (MCP) on stdin and stdout.

**It is fully optional.** Nothing in OpenPly starts it, registers it or needs it, and the app behaves
the same without it. It is a separate download, not part of the installers. It never edits the configuration of another
program: you add it to your agent yourself, and remove it the same way. Your games stay out of reach
unless you start it with `--library`.

## Get it

You need Stockfish. If OpenPly already analyses games on this computer, you have it.

Download `openply-mcp` for your system from the
[release page](https://github.com/ExperiencesXP/OpenPly/releases) (from v0.3.0-4), of the same version
as your OpenPly, and unpack it to a folder where it can stay:

| System | File |
| --- | --- |
| Windows | `openply-mcp_…_windows-x64.zip` |
| Linux | `openply-mcp_…_linux-x64.tar.gz` |
| Mac, Apple chip or Intel | `openply-mcp_…_mac.tar.gz` |

It is not signed. On a Mac, allow it once in Terminal, or macOS will not start it:

```sh
xattr -d com.apple.quarantine /full/path/to/openply-mcp
```

OpenPly does not update it. Download it again when you update OpenPly: with `--library` the two
versions have to match.

### Or build it

This needs Rust.

```sh
cargo build --release -p openply-mcp
```

The program is `target/release/openply-mcp`.

## Add it to your agent

Use the full path of the program. On Windows it ends in `openply-mcp.exe`.

**Claude Code**

```sh
claude mcp add openply -- /full/path/to/openply-mcp
```

**Claude Desktop**: Settings → Developer → Edit Config, then restart the app. On Windows, write each
`\` in the path twice.

```json
{
  "mcpServers": {
    "openply": { "command": "/full/path/to/openply-mcp", "args": [] }
  }
}
```

**Codex**

```sh
codex mcp add openply -- /full/path/to/openply-mcp
```

Codex stops a tool after 60 seconds. For long games or deeper analysis, allow more in
`~/.codex/config.toml`:

```toml
[mcp_servers.openply]
command = "/full/path/to/openply-mcp"
tool_timeout_sec = 600
```

## Options

| Option | Meaning |
| --- | --- |
| `--library` | Also let the agent list and read your OpenPly games. Off by default. |
| `--engine <path>` | The Stockfish to use, also as `OPENPLY_ENGINE`. Default: the one OpenPly uses. |
| `--threads <number>` | Engine threads. Default: OpenPly's setting, else 2. |

## Tools

- **`annotate_game`** takes the `pgn` of one finished game. Optional: `side` (`white` or `black`, the
  player the coach speaks to), `preset` (`fast`, `deep`, `maximum`) or `depth` (8 to 24), `language`
  (`en`, `es`, `de`), `personality`, `detail` (`brief`, `normal`, `detailed`), `moves` (`all`, or `key`
  for the important moments only) and `include_pgn`.
- **`list_games`** and **`get_annotated_game`** exist only with `--library`. They are read-only. An
  analysis that OpenPly already has is used as it is; otherwise the game is analysed for this answer
  and nothing is stored.

One game is analysed at a time. The program reports progress and can be cancelled. A game may have at
most 256 KiB and 600 half-moves.

### Example

Call:

```json
{ "name": "annotate_game", "arguments": { "pgn": "[White \"Rook Lifter\"] ... 7. Nd5# 1-0", "side": "white" } }
```

Answer, shortened (an invented game, Stockfish 19, about three seconds):

```json
{
  "white": { "name": "Rook Lifter", "accuracy": 97.2 },
  "black": { "name": "Pawn Storm", "accuracy": 51.1 },
  "result": "1-0",
  "opening": "C41 Philidor Defense",
  "analysis": { "engine": "stockfish 19", "depth": 12, "accuracy_method": "lichess" },
  "summary": "You were better for most of the game, the turning point being Bxd1 on move 5, and you won.",
  "moves": [
    {
      "move": "5. Nxe5",
      "grade": "brilliant",
      "eval": "+2.43",
      "comment": "the queen on d1 is offered. If Bxd1, Nxd1 recaptures. It keeps you on the better side of the position."
    }
  ],
  "pgn": "... 5. Nxe5!! { [%eval +2.43] the queen on d1 is offered. ... }"
}
```

`eval` is from White's side: pawns, or `#2` for a mate in two. `best` names the better move when there
was one.

[`scripts/demo.mjs`](scripts/demo.mjs) makes this call without an agent.

## What goes where

- The program itself sends nothing to the network. It uses no cloud evaluations and no Coach AI model,
  and it opens no port.
- **Your agent's provider sees whatever a tool returns**: the players' names, the moves and the
  comments. With `--library` that includes the list of your games. If you do not want that, leave the
  option out.
- Games read from a screenshot are marked to stay on this computer. They are never listed or returned.
- If OpenPly is installed, the program reads a few of its settings even without `--library`: the
  engine and its limits, the analysis depths, the grading options and the coach's voice. It reads
  nothing else, and no secrets.
- The database is opened read-only. SQLite may create its usual `-wal` and `-shm` files beside it. A
  database from a different OpenPly version is refused, never converted.

## Fair play

Only games with a final result are annotated. An unfinished game is refused, and there is no tool for
a single position: a game from a set-up position needs at least ten half-moves. Do not use this to get help during a game. The program trusts the result written in
the PGN; it cannot tell when somebody has invented one.
