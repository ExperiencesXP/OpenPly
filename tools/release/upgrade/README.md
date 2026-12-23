# Upgrade test

Proves that an archive written by OpenPly 0.2.0 survives the upgrade. `make-archive-0.2.0.rs` is
built inside a checkout of tag `v0.2.0`, so 0.2.0's own code writes every table. All players, games
and notes are invented, and the evaluations come from a small material search, not an engine.

| What | Where |
| --- | --- |
| Test that runs in CI | `apps/openply/src-tauri/tests/upgrade.rs` |
| The 0.2.0 archive it uses (12 invented games) | `apps/openply/src-tauri/tests/fixtures/openply-0.2.0.sqlite.gz` |
| Generator | `make-archive.sh`, `make-archive-0.2.0.rs` |
| A disk that really is full (Linux, root) | `full-disk.sh` |

The test compares a hash of every row of every table before and after the copy, the schema upgrade,
the first start, regrading and a restore of the copy.

## Write an archive

```bash
git fetch origin tag v0.2.0 --no-tags
tools/release/upgrade/make-archive.sh /tmp/upgrade/empty.sqlite 0           # a first start
tools/release/upgrade/make-archive.sh /tmp/upgrade/small.sqlite 12          # the fixture
tools/release/upgrade/make-archive.sh /tmp/upgrade/large.sqlite 5000 200000 # games, extra puzzles
```

Woodpecker sets are drawn at random, so two runs differ in those rows. To replace the fixture, run
`gzip -9n` on the small archive.

## Upgrade an archive of any size

The file is copied first and never written to, so this is safe with your own 0.2.0 archive.

```bash
OPENPLY_UPGRADE_ARCHIVE=/tmp/upgrade/large.sqlite \
  cargo test --release --locked -p openply-app --test upgrade -- \
  --ignored --nocapture an_archive_of_any_size
```
