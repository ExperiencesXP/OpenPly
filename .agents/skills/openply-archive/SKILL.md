---
name: openply-archive
description: Change OpenPly SQLite migrations, Library writes, PGN edits, retained evaluations or revision-based Insights caches. Use for upgrade failures, lost metadata and stale analysis after edits or sync.
---

# Preserve archive state

Work against temporary databases. Read `crates/openply-core/src/archive.rs` (and its topic submodules under `crates/openply-core/src/archive/`) alongside `crates/openply-core/tests/archive.rs`. Trace the write and the read that should observe it. Choose the relevant checks below.

## Upgrade a database

- For a schema change, advance `SCHEMA_VERSION` and append a guarded step in `migrate`. Fresh archives also traverse earlier steps. Leave released migrations intact.
- Keep the immediate transaction, the second version read under the write lock and rejection of newer databases. Other processes can open the same archive. Keep the final `user_version` update in the transaction.
- Seed a representative old schema and row, open through Archive, verify retained values and defaults, then reopen. Cover a new database too. Follow `a_v8_archive_gains_revisions_and_its_rows_start_at_zero` for the upgrade pattern. Check partial legacy schemas when touching tables that may be absent.

## Edit a game

Follow `save_game_pgn_with_outcome`. Keep the stale-editor check against stored PGN and update time inside the transaction. Preserve identity, alternate IDs, tags, favourite, user colour and the first original PGN across repeated edits. Test a conflicting save and a later sync.

Distinguish three cases using `analysis_inputs_match` and `PositionEdit::between`.

| Edit | Expected result |
| --- | --- |
| Analysis inputs unchanged | Keep the analysis |
| Inputs changed, positions unchanged | Clear derived grades and keep position evaluations |
| Positions changed | Clear stale grades and retain only reusable evaluations |

For the last case, edit twice before reanalysis. Check that the second edit filters previously retained positions. Trace `get_retained_evals` into `apps/openply/src-tauri/src/queue/worker.rs` (rooted at `apps/openply/src-tauri/src/queue.rs`) and verify the resulting seed. For bulk writes, force a failure partway through and verify rollback.

## Check cache validity

Inspect the revision triggers and `list_games_with_revisions`. If adding a column that affects a cached result, check the trigger's change predicate. If adding a separate table, trace how its changes reach the cache key. Test a real change and an identical rewrite. The analysis revision must follow the row returned by `get_analysis` without a profile, including when another profile exists.

Run from the root.

```sh
cargo test --locked -p openply-core --test archive
cargo test --locked -p openply-core
```

For queue changes, build the UI as described in the root README and run `cargo test --locked -p openply-app`. Report which upgrade paths and invalidation cases were exercised.
