# openply-ml

Native Rust inference for the selected chess.com plain-label model. See
[`tools/openply-ml/README.md`](../../tools/openply-ml/README.md) for the complete training protocol,
metrics, confusion matrices and adoption boundary.

```rust
use openply_ml::{Features, Model};

# fn example(features: &Features) -> Result<(), Box<dyn std::error::Error>> {
let model = Model::embedded()?;
let prediction = model.predict(features)?;
println!("{}: {:?}", prediction.label, prediction.probabilities);
# Ok(())
# }
```

The model covers Best/Excellent/Good/Inaccuracy/Mistake/Blunder/Miss only. Best is deterministic;
the other six classes use the embedded histogram-gradient-boosting trees. Probability order is
`[Best, *model.classes()]`.

`predict` and `predict_local` return `Result`: each checks that the loaded model's feature order is
the one its input type produces (chess.com `Features` or `LocalFeatures`) and that every score is
finite. `Model::from_json` rejects cyclic or out-of-range trees and non-finite parameters.
`predict_vector` accepts any pre-engineered vector of the model's length.

The `previous_class` input matters: the model was trained with chess.com's true previous label.
Feeding back the reviewer's own previous label keeps held-out agreement at 94.72%, but passing
`None` everywhere drops Blunder recall from 72% to 9%. See the training README for the table.

- Model: `model/chesscom-plain-v1.json` (831,258 bytes), including data hash, feature order, seed,
  hyperparameters, metrics and AGPL-3.0 data provenance.
- Runtime dependencies: serde, serde_json and thiserror; no Python or ML library.
- Local-engine default rollout is not validated: the separate enriched 370-plain-row diagnostic
  gives 63.51% unscaled and 62.43% with provisional 1.142 scaling. Use experimental/shadowed
  integration with a rule fallback; the primary 77k held-out gate remains 94.72%.
- Validation: 121 fixed Python/Rust cases, zero class or feature mismatches, maximum probability
  difference `1.1102230246251565e-16`.

## Separate local-trained candidate

`model/chesscom-local-plain-v1.json` is the measured local-Stockfish candidate. It is not an app
default and does not replace the previous artifact. Use `LocalFeatures` with
`Model::local_embedded()` and `Model::predict_local()`; the runtime also supports the candidate's
compact multiclass logistic format, including imputation, scaling and softmax. See
[`tools/openply-ml/README-local.md`](../../tools/openply-ml/README-local.md) for the full protocol.

- Raw game-held-out agreement: 65.3983%; grading-6: 62.0690%; previous model: 63.1391%.
- The gain over the previous model is not decisive and the recommendation is shadow-only.
- Validation: 120 fixed Python/Rust cases, zero class mismatches, maximum probability difference
  `1.4432899320127035e-15`.

Run `cargo test -p openply-ml`,
`cargo test -p openply-ml native_predictions_match_python_on_fixed_rows -- --nocapture`, and
`cargo test -p openply-ml local_native_predictions_match_python_on_fixed_rows -- --nocapture`.
