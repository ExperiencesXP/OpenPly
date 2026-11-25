# Local Stockfish plain-label model

This is a measured local-trained candidate, **not an app rollout**. The previous
`chesscom-plain-v1.json` artifact and `Model::embedded()` remain unchanged. The new artifact is
`crates/openply-ml/model/chesscom-local-plain-v1.json`, loaded explicitly with
`Model::local_embedded()` and `Model::predict_local()`.

## Data and game-held-out protocol

Inputs are read-only and raw JSONL is never committed:

- `local-eval-corpus.jsonl`: 6,000 rows, SHA-256
  `925055fbaef62532488f202df381b86c74c9019e6e21cedd3c2c483cc0883026`.
- `local-eval-sample.jsonl`: 600 earlier diagnostic rows, SHA-256
  `47aec7914377c41889d1f9d573a6c9212459bccab0d9e01824d6cac3c44dbb41`.

The loader validates the hashes, exact 6,000/600 dimensions, corpus label quotas and unique
`game_id+ply` keys. It includes Great/Brilliant/Book/Forced only in source validation; the model
trains and scores the 5,100 + 370 = **5,470 plain rows from 895 games**. No position is duplicated
across the two files.

`FNV-1a-64(game_id) % 5 == 0` is held out, exactly as grading-6. Combined-source splitting is by
game before any fitting:

| Partition | Rows | Games | Best | Excellent | Good | Inaccuracy | Mistake | Blunder | Miss |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Train | 4,629 | 728 | 2,099 | 943 | 411 | 361 | 473 | 199 | 143 |
| Held out | 841 | 167 | 370 | 194 | 95 | 53 | 84 | 25 | 20 |

No game crosses the partition. Training excludes 1,925 deterministic-Best rows from the learned
fit, leaving 2,704 rows; deterministic Best is restored at prediction time. A locally non-Best row
whose chess.com label is Best remains a valid learned-Best example, so the exported class list
contains Best and is not blindly prefixed with another Best class.

Seed: `20261126`; numpy 2.4.3; scikit-learn 1.9.0. The owner's game was never used for fitting,
selection, calibration or raking.

### Corpus weighting

The sample is deliberately stratified. Training rakes over labels, time class, rating bucket and
tactical/quiet to the full source-corpus marginals (labels restricted to plain classes). Its raked
effective sample size is 1,837.33. Held-out estimates rake over labels, time class and
tactical/quiet; effective size is 594.24 and marginal error is below `2e-15`.

**Rating raking is impossible on held-out rows:** every held-out mover is at least 2100. The 92
rows below 1500 are all in training. Raw and raked numbers therefore do not validate low-rating
generalisation. Time/tactical targets are global corpus marginals, not label-conditional targets.

## Features and leakage controls

`openply_ml.local_features` computes 51 features with Elo and 50 without:

- mover-relative best, played same-search and after scores; raw same-search/after loss and the
  public analysis adapter's classification loss (played line, otherwise the larger of after-search
  loss and third-line floor);
- absolute scores, combined/core/tail Expected Points and corresponding losses;
- second-best score and best-minus-second CP/EP gaps;
- signed mate distances and mate flags for best, played, second and after scores;
- played MultiPV rank/presence, exact engine-choice and same-search Best flags;
- capture, check, previous class, optional mover Elo and time class.

Persisted local scores are already White POV. Both before and after values are multiplied only by
the mover-colour sign; an additional after-move flip would be wrong. Local before-mate distances
already describe the before search and do not receive the original CSV's synthetic extra ply.
Tests pin White/Black equivalence, mate handling, absent played lines and identity-free native
inputs.

Chess.com evaluations/depth, game id, ply, player names, SAN, FEN encoding, UCI identity and search
depth are not model inputs. FEN supplies only the mover colour. Capture/check are move facts;
previous class is available during sequential review. Great/Brilliant/Book/Forced are out of scope.

## Baselines on identical rows

All models and rules score the same 841 held-out records:

- **grading-6:** the Rust `grading6_baseline` example uses public `MoveFacts`, `GradeTuning`, mate
  handling and `classify_with`. Its same-search/last-line loss selection ports the documented
  analysis adapter. Second-best evidence is enabled. Raw Great results are projected to the
  classifier's `overridden_band` for this plain-only comparison (410 raw Great results across all
  5,470 rows). Forced/Book and sacrifice/recapture evidence are outside this plain baseline.
- **chess.com model:** `chesscom-plain-v1.json` uses the existing `local_feature_row` adapter and
  local same-search Best rule. Its previous model file, embedded runtime and 121-case fixture are
  unchanged.

| Model | Raw agreement | Raked agreement | Balanced recall | Mistake recall | Blunder recall | Miss recall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| grading-6 | 62.0690% | 61.2410% | 50.9937% | 34.5238% | 40.0000% | 50.0000% |
| chess.com-trained previous | 63.1391% | 62.5176% | 53.4081% | 45.2381% | 48.0000% | 50.0000% |
| **local linear_raked_soft** | **65.3983%** | **66.6364%** | **53.6520%** | **45.2381%** | **56.0000%** | **55.0000%** |

