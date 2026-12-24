//! Records the talk about analysed positions for the browser preview, which has no Rust to ask.
//! Reads `[{ "eval": …, "before": …, "uci": … }]` on stdin and writes the answers in that order.
//! Run by `apps/openply/ui/tools/record-position-talk.mjs`.

use openply_coach::{CoachVoice, TriedMove, position_talk};
use openply_core::PositionEval;

#[derive(serde::Deserialize)]
struct Asked {
    eval: PositionEval,
    before: Option<PositionEval>,
    uci: Option<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asked: Vec<Asked> = serde_json::from_reader(std::io::stdin())?;
    let talks: Vec<_> = asked
        .iter()
        .map(|a| {
            let tried = a
                .before
                .as_ref()
                .zip(a.uci.as_deref())
                .map(|(before, uci)| TriedMove { before, uci });
            position_talk(&a.eval, tried, CoachVoice::default())
        })
        .collect();
    serde_json::to_writer(std::io::stdout(), &talks)?;
    Ok(())
}
