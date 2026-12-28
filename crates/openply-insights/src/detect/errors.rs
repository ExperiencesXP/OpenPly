//! Error profile: why the blunders happen (cause shares), and whether errors cluster when the
//! clock is low or when moves are played fast in positions that are still open.

use openply_core::{BlunderCause, Pressure};

use super::*;
use crate::stats::Sample;

pub fn cause_id(c: BlunderCause) -> &'static str {
    match c {
        BlunderCause::HungPiece => "hung_piece",
        BlunderCause::OneMoveTactic => "one_move_tactic",
        BlunderCause::Mate => "mate",
        BlunderCause::EndgameTechnique => "endgame_technique",
        BlunderCause::MiscountedExchange => "miscounted_exchange",
        BlunderCause::AllowedFork => "allowed_fork",
        BlunderCause::PinOrSkewer => "pin_or_skewer",
        BlunderCause::DiscoveredAttack => "discovered_attack",
        BlunderCause::TrappedPiece => "trapped_piece",
        BlunderCause::RemovedDefender => "removed_defender",
        BlunderCause::Combination => "combination",
        BlunderCause::LostPawn => "lost_pawn",
        BlunderCause::AllowedPromotion => "allowed_promotion",
        BlunderCause::Other => "other",
    }
}

pub fn cause_label(c: BlunderCause) -> &'static str {
    match c {
        BlunderCause::HungPiece => "Hung a piece",
        BlunderCause::OneMoveTactic => "Missed a one-move tactic",
        BlunderCause::Mate => "Allowed a forced mate",
        BlunderCause::EndgameTechnique => "Endgame technique",
        BlunderCause::MiscountedExchange => "Miscounted an exchange",
        BlunderCause::AllowedFork => "Allowed a fork",
        BlunderCause::PinOrSkewer => "Fell for a pin or skewer",
        BlunderCause::DiscoveredAttack => "Allowed a discovered attack",
        BlunderCause::TrappedPiece => "Got a piece trapped",
        BlunderCause::RemovedDefender => "Lost a key defender",
        BlunderCause::Combination => "Missed a tactical sequence",
        BlunderCause::LostPawn => "Dropped a pawn",
        BlunderCause::AllowedPromotion => "Let a pawn promote",
        BlunderCause::Other => "Other",
    }
}

const CAUSES: [BlunderCause; 14] = [
    BlunderCause::HungPiece,
    BlunderCause::OneMoveTactic,
    BlunderCause::Mate,
    BlunderCause::EndgameTechnique,
    BlunderCause::MiscountedExchange,
    BlunderCause::AllowedFork,
    BlunderCause::PinOrSkewer,
    BlunderCause::DiscoveredAttack,
    BlunderCause::TrappedPiece,
    BlunderCause::RemovedDefender,
    BlunderCause::Combination,
    BlunderCause::LostPawn,
    BlunderCause::AllowedPromotion,
    BlunderCause::Other,
];

fn cause_action(c: BlunderCause) -> &'static str {
    match c {
        BlunderCause::HungPiece => {
            "Before you release a move, check what the piece you just moved was protecting and what your opponent's last move attacks. One extra look per move removes most of these."
        }
        BlunderCause::OneMoveTactic => {
            "Before each move, list the opponent's checks, captures and threats. Tactics puzzles at a fixed daily dose train exactly this look."
        }
        BlunderCause::Mate => {
            "When your king has few flight squares, check every check the opponent has before you move. Keep a pawn shield and a luft move unless you have a concrete reason not to."
        }
        BlunderCause::EndgameTechnique => {
            "Study the standard endgame positions (opposition, Lucena, Philidor). These blunders come from not knowing the pattern, not from calculation."
        }
        BlunderCause::MiscountedExchange => {
            "Before you start or allow a series of captures on one square, count the attackers and defenders on both sides and what each capture is worth. Stop when the last capture does not pay for the first."
        }
        BlunderCause::AllowedFork => {
            "Look for a square from which one enemy piece would attack two of yours, knights and queen checks first. Keeping your pieces defended takes the sting out of most forks."
        }
        BlunderCause::PinOrSkewer => {
            "Notice when two of your pieces, or a piece and your king, share a file, rank or diagonal with an enemy bishop, rook or queen. Step off the line before the front piece is attacked again."
        }
        BlunderCause::DiscoveredAttack => {
            "When an enemy bishop, rook or queen points at your king or a valuable piece through one of its own pieces, assume that piece will move with a threat. Move off the line first."
        }
        BlunderCause::TrappedPiece => {
            "Before you send a piece forward or grab a pawn with it, find the square it will go back to. If there is only one, check that your opponent cannot take it away."
        }
        BlunderCause::RemovedDefender => {
            "Know which of your pieces depend on a single defender, and check whether that defender can be captured. A second defender or a safer square removes the problem."
        }
        BlunderCause::Combination => {
            "These lose material a move or two after the reply you expected. When your opponent has a check or a capture, follow it until nothing is left to take before you decide the position is safe."
        }
        BlunderCause::LostPawn => {
            "Check the pawns your move stops protecting, not only the pieces. The usual suspects are the b-pawn and d-pawn after a bishop or queen move."
        }
        BlunderCause::AllowedPromotion => {
            "Count the moves an advanced enemy pawn needs before you start anything else. Put a rook behind it or a king or minor piece in front of it while there is still time."
        }
        BlunderCause::Other => "",
    }
}

