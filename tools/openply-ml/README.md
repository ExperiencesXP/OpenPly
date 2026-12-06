# OpenPly parity ML experiment

Reproducible training, export and native validation for the 77,696-move public chess.com label
corpus. This lane changes no app classifier. **The primary 77k adoption gate passes. Parent
integration is recommended only as an experimental/shadowed candidate with a rule fallback; direct
local-engine default rollout is not validated (63.51% on the separate enriched plain-row check).**

## Data and protocol

- Source: <https://github.com/Dash1971/open-brilly-finder>, AGPL-3.0.
- Input: `moves-with-context.csv.gz`, SHA-256
  `6edaf4f9034fd21824059c9873203e3ea8754b4866a784597689edfef8423c22`.
- 77,696 rows / 1,005 games. The 64,492 plain rows contain Best, Excellent, Good, Inaccuracy,
  Mistake, Blunder and Miss. Great, Brilliant, Book and Forced (13,204 rows) are excluded: the
  table lacks the second-best gap, sacrifice and book evidence those classes need.
- Split: `FNV-1a-64(game_id) % 5 == 0` is held out, exactly matching grading-6. This gives 52,118
  training rows from 814 games and 12,374 held-out rows from 191 games. No game crosses the split.
- Seed: `20261125`; numpy 2.4.3; scikit-learn 1.9.0. Search depth is not used.
- All 29,649 Best labels have `played_is_best=1`, so Best is deterministic. The learned models
  predict only the other six classes; reported metrics include deterministic Best.

The corpus is bullet/blitz-heavy and strong: median mover Elo 2878, with only 92 rows below 1500.
No low-rating effect is inferred. The owner's small labelled folder was not used for tuning or
selection. A separate spec/parity sanity run was not performed.

## Features and leakage controls

The vector has 33 entries with mover Elo and 32 without. Numeric missing values are NaN and follow
learned missing-value branches. Native inputs are white-relative scores plus `mover_is_white`; the
runtime performs orientation.

| Features | Definition |
| --- | --- |
| `before_score_cp`, `after_score_cp` | Mover-relative played and engine-best scores. Mate maps to +/-7000 cp for score/EP features. Before a move, mate distance has the played move added back, matching grading-6. |
| `score_loss_cp` | Before minus after, not clamped, so same-search noise remains visible. |
| `abs_before_score_cp`, `abs_after_score_cp` | Decided-position magnitude. |
| `ep_before`, `ep_after`, `ep_loss` | Fixed rating-free grading-6 curve: `0.85*L(cp/125) + 0.15*L(cp/3300)`. |
| `ep_core_loss`, `ep_tail_loss` | Loss under the separate 125 cp and 3300 cp logistic components. |
| `before_mate`, `after_mate` | Signed mover-relative mate distance, or zero when no mate is present. |
| `before_is_mate`, `after_is_mate` | Distinguish mate from a centipawn zero. |
| `is_capture`, `is_check` | Binary move facts available at review time. |
| `mover_elo` | Optional rating, only in the `*_rating` variants; no opponent Elo or rating-derived target. |
| `prev_*` | One-hot previous Best/Excellent/Good/Inaccuracy/Mistake/Blunder/Miss/Great/Brilliant/Book/Forced, plus unknown. Previous class is available during sequential mainline review. |
| `time_*` | One-hot bullet/blitz/rapid plus unknown. |

Excluded are `game_id`, row ids, ply identity, UCI/best-UCI, SAN, FEN/position encoding, player
names, search depth and the current label. FEN is used only to obtain the side to move during
training; the native API accepts that as a boolean. No previous-row evaluations are required.

**Dependence on the previous label.** Training uses chess.com's own label for the preceding ply as
`prev_*`, so the model expects a reliable previous class at inference time. Measured on the held-out
games:

| `prev_*` source at inference | Agreement | Balanced recall | Blunder recall |
| --- | ---: | ---: | ---: |
| chess.com's true previous label (as trained and reported) | 94.72% | 87.78% | 71.79% |
| the model's own previous prediction, reviewed sequentially | 94.72% | 87.70% | (not measured) |
| unknown for every row (`previous_class: None`) | 92.67% | 79.28% | 9.4% |

