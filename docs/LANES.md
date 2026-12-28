# Build lanes (wave 2)

> **Historical document.** This records how the early OpenPly build was split between parallel
> workers. It is kept for context; the code, `README.md` and the rest of `docs/` are the current
> reference.

How the OpenPly build is split between parallel workers. Read this before touching code.

## Layout

```
Cargo.toml                    workspace; every dependency version is declared here once
crates/openply-core           domain model, archive (SQLite), ids, time control, envelope
crates/openply-analysis       grading: EP curve, classes, accuracy, game rating, clock, book
crates/openply-engine         UCI parsing, engine process, progressive passes, sealed store
crates/openply-import         PGN, chess.com API, Lichess API
crates/openply-coach          motif detection, coach notes
crates/openply-link           Ply Link native-messaging host (binary `openply-link`)
crates/openply-mcp            optional MCP server for AI agents (binary `openply-mcp`)
apps/openply/                 Tauri 2 app: src-tauri/ (Rust shell) + ui/ (TypeScript, Vite, Chessground)
spec/                         cross-repo contracts: link/ schemas + transcripts, grading/ golden cases
design/fixtures/              real analysed games (JSON) for UI work
```

## Rules for every lane

1. **Frozen contract.** Public types and function signatures that already exist in the crates are
   the integration surface. Implement them; do not rename, remove or change their shape. If a
   contract is wrong, finish what you can and report the needed change in your final answer.
   You may ADD private items, new private modules, and new public helpers.
2. **Own your files only.** Each lane lists the paths it owns. Never edit anything else, including
   the root `Cargo.toml` (ask in your final answer if you need a dependency that is not declared).
3. **Work in your worktree and commit there.** English Conventional Commits, small and frequent
   (`feat(core): ...`, `test(analysis): ...`). Never push, never switch or create other branches,
   never rebase. The orchestrator merges.
4. **Test-first where behaviour is specified.** Every public function gets unit tests; specified
   numbers (thresholds, formulas) get tests that pin them.
5. **Done means:** `cargo fmt --all -- --check`, `cargo clippy -p <your crates> --all-targets -- -D
   warnings` and `cargo test -p <your crates>` all pass in your worktree, and no `unimplemented!`
   remains in your owned files.
6. **No network in tests.** Tests that need HTTP use a local fixture server or recorded responses.
   Engine tests that need Stockfish read the path from `OPENPLY_TEST_STOCKFISH` and are skipped
   (with a printed reason) when it is unset.
7. Shell is git-bash on Windows: native tools need `C:/...` paths. Do not run anything that waits
   forever (servers, watchers) in the foreground.

Local Stockfish for tests: `export OPENPLY_TEST_STOCKFISH=<path-to-stockfish>`. Windows debug builds
also scan `C:/Chess/stockfish` for a development install (see `crates/openply-engine/src/discover.rs`).

## Source of truth

- Product: `IDEA.md`. Bridge and transports: `PLAN.md`. Review behaviour: `docs/review-spec.md`.
- Research with sources: `research/R1..R7` (start with `research/SUMMARY.md`).
- OpenSkak (the extension, TypeScript) at `<openskak-repo>` (a separate checkout): read
  it for ids, envelope and the existing desktop protocol; never edit it from an OpenPly lane.