/// Counts of blunder causes over analysed games (blunders only carry a cause).
pub fn cause_counts(ctx: &Ctx<'_>) -> (Vec<(BlunderCause, u32)>, u32) {
    let mut counts = [0u32; CAUSES.len()];
    for g in ctx.games {
        let Some(a) = &g.analysis else { continue };
        for p in &a.plies {
            if let Some(c) = p.cause {
                counts[CAUSES
                    .iter()
                    .position(|x| *x == c)
                    .unwrap_or(CAUSES.len() - 1)] += 1;
            }
        }
    }
    let total: u32 = counts.iter().sum();
    (CAUSES.iter().copied().zip(counts).collect(), total)
}

pub fn causes_table(ctx: &Ctx<'_>) -> Vec<CauseRow> {
    let (counts, total) = cause_counts(ctx);
    let mut rows: Vec<CauseRow> = counts
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(c, n)| CauseRow {
            cause: cause_id(c).to_string(),
            label: cause_label(c).to_string(),
            count: n,
            share: n as f64 / total.max(1) as f64,
        })
        .collect();
    rows.sort_by(|a, b| b.count.cmp(&a.count).then(a.cause.cmp(&b.cause)));
    rows
}

fn analysed_count(ctx: &Ctx<'_>) -> f64 {
    ctx.games
        .iter()
        .filter(|g| g.analysis.is_some())
        .count()
        .max(1) as f64
}

/// Descriptive claims: a cause that makes up at least a quarter of the blunders.
pub fn detect_causes(ctx: &Ctx<'_>) -> Vec<Candidate> {
    let (counts, total) = cause_counts(ctx);
    if total < 5 {
        return vec![];
    }
    let games = analysed_count(ctx);
    let blunder_games = ctx
        .games
        .iter()
        .filter(|g| {
            g.analysis
                .as_ref()
                .is_some_and(|a| a.plies.iter().any(|p| p.cause.is_some()))
        })
        .count() as u32;
    let mut out = Vec::new();
    for (cause, count) in counts {
        let share = count as f64 / total as f64;
        if cause == BlunderCause::Other || share < 0.25 || count < 3 {
            continue;
        }
        let mut idx = Vec::new();
        let mut per_game: Vec<(usize, f64)> = Vec::new();
        let mut lost = 0.0;
        for (gi, g) in ctx.games.iter().enumerate() {
            let Some(a) = &g.analysis else { continue };
            let mut loss = 0.0;
            let mut any = false;
            for p in a.plies.iter().filter(|p| p.cause == Some(cause)) {
                loss += p.ep_loss;
                any = true;
            }
            if any {
                idx.push(gi);
                per_game.push((gi, loss));
                lost += loss;
            }
        }
        per_game.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (lo, hi) = stats::wilson(count as f64, total as f64);
        let label = cause_label(cause).to_lowercase();
        let action = cause_action(cause).to_string();
        let affected = idx.len() as u32;
        out.push(describe(
            DescriptiveSpec {
                id: format!("errors:cause:{}", cause_id(cause)),
                family: Family::Errors,
                kind: Kind::Weakness,
                unit: Unit::Share,
                n_unit: "blunders",
                n: total,
                sample_games: blunder_games,
                value: share,
                ci: (lo, hi),
                game_idx: idx,
                example_idx: per_game.iter().map(|(g, _)| *g).collect(),
                // Halving the blunders of this kind is a realistic target.
                impact_score: Some(0.5 * lost / games),
                text: Box::new(move |s| {
                    (
                        match cause {
                            BlunderCause::HungPiece => {
                                "Hung pieces are your most common blunder".to_string()
                            }
                            BlunderCause::Mate => "You keep allowing forced mates".to_string(),
                            BlunderCause::OneMoveTactic => "You miss one-move tactics".to_string(),
                            _ => format!("{} drives your blunders", cause_label(cause)),
                        },
                        format!(
                            "{} of your {} blunders ({}) fall under \"{}\". They come from {}.",
                            pct(s.value),
                            s.n,
                            plural(count, "blunder", "blunders"),
                            label,
                            plural(affected, "game", "games")
                        ),
                        action.clone(),
                    )
                }),
            },
            ctx,
        ));
    }
    out
}

