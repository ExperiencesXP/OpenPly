//! Archive-wide Tactics Motif Index (`openply_coach::motifs::MOTIF_IDS`): Found / Missed /
//! Allowed counts with clickable game + ply examples.
//!
//! Reads stored `PlyAnalysis::motifs` directly when present, and falls back to running
//! `openply_coach::motifs::detect` / `detect_threats` over the replayed game when stored analyses
//! carry empty motif tags (e.g. games graded by `openply-analysis` before coach pass).

use std::collections::{BTreeMap, HashSet};

use openply_coach::motifs::{self, MOTIF_IDS};
use openply_core::{BlunderCause, Color, Game, GameAnalysis, MoveClass, PlyAnalysis, START_FEN};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use crate::model::*;

const MAX_EXAMPLES_PER_OUTCOME: usize = 2;

/// Human-readable display label for every canonical motif id in [`MOTIF_IDS`].
pub fn motif_label(id: &str) -> &'static str {
    match id {
        "mate_threat" => "Mate threat",
        "back_rank_threat" => "Back-rank threat",
        "promotion_threat" => "Promotion threat",
        "fork" => "Fork",
        "pin_absolute" => "Absolute pin",
        "pin_relative" => "Relative pin",
        "skewer" => "Skewer",
        "discovered_attack" => "Discovered attack",
        "hanging_piece" => "Hanging piece",
        "trapped_piece" => "Trapped piece",
        "overloaded_defender" => "Overloaded defender",
        "double_check" => "Double check",
        "discovered_check" => "Discovered check",
        "removed_defender" => "Removed defender",
        "deflection" => "Deflection",
        "decoy" => "Decoy",
        "interference" => "Interference",
        "intermezzo" => "In-between move",
        "desperado" => "Desperado",
        "x_ray" => "X-ray",
        "battery" => "Battery",
        "zugzwang" => "Zugzwang",
        _ => "Tactic",
    }
}

fn is_known_motif(id: &str) -> bool {
    MOTIF_IDS.contains(&id)
}

fn is_defensive_motif(id: &str) -> bool {
    matches!(
        id,
        "hanging_piece" | "back_rank_threat" | "mate_threat" | "trapped_piece"
    )
}

/// Classify a motif recorded directly on one of the archive owner's plies.
pub(crate) fn classify_owner_ply_motif(
    motif_id: &str,
    class: MoveClass,
    ep_before: f64,
    ep_loss: f64,
    cause: Option<BlunderCause>,
) -> MotifOutcome {
    let clean = !matches!(
        class,
        MoveClass::Inaccuracy | MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
    );
    if clean {
        return MotifOutcome::Found;
    }
    if class == MoveClass::Miss {
        return MotifOutcome::Missed;
    }
    if cause == Some(BlunderCause::OneMoveTactic) {
        return MotifOutcome::Missed;
    }
    if is_defensive_motif(motif_id)
        || matches!(cause, Some(BlunderCause::HungPiece | BlunderCause::Mate))
    {
        return MotifOutcome::Allowed;
    }
    if ep_before >= 0.55 && ep_loss >= 0.10 {
        MotifOutcome::Missed
    } else {
        MotifOutcome::Allowed
    }
}

/// Extract tactical motif events for one game during `load.rs` (cached per game revision).
pub fn extract_for_game(
    game: Option<&Game>,
    analysis: &GameAnalysis,
    color: Color,
) -> Vec<MotifEvent> {
    let mut events = Vec::new();
    let mut seen: HashSet<(u16, String, MotifOutcome)> = HashSet::new();
    let mut push = |ply: u16, san: &str, motif: &str, outcome: MotifOutcome, ep_loss: f64| {
        if !is_known_motif(motif) {
            return;
        }
        if seen.insert((ply, motif.to_string(), outcome)) {
            events.push(MotifEvent {
                motif: motif.to_string(),
                outcome,
                ply,
                san: san.to_string(),
                ep_loss,
            });
        }
    };

    let has_stored_motifs = analysis.plies.iter().any(|p| !p.motifs.is_empty());
    if has_stored_motifs {
        for (idx, ply) in analysis.plies.iter().enumerate() {
            if ply.motifs.is_empty() {
                continue;
            }
            if ply.color == color {
                for id in &ply.motifs {
                    let outcome = classify_owner_ply_motif(
                        id,
                        ply.class,
                        ply.ep_before,
                        ply.ep_loss,
                        ply.blunder_cause,
                    );
                    push(ply.ply, &ply.san, id, outcome, ply.ep_loss);
                }
            } else {
                // Opponent's move carried a tactical motif: owner allowed it if opponent's move
                // was not itself an error (or if owner just made a mistake/blunder).
                let opp_clean = !matches!(
                    ply.class,
                    MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
                );
                let prev_owner = idx
                    .checked_sub(1)
                    .and_then(|i| analysis.plies.get(i))
                    .filter(|p| p.color == color);
                if opp_clean {
                    let (link_ply, link_san, link_loss) = match prev_owner {
                        Some(prev) => (prev.ply, prev.san.as_str(), prev.ep_loss),
                        None => (ply.ply, ply.san.as_str(), ply.ep_loss),
                    };
                    for id in &ply.motifs {
                        push(link_ply, link_san, id, MotifOutcome::Allowed, link_loss);
                    }
                }
            }
        }
        return events;
    }

    // Fallback: when stored `PlyAnalysis::motifs` is empty (typical of `openply-analysis` runs),
    // derive tactical motifs deterministically via `openply_coach::motifs` on the replayed game.
    let Some(game) = game.filter(|g| !g.moves.is_empty()) else {
        return events;
    };
    extract_from_board(game, analysis, color, &mut push);
    events
}

