# Under-1500 review sample

The [completed comparison](../../../docs/grading-15-under1500.md) records
the data checks, freeze and results. The reserved games have now been used
for evaluation. Use this notebook to reproduce the collection protocol.

Both PGN Elo tags must be positive and below 1500. The sample is disjoint by Chess.com live game ID and by the full sequence of UCI moves. The 16 complete reviews involve nine accounts. One appears in 13 games, including games on both sides of the split. The partial sample involves 26 accounts, two of which recur across splits.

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

The full-label gates cover a narrow rating range. Treat small changes as tentative and report the two panels separately. Use fresh disjoint games for a future test.

## Run and return

Open [under1500.ipynb](under1500.ipynb) in Colab on a CPU runtime and choose **Runtime → Run all**. Enable `SAVE_TO_DRIVE` first for checkpoints that survive runtime replacement. The notebook verifies the pinned source and engine before running. Return only **`openply-under1500-v1.zip`**. Keep the ZIP out of Git.

To reproduce on Linux x86-64 with AVX2, use a checkout of `e34c702f0d113ce6dd8a0d0f6b33d77cf7448e59` with Rust 1.99.1 and Python 3.12. Run from that checkout in a virtual environment.

```sh
python -m pip install chess==1.11.2
cargo build --release --locked -p openply-parity --bin openply-parity
cargo build --release --locked -p openply-analysis --example parity_sweep
python -u tools/openply-parity/tools/under1500_run.py \
  --cache "$HOME/.cache/openply/under1500" --work "$HOME/openply-under1500"
```

The runner uses the same depth-18 MultiPV-3 pass as the app. Each of two workers runs a separate Stockfish 18 AVX2 process per game with one thread and 512 MiB hash. Valid checkpoints are reused only under matching source, manifest, seed and engine settings.

| ZIP member | Contents |
| --- | --- |
| `metadata.json` | Commit, manifest digest, seed, split membership, software versions, engine settings and file hashes |
| `development.json` | Baseline, five isolated changes, combinations and defaults. Includes complete-panel metrics, gates and paired transitions plus a separate count of matches and transitions on marked moves |
| `dev-evals.json` | Anonymous game records, reference labels and frozen development evaluations for replay |
| `test-evals.json` | Anonymous game records and frozen test evaluations without labels or predictions |

The [replay commands](../../../docs/grading-15-under1500.md#reproduction)
verify the original returned files and join test labels from the pinned
manifest by the SHA-256 of the space-separated UCI main line (`Review.name`).
A new run can have different metadata. The replay pins the three data
members from the archived run to avoid mixing experiments.

## Later reviews

[later-reviews.csv](later-reviews.csv) pins 27 more public reviews, found after grading-16 was frozen.
[later_reviews.py](../tools/later_reviews.py) imports them the same way: main line only, no names, links or
comments. They have been used for the grading-16 comparison and a check of the rating slope ([results](../../../docs/grading-16.md#more-reviews-found-afterwards)). They are not
part of the under-1500 split above. Some of the repositories have no licence, so the files are fetched, not copied.
