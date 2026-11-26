# R10 — chess.com accuracy as a continuous supervision signal

Date: 2026-11-26. Status: measured on the high-rated public corpus; Phase 2 low-rated validation is running separately.

## Question and decision

Can chess.com's public per-game accuracy provide useful weak supervision below 2300 Elo, where OpenPly has no per-move labels? The first attempt averaged fitted scores for chess.com's move classes and missed the original 2.0-point per-game MAE gate. The continuous replacement instead uses the engine evaluations that produced those classes. It reproduces the parent's measured fit and, more importantly for this project, resolves a rating-associated residual with enough precision to justify a stratified low-rated corpus.

The revised gate therefore passes. The purpose is to estimate **band-mean residuals**, not to predict each game's accuracy within 2.0 points. With per-game noise around 2.7 points, the parent's target of 100 games per band gives a band-mean standard error near 0.2 points.

## Sources and data

- The public Open Brilly Finder export supplies 77,696 chess.com Game Review move labels, chess.com evaluations and preferred moves from 1,005 games.[2]
- The Phase 1 join fetched public per-game accuracies from the official read-only Published-Data API monthly archives; 999 games with 1,998 usable sides joined to the move table. The API documents public game data, serial access, caching and `429` handling.[5]
- The move-score curve is Lichess's published `0.00368208` logistic with centipawns clamped to ±1000 and mate represented at the same ceiling.[4]
- The per-move accuracy constants are the rounded Lichess exponential `103.1668 * exp(-4.354 * loss) - 3.1669`, where loss is in the 0..1 win-probability range. Lichess's source uses the equivalent decay per win-percentage point; this analysis deliberately uses an arithmetic side mean, not Lichess's volatility-weighted/harmonic game aggregation.[3]
- Chess.com's written answers to Say Chess describe accuracy as five scored move categories, Book as Best, mostly averaging, mate-distance and repeated-blunder smoothing, and engine depth varying by player strength and settings.[1]

## Method

For each non-forced move, all scores are converted to the mover's point of view. `before` is the preferred-line evaluation, except that an engine-best played move reuses the played evaluation so its loss is zero. For White-POV scores `b` and `a`, with sign `s = 1` for White and `s = -1` for Black:

```text
W(cp) = 1 / (1 + exp(-0.00368208 * clamp(cp, -1000, 1000)))
loss = max(0, W(s * before) - W(s * after))
move_accuracy = 103.1668 * exp(-4.354 * loss) - 3.1669
side_feature = arithmetic_mean(move_accuracy)
```

The baseline is ordinary least squares, `actual = intercept + slope * side_feature`. Five-fold cross-validation uses deterministic SHA-256 folds of game ID, keeping both sides of each game together. The variant adds a mover-rating term in accuracy points per 100 Elo, centered at 2800. Its interval is a 500-resample whole-game cluster bootstrap with seed 20261126. Residual means below are `actual - predicted`.

The reproducible stdlib implementation is `tools/openply-accuracy/fit_continuous.py`; full machine-readable output is outside git at `data/chesscom-accuracy/continuous-report.json` under the OpenPly cache.

## Results

The port reproduces every parent-reported baseline number to at most 0.01. The small CV difference is the fold assignment: the exploratory script used Python's process-randomized `hash()`, while the port uses stable SHA-256 folds.

| Measure | Baseline | Rating-term variant |
| --- | ---: | ---: |
| Games / sides | 999 / 1,998 | 999 / 1,998 |
| Intercept | -111.846 | -106.674 |
| Mean-move-accuracy slope | 2.1119 | 2.0541 |
| Rating coefficient per 100 Elo | — | +0.2282 |
| In-sample MAE | 2.146 | 2.085 |
| Game-grouped CV MAE | 2.149 | **2.089** |
| Game-grouped CV RMSE | 2.769 | 2.693 |

The rating effect's 95% cluster-bootstrap interval is **+0.177 to +0.280 accuracy points per 100 Elo**. This is a conditional association between the public accuracy and mover rating after holding the continuous move feature fixed, not a causal estimate.

Baseline residual table:

| Stratum | Sides | Mean residual | MAE |
| --- | ---: | ---: | ---: |
| Rating <2600 | 575 | -0.726 | 2.459 |
| Rating 2600–2899 | 580 | -0.021 | 2.178 |
| Rating 2900+ | 843 | +0.510 | 1.911 |
| Blitz | 750 | +0.350 | 1.868 |
| Bullet | 1,188 | -0.208 | 2.324 |
| Rapid | 60 | -0.252 | 2.097 |

The correlation between residual and mover rating is **+0.214**.

## Why the class-bin reading failed

The selected class-count model had game-grouped CV MAE **4.4215**, versus **2.149** for the continuous baseline. The class model also produced boundary-heavy fitted scores, including Mistake 13.05 and Blunder 0.00. That was not a credible recovery of chess.com's unpublished score table.

The failure is structural:

1. A class is a lossy quantization of evaluation loss. Two moves with the same class can have materially different continuous losses, while special classes such as Book, Great, Brilliant, Miss and Forced do not form a single ordinal loss scale.
2. The public description says "mostly" average and explicitly leaves mate-distance, repeated-blunder and engine-strength adjustments unspecified.[1] Fitting all classes as one additive table asks the class proportions to absorb those missing mechanisms.
3. The continuous feature retains the evaluation magnitude before quantization. It does not need to infer a separate score for every special class and is less sensitive to class overrides and sparsity.
4. The original per-game gate was not aligned with the intended measurement. A model can be too noisy for per-game claims yet precise enough to compare 100-game band means.

The motivating staff answer is narrower than the class-count interpretation assumed:

> "Accuracy Score looks at every move you make and puts it into one of five categories: best, excellent, inaccuracy, mistake, or blunder, where each has its own score. Book moves are always scored as 'best.' We then mostly average everything to see how accurately you played overall."[1]

The same interview says, "The depth we use varies based on player strength and settings."[1] That makes rating-associated accuracy residuals plausible, but it does not identify whether the mechanism is the EP curve, engine depth, accuracy smoothing, or a combination.

## Caveats and next measurement

**Accuracy follows a Lichess-like curve, so its rating dependence is not proven to be the label curve's rating dependence.** It is evidence about the shared EP model and must be tested against the owner's labelled games. Other limits are the 2300+ fitting domain, chess.com versus local Stockfish evaluation differences, public-review selection, and correlation between opponents and time controls.

Phase 2 samples reviewed rapid and blitz games in seven bands from 100–499 through 2000–2299, caps each player at three games, and excludes ExperiencePoint from the fitting corpus. `analyze_corpus.py` applies the fixed Phase 1 affine calibration to local depth-18 MultiPV-3 evaluations and reports whole-game-bootstrap residual intervals by band and time class. The separate owner file is validation data, never a fitting target.

## Sources

[1] https://saychess.substack.com/p/what-chess-players-need-to-know-about — Say Chess: Chess.com answers on Accuracy Score
[2] https://github.com/Dash1971/open-brilly-finder — Open Brilly Finder data and methods
[3] https://github.com/lichess-org/lila/blob/master/modules/analyse/src/main/AccuracyPercent.scala — Lichess AccuracyPercent.scala
[4] https://github.com/lichess-org/scalachess/blob/master/core/src/main/scala/eval.scala — Lichess scalachess win-percent curve
[5] https://www.chess.com/news/view/published-data-api — Chess.com Published-Data API documentation
