# openply-ml

Native Rust inference for the selected chess.com plain-label model. See
[`tools/openply-ml/README.md`](../../tools/openply-ml/README.md) for the complete training protocol,
metrics, confusion matrices and adoption boundary.

```rust
use openply_ml::{Features, Model};

# fn example(features: &Features) -> Result<(), Box<dyn std::error::Error>> {
let model = Model::embedded()?;
let prediction = model.predict(features);
println!("{}: {:?}", prediction.label, prediction.probabilities);
# Ok(())
# }
```

The model covers Best/Excellent/Good/Inaccuracy/Mistake/Blunder/Miss only. Best is deterministic;
the other six classes use the embedded histogram-gradient-boosting trees. Probability order is
`[Best, *model.classes()]`.

- Model: `model/chesscom-plain-v1.json` (831,258 bytes), including data hash, feature order, seed,
  hyperparameters, metrics and AGPL-3.0 data provenance.
- Runtime dependencies: serde, serde_json and thiserror; no Python or ML library.
- Local-engine default rollout is not validated: the separate enriched 370-plain-row diagnostic
  gives 63.51% unscaled and 62.43% with provisional 1.142 scaling. Use experimental/shadowed
  integration with a rule fallback; the primary 77k held-out gate remains 94.72%.
- Validation: 121 fixed Python/Rust cases, zero class or feature mismatches, maximum probability
  difference `1.1102230246251565e-16`.

Run `cargo test -p openply-ml` and
`cargo test -p openply-ml native_predictions_match_python_on_fixed_rows -- --nocapture`.