/// Error rate (mistake, miss, blunder per decision move) when the clock is low, against when it is not.
pub fn detect_pressure(ctx: &Ctx<'_>) -> Option<Candidate> {
    let mut seg = Vec::new();
    let mut rest = Vec::new();
    let mut seg_loss = (0.0, 0u32);
    let mut rest_loss = (0.0, 0u32);
    for (gi, g) in ctx.games.iter().enumerate() {
        let Some(a) = &g.analysis else { continue };
        for p in a.plies.iter().filter(|p| p.is_decision()) {
            let Some(under) = under_pressure(p.pressure) else {
                continue;
            };
            let o = Obs {
                game: gi,
                t: t_of(g),
                v: f64::from(u8::from(p.is_error())),
            };
            if under {
                seg.push(o);
                seg_loss.0 += p.ep_loss;
                seg_loss.1 += 1;
            } else {
                rest.push(o.v);
                rest_loss.0 += p.ep_loss;
                rest_loss.1 += 1;
            }
        }
    }
    if seg.len() < 10 || rest.len() < 10 {
        return None;
    }
    let rest_sample = Sample::of(&rest)?;
    let analysed = analysed_count(ctx);
    let impact = {
        let sm = seg_loss.0 / seg_loss.1 as f64;
        let rm = rest_loss.0 / rest_loss.1 as f64;
        Some(((sm - rm).max(0.0)) * seg_loss.1 as f64 / analysed)
    };
    let moves = seg.len();
    let spec = TestedSpec {
        id: "errors:pressure:low_clock".to_string(),
        family: Family::Errors,
        unit: Unit::Share,
        n_unit: "moves",
        seg,
        rest: Some(rest_sample),
        fixed_baseline: 0.0,
        binary: true,
        higher_is_better: false,
        min_effect: 0.05,
        impact_score: impact,
        text: Box::new(move |ev| {
            match ev.kind {
            Kind::Strength => (
                "You hold your game together on a low clock".to_string(),
                format!(
                    "With a low clock you make errors on {} of moves ({moves} moves) against {} with time in hand.",
                    pct(ev.value),
                    pct(ev.baseline)
                ),
                String::new(),
            ),
            _ => (
                "Your errors cluster when the clock is low".to_string(),
                format!(
                    "With a low clock you make a mistake, miss or blunder on {} of your moves ({moves} moves) against {} with time in hand, {} more.",
                    pct(ev.value),
                    pct(ev.baseline),
                    pp(ev.effect)
                ),
                "Decide earlier. Set a rough budget for the opening and spend the thinking time on the first critical moment of the middlegame, so you arrive at the scramble with more than a minute left.".to_string(),
            ),
        }
        }),
    };
    evaluate(spec, ctx)
}

/// "Critical": the evaluation is still balanced, past the first moves.
fn is_critical(p: &PlyFacts) -> bool {
    p.ply >= 13 && (0.30..=0.70).contains(&p.ep_before)
}