## Candidates and negative results

`linear_*` is median-imputed (with missing indicators), standard-scaled multinomial logistic
regression. `hgb_*` is histogram gradient boosting with 120 iterations, learning rate 0.08, 15
leaves, minimum leaf 25, L2 1.0 and no early stopping. `raked` uses corpus sample weights.
`soft` uses square-root-balanced class weights, `balanced` full balancing and `miss` Miss-only
full balancing. Selection maximises raw held-out agreement among candidates whose
Mistake/Blunder/Miss recalls are all at least grading-6; balanced recall breaks ties.

| Candidate | Train | Raw held-out | Raked | Balanced recall | Mistake | Blunder | Miss | Preserved |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| linear_raw | 69.28% | 64.21% | 64.61% | 50.46% | 45.24% | 52.00% | 40.00% | no |
| linear_raked | 68.35% | **65.87%** | 66.27% | 51.48% | 50.00% | 56.00% | 35.00% | **no** |
| **linear_raked_soft** | 68.20% | **65.40%** | 66.64% | 53.65% | 45.24% | 56.00% | 55.00% | yes |
| linear_raked_balanced | 67.44% | 64.21% | 65.48% | 54.46% | 41.67% | 56.00% | 70.00% | yes |
| hgb_raw | 91.27% | 65.16% | 66.14% | 51.84% | 53.57% | 48.00% | 35.00% | no |
| hgb_raked | 83.43% | 64.21% | 65.62% | 52.24% | 50.00% | 48.00% | 45.00% | no |
| hgb_raked_soft | 83.58% | 65.16% | **66.96%** | 54.29% | 46.43% | 52.00% | 55.00% | yes |
| hgb_raked_miss | 83.84% | 64.45% | 65.71% | 52.34% | 45.24% | 44.00% | 50.00% | yes |
| hgb_raked_balanced | 83.30% | 64.33% | 66.17% | 53.94% | 44.05% | 56.00% | 50.00% | yes |
| hgb_no_rating_raked | 82.11% | 63.73% | 64.34% | 52.18% | 51.19% | 52.00% | 45.00% | no |
| hgb_no_rating_raked_soft | 82.18% | 63.26% | 64.60% | 52.17% | 45.24% | 52.00% | 50.00% | yes |

The highest-agreement candidate without a minority constraint, `linear_raked`, is rejected because
Miss recall falls to 35%. HGB does not improve raw held-out agreement and overfits more heavily.
Removing Elo lowers HGB agreement but says nothing reliable about low-rated players. Although
HGB-soft has the highest raked agreement, it does not beat the selected model on the raw protocol
and is not substituted after the fact.

## Selected model detail

`linear_raked_soft` uses square-root-balanced weights and all four training raking dimensions.
The compact logistic export is **30,474 bytes**, SHA-256
`b08b9a8081f6749684a17a758a69654ab7917110581e93b9bd02512f0ca1d1be`.

| Class | Support | Precision | Recall |
| --- | ---: | ---: | ---: |
| Best | 370 | 75.0000% | 91.6216% |
| Excellent | 194 | 61.5385% | 45.3608% |
| Good | 95 | 45.6790% | 38.9474% |
| Inaccuracy | 53 | 45.0980% | 43.3962% |
| Mistake | 84 | 58.4615% | 45.2381% |
| Blunder | 25 | 53.8462% | 56.0000% |
| Miss | 20 | 47.8261% | 55.0000% |

Held-out confusion matrix, rows truth and columns predictions in the table's class order:

```text
[[339, 24,  5,  1,  0,  1, 0],
 [ 79, 88, 23,  2,  2,  0, 0],
 [ 28,  7, 37, 13,  8,  2, 0],
 [  2,  5, 11, 23, 11,  1, 0],
 [  4, 18,  4,  9, 38,  3, 8],
 [  0,  0,  1,  3,  3, 14, 4],
 [  0,  1,  0,  0,  3,  5, 11]]
```

One thousand whole-game bootstrap replicates over 167 games give 95% percentile intervals:

- agreement: **62.0971–69.0458%**;
- balanced recall: **48.3380–59.3516%**;
- Mistake recall: 33.3235–56.7901%; Blunder: 34.6121–76.4819%; Miss: 35.2941–78.5714%.

Paired agreement deltas:

- against grading-6: **+3.3294 points**, 95% CI **+0.8835 to +6.2500**;
- against the previous model: **+2.2592 points**, 95% CI **−0.6019 to +5.1040**.

Candidate selection and evaluation use this same partition, so the interval does not remove model
selection bias. Full raw/raked per-class precision/recall and confusion matrices for every
candidate are in `artifacts/local-candidate-metrics.json` and the model provenance.

## Native inference