Feeding back the reviewer's own sequential labels is therefore safe, but any caller that cannot
supply a previous class (first move after a variation, an unmapped label) loses almost all Blunder
recall. Always pass the previous move's final label when it exists.

## Models tried

`linear_*` is median-imputed, standard-scaled multinomial logistic regression. `hgb_*` is histogram
gradient boosting (120 iterations, learning rate 0.08, 15 leaves, minimum leaf 25, L2 1.0, 255
bins, no early stopping). `soft_balanced` uses square-root-balanced weights; `balanced` uses full
sklearn balancing; `miss_balanced` gives only Miss its full balanced weight (3.487626825 for this
split) and leaves every other class at 1.0.

| Candidate | Train agreement | Held-out agreement | Balanced recall | Mistake recall | Blunder recall | Miss recall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| linear_rating | 90.38% | 90.04% | 75.96% | 67.42% | 73.62% | 37.80% |
| linear_no_rating | 90.37% | 90.03% | 75.92% | 67.59% | 73.39% | 37.80% |
| hgb_rating | 96.38% | **95.10%** | 85.89% | 75.02% | 81.88% | **49.48% (fails gate)** |
| hgb_no_rating | 96.13% | 95.05% | 85.81% | 75.10% | 81.19% | 49.83% (fails gate) |
| hgb_soft_balanced_rating | 96.29% | 94.82% | 87.00% | 73.02% | 79.82% | 62.89% (fails gate) |
| hgb_soft_balanced_no_rating | 96.06% | 94.79% | 87.05% | 72.26% | 79.82% | 63.57% (fails gate) |
| hgb_balanced_rating | 95.74% | 94.30% | 87.63% | 68.25% | 79.36% | 73.20% |
| hgb_balanced_no_rating | 95.54% | 94.25% | 87.20% | 68.76% | 77.98% | 71.48% |
| **hgb_miss_balanced_rating** | **95.98%** | **94.72%** | **87.78%** | **67.59%** | **71.79%** | **80.41%** |
| hgb_miss_balanced_no_rating | 95.73% | 94.57% | 87.22% | 66.67% | 70.87% | 78.01% |

The unweighted model has the highest raw agreement but is rejected because Miss recall collapses
from grading-6's 72.5% to 49.48%. The selected Miss-weighted model has the highest balanced recall
and the highest agreement among candidates that preserve all three minority recalls. Its exported
JSON is 831,258 bytes (0.79 MiB), well below 5 MB. The rating-free Miss-weighted model is a viable
fallback: removing Elo costs only 0.15 percentage points of agreement, but that small difference is
not evidence about low-rated games.

Full per-class precision/recall and confusion matrices for every candidate are in
`artifacts/candidate-metrics.json`; the selected model JSON also embeds its metrics and provenance.

**Selection bias.** All ten candidates are scored on the same game-held-out 20%, and the selected
model is chosen on that set; there is no separate validation fold inside the training games. The
held-out figures below (and their bootstrap intervals) are therefore slightly optimistic for the
selected model. Candidates differ by about 1 pp, so the effect is likely small, but a fresh split or
an independent corpus is needed for an unbiased estimate.

## Selected model metrics

Held-out class order is Best, Excellent, Good, Inaccuracy, Mistake, Blunder, Miss.

| Class | Support | Precision | Recall | grading-6 recall | Recall delta |
| --- | ---: | ---: | ---: | ---: | ---: |
| Best | 5,718 | 100.00% | 100.00% | 100.00% | +0.00 pp |
| Excellent | 2,670 | 93.41% | 98.16% | 98.70% | -0.54 pp |
| Good | 1,146 | 98.26% | 98.34% | 89.10% | +9.24 pp |
| Inaccuracy | 916 | 96.36% | 98.14% | 82.90% | +15.24 pp |
| Mistake | 1,197 | 84.98% | 67.59% | 49.40% | +18.19 pp |
| Blunder | 436 | 87.92% | 71.79% | 29.40% | +42.39 pp |
| Miss | 291 | 50.65% | 80.41% | 72.50% | +7.91 pp |

