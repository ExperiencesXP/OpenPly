# Which Brilliant disagreements can the rules explain?

Grading-15 keeps grading-14's sacrifice detector, expected-points curve, Best tolerance and
loss bands. It lets a verified sacrifice earn Brilliant when it finds or ties the fastest
forced mate and another move also forces mate. Both scores must come from distinct moves in
the same pre-move search. [Rule and controls](review-spec.md#36-brilliant-moves-openply-grading-15)

## What we can observe

The [data sources and field definitions](../tools/openply-parity/tools/README.md#what-the-public-game-and-review-data-expose)
distinguish public game records from published Game Review exports. All 1,254 Brilliants
in the latter were marked as the review's first choice. None includes a second-best line.
We can identify exactly which OpenPly checks failed. The reference does not reveal the
reviewer's internal thresholds or its reasons for declining a Brilliant.

The audit used the **final** grading-14 classifier, including the declined-decoy guard,
on 191 historical games. It agreed on 190 Brilliants, missed 49 and gave 36 extra.
A move can fail more than one check. The table counts each disagreement once.
The right column uses the previous archived review score signed for the player moving,
with a positive mate included. The +3 margin is descriptive.

| Grading-14 disagreement | All positions | Mover at least +3 |
| --- | ---: | ---: |
| Sacrifice requirement alone | 34 | 23 |
| Winning alternative alone | 6 | 6 |
| Sacrifice and alternative | 1 | 1 |
| Sacrifice and move quality | 2 | 1 |
| Alternative and move quality | 1 | 1 |
| Move quality alone | 3 | 2 |
| Unsafe outcome alone | 2 | 0 |
| Extra OpenPly Brilliant | 36 | 20 |
| **Total** | **85** | **54** |

The 34 sole sacrifice failures include 11 with no qualifying static offer, seven
non-first choices ignoring earlier danger, seven stationary offers offset by other
material, six repeats, two one-unit offers and one direct offer offset by a larger
capture. All 36 extra calls passed both rules. Chess.com chose Best 16 times,
Excellent nine, Great seven, Inaccuracy three and Book once. Both engines ranked
22 of the 36 first. A ranking difference alone cannot explain those calls.

## Development only

Each row changes one check starting from grading-14. All other checks and the actual
fallback grade come from the Rust replay. Counts show shared Brilliants / extra calls.
The 120 depth-18 Stockfish 18 games have 152 reference Brilliants in 8,908 moves.
The separate 339 Stockfish 19 smallnet games have 433 in 26,614 moves.

| Check | SF18 | SF19 |
| --- | ---: | ---: |
| Grading-14 | 111 / 22 | 307 / 56 |
| Require the moving piece to be offered | 95 / 20 | 269 / 46 |
| Require two net units | 91 / 20 | 261 / 49 |
| Accept one net unit regardless of capture gain | 113 / 22 | 309 / 57 |
| Let non-first choices ignore existing danger | 111 / 22 | 316 / 65 |
| Allow repeated offers | 113 / 26 | 310 / 60 |
| Remove the direct material offset | 116 / 28 | 318 / 74 |
| Waive the offset if acceptance opens the capture line | 113 / 25 | 315 / 62 |
| Waive it on a newly opened line for the first choice only | 113 / 23 | 312 / 60 |
| Exclude alternatives from +5 | 94 / 15 | 238 / 43 |
| Ignore the ceiling when an alternative is recorded | 124 / 24 | 331 / 80 |
| Allow the fastest mating offer against any recorded alternative | 121 / 22 | 317 / 58 |
| **Allow the fastest mating offer when another move mates** | **119 / 22** | **315 / 57** |

The sacrifice changes either reduced precision on one panel or lost correct labels.
Accepting one unit unconditionally changed only five labels. The mating exception was
the only relaxation here to raise both precision and recall on both panels. It corrected
16 Best labels and added one false positive, **56...d2** in extra-046. The lower-rated
development games had two reference Brilliants, both already correct. Requiring a direct
offer would have lost one.

We [froze the mating exception](https://github.com/ExperiencesXP/OpenPly/commit/a8862c129c2f69cd4263d101af89c986271235a1)
before scoring the reserved panel. No sacrifice change was combined with it.

## Frozen comparison

| Panel | Games | Moves | Reference Brilliants | Shared before → after | Extra before → after | Brilliant F1 before → after | All matches before → after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Development SF18 | 120 | 8,908 | 152 | 111 → 119 | 22 → 22 | 77.89 → 81.23% | 5,333 → 5,341 |
| Development SF19 | 339 | 26,614 | 433 | 307 → 315 | 56 → 57 | 77.14 → 78.26% | 15,153 → 15,160 |
| **Reserved SF19** | **354** | **27,200** | **429** | **317 → 324** | **53 → 53** | **79.35 → 80.40%** | **15,586 → 15,593** |
| Historical SF18 | 191 | 14,904 | 239 | 190 → 192 | 36 → 36 | 81.72 → 82.23% | 8,790 → 8,792 |
| External SF18 tactical windows | 339 | 2,553 | 303 | 244 → 247 | 66 → 66 | 79.61 → 80.19% | 1,494 → 1,497 |
| Under 1500 development | 11 | 661 | 2 | 2 → 2 | 0 → 0 | 100 → 100% | 404 → 404 |
| Under 1500 test | 5 | 617 | 1 | 0 → 0 | 1 → 1 | 0 → 0% | 400 → 400 |
| Calibration | 1 | 61 | 0 | 0 → 0 | 0 → 0 | — | 46 → 46 |

Every change was **Best → Brilliant**. On the reserved panel, seven different games
gained a correct label. Historical examples were 27...Rxh2+ (022/54, two mates in two)
and 26.R1e7+ (120/51, two mates in six). Both were winning at the +3 margin.
Historical agreement on those Brilliants rises from 128/148 to 130/150 OpenPly calls
against 162 reference labels. There were no Blunder → Mistake, Inaccuracy → Good,
Inaccuracy → Best or other weaker-grade transitions anywhere in these panels.

| Unchanged gate | Reserved SF19 | Historical SF18 | External SF18 | Under 1500 development | Under 1500 test |
| --- | ---: | ---: | ---: | ---: | ---: |
| Blunder recall | 411/574 | 204/291 | 22/29 | 15/21 | 9/14 |
| Miss recall | 350/806 | 184/436 | 17/46 | 13/29 | 9/22 |
| Inaccuracy F1 (reference count) | 38.37% (1,744) | 38.12% (916) | 37.80% (132) | 36.92% (64) | 48.84% (42) |

[All classes and confusion matrices](grading-parity.md) cover the historical and
calibration corpora. The compiled grader matched the frozen prediction on all 81,518
labelled moves across these eight panels. The comparison concerns played labels.
Unplayed recommendations use the same rule and have separate regression tests.

The reserved panel is disjoint for this experiment, though the underlying collection
was used in earlier grading-14 research. Most larger samples come from Brilliant
galleries. The external sample contains selected tactical windows. These results cannot
establish ordinary-game prevalence. In particular the 16 complete lower-rated games
are too sparse to validate this change for beginners. **26.Bxd5** remains Best because
of the immediate material offset. It is a different move from the **12.Bxd5** regression
where losing mate in ten costs a Good grade.

## Reproduce

Use Python 3.12 with `chess==1.11.2`, Cargo and a [pinned public checkout](../tools/openply-parity/tools/README.md#what-the-public-game-and-review-data-expose).
The baseline example at `9a884c7` adds diagnostics to grading-14. Build it once and
keep the binary separate. Run the following from the OpenPly root with the original
Colab ZIP in the parent directory. Omit the Colab and cache arguments to skip only
the under-1500 panel. No new Stockfish searches are needed.

```bash
git worktree add --detach ../openply-g14 9a884c77f7a3a76389d11997cdaa28b8d9d2fdf3
cargo build --manifest-path ../openply-g14/Cargo.toml --release --locked -p openply-analysis --example parity_sweep
cargo build --release --locked -p openply-analysis --example parity_sweep
cargo build --release --locked -p openply-parity --bin openply-parity
parity=tools/openply-parity/tools
baseline=../openply-g14/target/release/examples/parity_sweep
python "$parity/brilliant_evidence.py" --obf ../obf --split dev --out ../dev.json.gz
python "$parity/brilliant_study.py" --grader "$baseline" --verify --extra ../dev.json.gz \
  --colab ../openply-under1500-v1.zip --cache ../audit-cache --out ../development.json
python "$parity/brilliant_evidence.py" --obf ../obf --split check --out ../check.json.gz
python "$parity/brilliant_study.py" --grader "$baseline" --verify --final --obf ../obf \
  --extra ../check.json.gz --colab ../openply-under1500-v1.zip --cache ../audit-cache --out ../final.json
cargo test --locked -p openply-analysis -p openply-coach -p openply-parity
python -m unittest discover -s "$parity" -p 'test_*.py'
python "$parity/benchmark.py" --check
```

The two study outputs include input digests, the source commit, per-class results,
transition counts by reference, changed moves and gate checks. `--verify` compares the
compiled grading-15 predictions with the frozen rule on every labelled move.
