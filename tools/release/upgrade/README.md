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

The file is copied first and never written to, so this also works with your own 0.2.0 archive.
`OPENPLY_NO_KEYCHAIN=1` keeps the run away from keys in your system keychain.

```bash
OPENPLY_NO_KEYCHAIN=1 OPENPLY_UPGRADE_ARCHIVE=/tmp/upgrade/large.sqlite \
  cargo test --release --locked -p openply-app --test upgrade -- \
  --ignored --nocapture an_archive_of_any_size
```

## Versions of a candidate's packages

`0.3.0-1` has to count as older than `0.3.0`, or the final version is refused after the candidate.

| Package | Version of `0.3.0-1` | Older than `0.3.0`? |
| --- | --- | --- |
| Debian, Ubuntu | `0.3.0~1`, written by `../deb-version.sh` (Tauri writes `0.3.0-1`, which is newer) | Yes, tested |
| RPM (not published) | `0.3.0~1`, written by Tauri | Yes, by `rpm.vercmp` |
| Windows MSI | `0.3.0.1`; Windows ignores the fourth number, and Tauri's installer replaces any version | By reading its source |
| Windows NSIS | `0.3.0-1`, compared as semantic versions | By reading its source |
| AppImage, macOS disk image | No version check when the file is replaced | Not applicable |

The app, its tag, the file names and the updater keep `0.3.0-1`.

## Results

Measured in December 2026 on a 4-core Linux container with an optimised build. The archive had 3,000
invented games of up to 99 plies (2,498 analysed with saved evaluations, 250 without) and 200,000
extra puzzles: 409 MB, 1.2 million rows.

| Step | Time |
| --- | ---: |
| Copy before the upgrade | 0.8 s |
| Schema upgrade, 16 to 18 | 0.01 s |
| Rest of the first start | 1.5 s |
| Regrading 2,498 games under grading 17, on request | 5.1 s |
| Restoring the copy | 4.0 s |

The copy runs before the window appears and grows with the archive.

Not covered: Windows, macOS, a slow disk, a real person's archive, evaluations from a real engine and
an archive with the full downloaded Lichess puzzle database (several million puzzles).