/// Fast moves (under half the even-pace budget) in balanced positions with time to spare, against slower ones.
pub fn detect_rushed(ctx: &Ctx<'_>) -> Option<Candidate> {
    let mut seg = Vec::new();
    let mut rest = Vec::new();
    let mut seg_loss = (0.0, 0u32);
    let mut rest_loss = (0.0, 0u32);
    for (gi, g) in ctx.games.iter().enumerate() {
        let Some(a) = &g.analysis else { continue };
        if g.budget_ms == 0 {
            continue;
        }
        for p in a.plies.iter().filter(|p| p.is_decision() && is_critical(p)) {
            let (Some(think), Some(pr)) = (p.think_ms, p.pressure) else {
                continue;
            };
            if matches!(pr, Pressure::Low | Pressure::Scramble | Pressure::Forced) {
                continue;
            }
            let fast = (think as f64) < 0.5 * g.budget_ms as f64;
            let v = f64::from(u8::from(p.is_error()));
            if fast {
                seg.push(Obs {
                    game: gi,
                    t: t_of(g),
                    v,
                });
                seg_loss.0 += p.ep_loss;
                seg_loss.1 += 1;
            } else {
                rest.push(v);
                rest_loss.0 += p.ep_loss;
                rest_loss.1 += 1;
            }
        }
    }
    if seg.len() < 10 || rest.len() < 10 {
        return None;
    }
    let rest_sample = Sample::of(&rest)?;
    let analysed = analysed_count(ctx);
    let impact = {
        let sm = seg_loss.0 / seg_loss.1 as f64;
        let rm = rest_loss.0 / rest_loss.1 as f64;
        Some(((sm - rm).max(0.0)) * seg_loss.1 as f64 / analysed)
    };
    let moves = seg.len();
    let spec = TestedSpec {
        id: "errors:rushed:critical".to_string(),
        family: Family::Time,
        unit: Unit::Share,
        n_unit: "moves",
        seg,
        rest: Some(rest_sample),
        fixed_baseline: 0.0,
        binary: true,
        higher_is_better: false,
        min_effect: 0.05,
        impact_score: impact,
        text: Box::new(move |ev| {
            match ev.kind {
            Kind::Strength => (
                "Quick moves in open positions hold up".to_string(),
                format!(
                    "In balanced middlegame positions you play fast (under half your even-pace budget) {moves} times and err on {} of them, against {} when you take longer.",
                    pct(ev.value),
                    pct(ev.baseline)
                ),
                String::new(),
            ),
            _ => (
                "You move too fast in positions that are still open".to_string(),
                format!(
                    "In balanced middlegame positions with time to spare you played under half your even-pace budget {moves} times. {} of those moves were errors, against {} when you took longer.",
                    pct(ev.value),
                    pct(ev.baseline)
                ),
                "When the evaluation is level, take the extra thirty seconds. Those are the positions the game is decided in, and you have the time for them.".to_string(),
            ),
        }
        }),
    };
    evaluate(spec, ctx)
}

pub fn pressure_table(ctx: &Ctx<'_>) -> Vec<PressureRow> {
    let bands = [
        (Pressure::Comfortable, "comfortable", "Comfortable"),
        (Pressure::Moderate, "moderate", "Moderate"),
        (Pressure::Low, "low", "Low"),
        (Pressure::Scramble, "scramble", "Scramble"),
        (Pressure::Forced, "forced", "Under 3 s"),
    ];
    let mut rows = Vec::new();
    for (band, key, label) in bands {
        let mut moves = 0u32;
        let mut errors = 0u32;
        let mut loss = 0.0;
        for g in ctx.games {
            let Some(a) = &g.analysis else { continue };
            for p in a
                .plies
                .iter()
                .filter(|p| p.is_decision() && p.pressure == Some(band))
            {
                moves += 1;
                loss += p.ep_loss;
                if p.is_error() {
                    errors += 1;
                }
            }
        }
        if moves == 0 {
            continue;
        }
        let (lo, hi) = stats::wilson(errors as f64, moves as f64);
        rows.push(PressureRow {
            pressure: key.to_string(),
            label: label.to_string(),
            moves,
            errors,
            error_rate: errors as f64 / moves as f64,
            error_low: lo,
            error_high: hi,
            mean_ep_loss: loss / moves as f64,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cause_has_its_stored_id_a_label_of_its_own_and_advice() {
        let mut labels: Vec<_> = CAUSES.iter().map(|cause| cause_label(*cause)).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), CAUSES.len());
        for cause in CAUSES {
            let stored = serde_json::to_value(cause).unwrap();
            assert_eq!(stored, cause_id(cause));
            assert_eq!(cause_action(cause).is_empty(), cause == BlunderCause::Other);
        }
    }
}