- Train agreement: 95.9841%; held-out agreement: 94.7228% (11,721 / 12,374).
- Held-out balanced recall: 87.7769%.
- Agreement gain over grading-6: +5.3228 pp (grading-6: 89.0% train / 89.4% held out).
- 1,000 whole-game bootstrap replicates over the 191 held-out games: agreement 95% percentile CI
  **94.1813–95.2115%**, balanced recall **86.7230–88.8555%**.
- Minority recall 95% CIs: Mistake 64.4391–70.5797%, Blunder 66.8711–76.1803%, Miss
  75.9855–85.0543%.

Selected held-out confusion matrix (rows are chess.com, columns are predictions):

```text
[[5718,    0,    0,   0,   0,   0,   0],
 [   0, 2621,    7,   0,  42,   0,   0],
 [   0,    7, 1127,   6,   6,   0,   0],
 [   0,    0,    8, 899,   9,   0,   0],
 [   0,  178,    4,  24, 809,  28, 154],
 [   0,    0,    1,   4,  44, 313,  74],
 [   0,    0,    0,   0,  42,  15, 234]]
```

For the rating-free Miss-weighted model, agreement is 94.5693% and balanced recall 87.2185%.
Per-class precision/recall are Best 100/100%, Excellent 93.50/98.13%, Good 98.26/98.60%,
Inaccuracy 96.36/98.25%, Mistake 84.36/66.67%, Blunder 87.29/70.87%, Miss 48.30/78.01%.
Its held-out confusion matrix is:

```text
[[5718,    0,    0,   0,   0,   0,   0],
 [   0, 2620,    7,   0,  43,   0,   0],
 [   0,    5, 1130,   5,   6,   0,   0],
 [   0,    0,    8, 900,   8,   0,   0],
 [   0,  177,    5,  26, 798,  29, 162],
 [   0,    0,    0,   3,  43, 309,  81],
 [   0,    0,    0,   0,  48,  16, 227]]
```

## Native runtime and verification

`crates/openply-ml` embeds the 831,258-byte model and uses only serde/serde_json/thiserror. It has
no Python, engine or ML-library dependency. `Features` documents raw inference inputs;
`Model::predict` returns `Result<Prediction, ModelError>`: a label and probabilities ordered
`[Best, *classes]`, or an error if the loaded model's feature order is not the chess.com contract
or a score is not finite. Loading rejects malformed trees (cycles, backward or out-of-range
children, unknown features) and non-finite parameters instead of panicking or hanging. Model floats
are parsed with serde_json's `float_roundtrip`, so thresholds match Python bit for bit.
`Model::predict_vector` is available for pre-engineered vectors and model-conformance tests.

The 121 fixed validation cases include 17 mate rows, missing scores/Elo, unknown categories,
exact threshold ties, leaves and deterministic Best. Identity-bearing CSV fields are not present
in the fixture. Rust feature vectors and probabilities are both compared with Python. Real test
output:

```text
native validation: 121 rows, max probability difference 1.1102230246251565e-16
```

Class mismatches: 0; feature mismatches: 0. The native gate therefore passes.

## Local-engine domain diagnostic (post-selection)

The subsequently supplied `local-eval-sample.jsonl` / `local-eval-sample-analysis.json` contains 600
rows from 285 games, including 370 plain-class rows used here. It is deliberately stratified and
enriched for Great/Brilliant and rare strata; it is not corpus-proportional, no confidence interval
is claimed, and it was not used for model selection or calibration. Full output is in
`artifacts/local-domain-check.json`.

The calibration facts supplied with the sample are: local best UCI matches chess.com exactly on 75%
and top-3 on 94.2%; `chesscom_cp ~= 1.142 * local_cp` is a low-confidence robust raked slope (544 CP
pairs, effective sample about 112), with median raw errors around 12-20 cp. The proposed 0.052 EP
Great gap was selected on its own 96 matched pairs and is not validated; this plain-class model does
not use either Great threshold.

