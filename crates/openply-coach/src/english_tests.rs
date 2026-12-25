//! The English copy, byte for byte. Translations must not move a single English character, so every
//! note, conversation and summary of [`crate::corpus`] is pinned by a hash.
//!
//! After a deliberate change to the English copy, run the test with `COACH_SNAPSHOT=write`. With
//! `COACH_DUMP=<file>` it also writes the text behind the hashes, so two versions can be compared.

use std::fmt::Write as _;

use crate::corpus::{self, Case};
use crate::{
    CoachVoice, TriedMove, coach_notes_with_evals, copy, game_summary_line_with_voice,
    game_talk_with_voice, position_talk,
};

const PINNED: &str = include_str!("english_tests.txt");

/// Everything the coach says about a case in one voice, as the JSON the UI receives.
pub(crate) fn everything(case: &Case, voice: CoachVoice) -> Vec<String> {
    let mut out: Vec<String> =
        coach_notes_with_evals(&case.game, &case.analysis, case.evals.as_ref(), voice)
            .iter()
            .map(|note| serde_json::to_string(note).unwrap())
            .collect();
    let summary = game_summary_line_with_voice(&case.game, &case.analysis, voice);
    out.push(serde_json::to_string(&summary).unwrap());
    for reply in game_talk_with_voice(&case.game, &case.analysis, voice) {
        out.push(serde_json::to_string(&reply).unwrap());
    }
    if let Some(evals) = &case.evals {
        for (index, eval) in evals.positions.iter().enumerate() {
            let tried = index.checked_sub(1).and_then(|i| {
                Some(TriedMove {
                    before: &evals.positions[i],
                    uci: &case.game.moves.get(i)?.uci,
                })
            });
            for reply in position_talk(eval, tried, voice) {
                out.push(serde_json::to_string(&reply).unwrap());
            }
        }
    }
    out
}

#[test]
fn the_english_copy_is_byte_identical() {
    let parts = corpus::each(|index, case| {
        let (mut now, mut dump) = (String::new(), String::new());
        for voice in corpus::voices(index) {
            let text = everything(case, voice).join("\n");
            let label = format!(
                "{} {} {:?} {:?}",
                case.id,
                voice.persona.id(),
                voice.addressing,
                voice.detail
            );
            writeln!(now, "{label} {:016x}", copy::hash(&text, 0, 0)).unwrap();
            writeln!(dump, "== {label}\n{text}").unwrap();
        }
        (now, dump)
    });
    let (now, dump): (String, String) = parts.into_iter().unzip();
    if let Ok(path) = std::env::var("COACH_DUMP") {
        std::fs::write(path, dump).unwrap();
    }
    if std::env::var("COACH_SNAPSHOT").as_deref() == Ok("write") {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/english_tests.txt");
        std::fs::write(path, now).unwrap();
        return;
    }
    let pinned: Vec<&str> = PINNED.lines().collect();
    let now: Vec<&str> = now.lines().collect();
    assert_eq!(pinned.len(), now.len());
    let changed: Vec<&&str> = now
        .iter()
        .zip(&pinned)
        .filter(|(now, pinned)| now != pinned)
        .map(|(now, _)| now)
        .collect();
    assert!(changed.is_empty(), "the English copy changed: {changed:#?}");
}