fn extract_from_board(
    game: &Game,
    analysis: &GameAnalysis,
    color: Color,
    push: &mut impl FnMut(u16, &str, &str, MotifOutcome, f64),
) {
    let initial = game.initial_fen.trim();
    let initial = if initial.is_empty() {
        START_FEN
    } else {
        initial
    };
    let Some(mut pos) = Fen::from_ascii(initial.as_bytes())
        .ok()
        .and_then(|f| f.into_position::<Chess>(CastlingMode::Standard).ok())
    else {
        return;
    };

    let by_ply: BTreeMap<u16, &PlyAnalysis> = analysis.plies.iter().map(|p| (p.ply, p)).collect();
    for (i, mv_rec) in game.moves.iter().enumerate() {
        let Some(mv) = UciMove::from_ascii(mv_rec.uci.as_bytes())
            .ok()
            .and_then(|u| u.to_move(&pos).ok())
        else {
            break;
        };
        // UciMove::to_move already checked this move against pos.
        let mut after = pos.clone();
        after.play_unchecked(mv);

        if let Some(grade) = by_ply.get(&mv_rec.ply)
            && grade.color == color
            && !matches!(grade.class, MoveClass::Book | MoveClass::Forced)
        {
            let is_error = matches!(
                grade.class,
                MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
            );
            let is_strong = matches!(
                grade.class,
                MoveClass::Brilliant | MoveClass::Great | MoveClass::Best | MoveClass::Excellent
            );
            // Formatting both FENs at every ply dominated replay, even on quiet moves.
            if is_strong {
                let fen_before = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
                for m in motifs::detect(&fen_before, std::slice::from_ref(&grade.uci), 1) {
                    push(
                        grade.ply,
                        &grade.san,
                        m.id,
                        MotifOutcome::Found,
                        grade.ep_loss,
                    );
                }
            } else if is_error {
                let fen_after = Fen::from_position(&after, EnPassantMode::Legal).to_string();
                if let Some(best_uci) = grade.best_uci.as_deref()
                    && best_uci != grade.uci
                {
                    let fen_before = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
                    let line: Vec<String> = if !grade.best_pv.is_empty() {
                        grade.best_pv.iter().take(2).cloned().collect()
                    } else {
                        vec![best_uci.to_string()]
                    };
                    for m in motifs::detect(&fen_before, &line, 1) {
                        push(
                            grade.ply,
                            &grade.san,
                            m.id,
                            MotifOutcome::Missed,
                            grade.ep_loss,
                        );
                    }
                }
                for m in motifs::detect_threats(&fen_after) {
                    push(
                        grade.ply,
                        &grade.san,
                        m.id,
                        MotifOutcome::Allowed,
                        grade.ep_loss,
                    );
                }
                if let Some(next_rec) = game.moves.get(i + 1)
                    && by_ply.get(&next_rec.ply).is_none_or(|g| {
                        !matches!(
                            g.class,
                            MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
                        )
                    })
                {
                    for m in motifs::detect(&fen_after, std::slice::from_ref(&next_rec.uci), 1) {
                        push(
                            grade.ply,
                            &grade.san,
                            m.id,
                            MotifOutcome::Allowed,
                            grade.ep_loss,
                        );
                    }
                }
            }
        }

        pos = after;
    }
}

#[derive(Default)]
struct Accum {
    found: u32,
    missed: u32,
    allowed: u32,
    found_examples: Vec<MotifExample>,
    missed_examples: Vec<MotifExample>,
    allowed_examples: Vec<MotifExample>,
}