| Diagnostic source (370 plain rows) | Agreement | Balanced recall | Mistake | Blunder | Miss |
| --- | ---: | ---: | ---: | ---: | ---: |
| chess.com evals and Best flag (reference) | 94.59% | 93.40% | 71.11% | 94.29% | 97.14% |
| chess.com evals, local same-search Best flag | 81.35% | 84.54% | 68.89% | 94.29% | 97.14% |
| Unscaled local evals, chess.com Best flag | 74.86% | 67.85% | 55.56% | 77.14% | 74.29% |
| Unscaled local evals, exact-UCI Best flag | 61.89% | 60.95% | 55.56% | 77.14% | 74.29% |
| **Unscaled local evals, OpenPly same-search Best flag** | **63.51%** | **61.38%** | **55.56%** | **77.14%** | **74.29%** |
| 1.142-scaled local evals, chess.com Best flag | 73.78% | 66.43% | 48.89% | 68.57% | 77.14% |
| 1.142-scaled local evals, exact-UCI Best flag | 60.81% | 59.53% | 48.89% | 68.57% | 77.14% |
| **1.142-scaled local evals, OpenPly same-search Best flag** | **62.43%** | **59.96%** | **48.89%** | **68.57%** | **77.14%** |

Same-search Best accepts exact engine choices and identically scored multipv lines. It affects 14
rows and adds eight correct Best moves, but does not resolve the broader shift. The ablations show
both local top-move disagreement and score-distribution effects. Provisional 1.142 scaling lowers
same-search agreement by 1.08 pp and is not adopted. No grading default was changed.

## Reproduce

From the repository root, using the read-only dataset and cache output:

```bash
export OPENPLY_DATA="${OPENPLY_DATA:-D:/dev/.cache/openply/data}"
python -I tools/openply-ml/train.py \
  --csv "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --output-dir "$OPENPLY_DATA/open-brilly-finder/ml/reproduce" \
  --bootstrap 1000 --candidates hgb_miss_balanced_rating

python -I tools/openply-ml/export_native.py \
  --csv "$OPENPLY_DATA/open-brilly-finder/moves-with-context.csv.gz" \
  --model "$OPENPLY_DATA/open-brilly-finder/ml/reproduce/hgb_miss_balanced_rating.json" \
  --output-model crates/openply-ml/model/chesscom-plain-v1.json \
  --output-validation crates/openply-ml/tests/fixtures/native-validation.json

python -I -m unittest discover -s tools/openply-ml/tests -v
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-D:/dev/.cache/rust/openply}"
cargo test -p openply-ml native_predictions_match_python_on_fixed_rows -- --nocapture

python -I tools/openply-ml/local_domain_check.py \
  --sample "$OPENPLY_DATA/open-brilly-finder/local-eval-sample.jsonl" \
  --analysis "$OPENPLY_DATA/open-brilly-finder/local-eval-sample-analysis.json" \
  --model crates/openply-ml/model/chesscom-plain-v1.json \
  --output tools/openply-ml/artifacts/local-domain-check.json --scale 1.142
```

Omit `--candidates` to train every comparison candidate. Training validates the dataset hash and
exact dimensions before fitting. No raw dataset is committed.

## Adoption boundary and open questions

The measured primary gate passes: +5.32 pp agreement, no Mistake/Blunder/Miss recall collapse,
compact export, and native agreement. Recommend parent integration for plain classes only as an
experimental/shadowed candidate with the deterministic rule available as a fallback. Do not use
this model for Great/Brilliant/Book/Forced, and do not make it the local-engine default yet.

Before broad rollout, validate on independent, representative low-rated local-engine games without
tuning to the small enriched sample. The measured local diagnostic is substantially below the
chess.com-eval reference, and provisional scaling did not fix it. Chess.com evaluation scale, local
search depth/horizons and engine top-move agreement remain domain shifts. Miss precision (50.65%)
is intentionally lower than recall (80.41%) under the minority objective and should be reviewed in
the product UI. The rating-free artifact in the cache experiment is a fallback, not an embedded
second runtime model.