The runtime supports both compact histogram boosting and multiclass logistic JSON. Logistic
inference includes median imputation, missing indicators, standard scaling and softmax; no Python,
sklearn, engine or ML library is required.

`local-native-validation.json` has 120 fixed held-out/synthetic cases with 23 mate cases, missing
scores/Elo, unknown categories and deterministic Best. Rust and Python feature vectors, labels and
probabilities are compared:

```text
local native validation: 120 rows, class mismatches 0, max probability difference 1.4432899320127035e-15
```

The previous model still passes its separate 121-case validation with maximum probability
difference `1.1102230246251565e-16`. HGB boundary thresholds of +/-infinity are exported as the
corresponding largest finite float, preserving every reachable finite-feature branch and keeping
JSON standards-compliant.

## Owner sanity check (not tuning)

The committed `spec/parity/kjsdiweh` game has depth-24 MultiPV evaluations. `owner_local_sanity.py`
converts side-to-move scores to White POV and constructs the same review-time features. SAN is
used only to derive capture/check facts and is then discarded. Forty-nine plain plies remain after
excluding Book/Great/Forced:

| Model | Agreement | Balanced recall |
| --- | ---: | ---: |
| local linear_raked_soft | 65.3061% | 35.5400% |
| grading-6 | **69.3878%** | **42.6900%** |
| chess.com-trained previous | 65.3061% | 38.1600% |

The players are rated 763 and 670. One game is not a generalisation estimate, but the local model
is 4.0816 points below grading-6 here and does not show the held-out gain. Full per-class output is
in `artifacts/local-owner-sanity.json`.

## Adoption boundary

The gate requires all three:

1. raw held-out agreement above grading-6 by at least one point: **pass** (+3.3294 points);
2. a decisive gain over the previous model: **fail** (paired CI crosses zero);
3. no Mistake/Blunder/Miss recall collapse relative to grading-6: **pass** (45.24/56.00/55.00%
   versus 34.52/40.00/50.00%).

**Recommendation: shadow-only; do not adopt and do not change any app default.** Overall agreement
is still only 65.40%, Excellent/Good/Inaccuracy recalls are weak, the previous-model improvement is
not decisive, and the owner sanity result favours grading-6.

Before reconsidering adoption, collect new game-disjoint local-engine games for both training and a
separate final validation partition. The validation set should contain at least 100 games and
1,000 plain rows below 2100, including at least 500 rows below 1500, with at least 50 held-out
examples each of Mistake, Blunder and Miss. Use the same depth-18 before MultiPV-3 / after MultiPV-1
protocol, cover bullet/blitz/rapid and tactical/quiet play, and keep the owner's game out of
fitting. Additional matching low-rated training games are also needed: the current 92 sub-1500
rows cannot support a held-out estimate because they all land in training.

## Reproduce

From the repository root:

```bash
# Generate grading-6 predictions once. The two pinned inputs are concatenated without alteration.
python -c "from pathlib import Path; r=Path('C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder'); o=r/'ml/local-ml/combined.jsonl'; o.parent.mkdir(parents=True,exist_ok=True); o.write_bytes((r/'local-eval-corpus.jsonl').read_bytes()+(r/'local-eval-sample.jsonl').read_bytes())"
export CARGO_TARGET_DIR=C:/Users/Alexander/Workspace/.cache/openply/target-grading
export OPENPLY_TEST_STOCKFISH=C:/Chess/stockfish/stockfish/stockfish-windows-x86-64-universal.exe
cargo run -p openply-ml --example grading6_baseline -- \
  C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/ml/local-ml/combined.jsonl \
  C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/ml/local-ml/grading6-predictions.json

python -I tools/openply-ml/train_local.py \
  --corpus C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-corpus.jsonl \
  --sample C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-sample.jsonl \
  --corpus-summary C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-corpus-summary.json \
  --grading6-predictions C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/ml/local-ml/grading6-predictions.json \
  --previous-model crates/openply-ml/model/chesscom-plain-v1.json \
  --output-dir C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/ml/local-ml/full \
  --metrics-output tools/openply-ml/artifacts/local-candidate-metrics.json \
  --export-model crates/openply-ml/model/chesscom-local-plain-v1.json --bootstrap 1000

python -I tools/openply-ml/export_local_native.py \
  --corpus C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-corpus.jsonl \
  --sample C:/Users/Alexander/Workspace/.cache/openply/data/open-brilly-finder/local-eval-sample.jsonl \
  --model crates/openply-ml/model/chesscom-local-plain-v1.json \
  --output-validation crates/openply-ml/tests/fixtures/local-native-validation.json

python -I -m unittest discover -s tools/openply-ml/tests -v
cargo test -p openply-ml local_native_predictions_match_python_on_fixed_rows -- --nocapture
```

The owner commands are the same `owner_local_sanity.py convert`, grading-6 example and
`owner_local_sanity.py score` sequence recorded in `artifacts/local-owner-sanity.json`; it uses no
Stockfish process. No generated JSONL is stored in git.