/// Aggregate tactical motif events across all analysed games in the filtered selection.
pub fn aggregate(games: &[GameFacts]) -> Vec<TacticsMotifRow> {
    let mut map: BTreeMap<&'static str, Accum> = BTreeMap::new();
    for g in games {
        let Some(a) = &g.analysis else { continue };
        if !a.motif_events.is_empty() {
            for ev in &a.motif_events {
                record(
                    &mut map, g, &ev.motif, ev.outcome, ev.ply, &ev.san, ev.ep_loss,
                );
            }
        } else {
            // Direct `GameFacts` path (e.g. unit tests populating `PlyFacts::motifs` directly).
            for p in &a.plies {
                for id in &p.motifs {
                    let outcome =
                        classify_owner_ply_motif(id, p.class, p.ep_before, p.ep_loss, p.cause);
                    record(&mut map, g, id, outcome, p.ply, &p.san, p.ep_loss);
                }
            }
        }
    }

    let mut rows: Vec<TacticsMotifRow> = MOTIF_IDS
        .iter()
        .filter_map(|&id| {
            let mut acc = map.remove(id)?;
            let total = acc.found + acc.missed + acc.allowed;
            if total == 0 {
                return None;
            }
            let sort_examples = |v: &mut Vec<MotifExample>, by_loss: bool| {
                v.sort_by(|a, b| {
                    let cmp = if by_loss {
                        b.ep_loss.total_cmp(&a.ep_loss)
                    } else {
                        std::cmp::Ordering::Equal
                    };
                    cmp.then(
                        b.started_at
                            .unwrap_or(i64::MIN)
                            .cmp(&a.started_at.unwrap_or(i64::MIN)),
                    )
                    .then(a.game_id.cmp(&b.game_id))
                    .then(a.ply.cmp(&b.ply))
                });
                // At most one example per game per outcome bucket to keep examples varied.
                let mut seen_games = HashSet::new();
                v.retain(|e| seen_games.insert(e.game_id.clone()));
                v.truncate(MAX_EXAMPLES_PER_OUTCOME);
            };
            sort_examples(&mut acc.missed_examples, true);
            sort_examples(&mut acc.allowed_examples, true);
            sort_examples(&mut acc.found_examples, false);

            let mut examples = Vec::new();
            examples.extend(acc.missed_examples);
            examples.extend(acc.allowed_examples);
            examples.extend(acc.found_examples);

            let opp_total = acc.found + acc.missed;
            let find_rate = (opp_total > 0).then(|| f64::from(acc.found) / f64::from(opp_total));

            Some(TacticsMotifRow {
                id: id.to_string(),
                label: motif_label(id).to_string(),
                found: acc.found,
                missed: acc.missed,
                allowed: acc.allowed,
                total,
                find_rate,
                examples,
            })
        })
        .collect();

    rows.sort_by(|a, b| {
        (b.missed + b.allowed)
            .cmp(&(a.missed + a.allowed))
            .then(b.total.cmp(&a.total))
            .then_with(|| {
                let ia = MOTIF_IDS
                    .iter()
                    .position(|&m| m == a.id)
                    .unwrap_or(usize::MAX);
                let ib = MOTIF_IDS
                    .iter()
                    .position(|&m| m == b.id)
                    .unwrap_or(usize::MAX);
                ia.cmp(&ib)
            })
    });
    rows
}

fn record(
    map: &mut BTreeMap<&'static str, Accum>,
    game: &GameFacts,
    motif_id: &str,
    outcome: MotifOutcome,
    ply: u16,
    san: &str,
    ep_loss: f64,
) {
    let Some(&canonical) = MOTIF_IDS.iter().find(|&&m| m == motif_id) else {
        return;
    };
    let acc = map.entry(canonical).or_default();
    let example = MotifExample {
        game_id: game.id.clone(),
        ply,
        san: san.to_string(),
        outcome,
        ep_loss,
        started_at: game.started_at,
    };
    match outcome {
        MotifOutcome::Found => {
            acc.found += 1;
            acc.found_examples.push(example);
        }
        MotifOutcome::Missed => {
            acc.missed += 1;
            acc.missed_examples.push(example);
        }
        MotifOutcome::Allowed => {
            acc.allowed += 1;
            acc.allowed_examples.push(example);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motif_has_its_own_label() {
        let labels: HashSet<&str> = MOTIF_IDS.iter().map(|id| motif_label(id)).collect();
        assert_eq!(labels.len(), MOTIF_IDS.len());
        assert!(!labels.contains(motif_label("unknown")));
    }

    #[test]
    fn owner_ply_motif_classification_matches_move_class_and_cause() {
        assert_eq!(
            classify_owner_ply_motif("fork", MoveClass::Best, 0.5, 0.0, None),
            MotifOutcome::Found
        );
        assert_eq!(
            classify_owner_ply_motif("fork", MoveClass::Miss, 0.6, 0.2, None),
            MotifOutcome::Missed
        );
        assert_eq!(
            classify_owner_ply_motif(
                "fork",
                MoveClass::Blunder,
                0.4,
                0.3,
                Some(BlunderCause::OneMoveTactic),
            ),
            MotifOutcome::Missed
        );
        assert_eq!(
            classify_owner_ply_motif("hanging_piece", MoveClass::Blunder, 0.7, 0.3, None),
            MotifOutcome::Allowed
        );
        assert_eq!(
            classify_owner_ply_motif("fork", MoveClass::Mistake, 0.6, 0.15, None),
            MotifOutcome::Missed
        );
        assert_eq!(
            classify_owner_ply_motif("fork", MoveClass::Mistake, 0.45, 0.15, None),
            MotifOutcome::Allowed
        );
    }
}
