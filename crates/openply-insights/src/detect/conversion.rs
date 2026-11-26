//! Conversion and recovery. A position is "clearly winning" when the player's expected points
//! stay at 75% or more for two of their moves in a row (a blip does not count); "clearly losing"
//! is the mirror at 25%. The baseline is what the engine's own expected-points curve says such
//! positions are worth, so no population number is invented.

use super::*;

pub const WINNING_EP: f64 = 0.75;
pub const LOSING_EP: f64 = 0.25;

#[derive(Debug, Clone, Copy)]
struct Reach {
    game: usize,
    score: f64,
    expected: f64,
}

/// First moment two consecutive own moves satisfy `hit`, with the EP at the second.
fn first_sustained(plies: &[PlyFacts], hit: impl Fn(f64) -> bool) -> Option<f64> {
    plies
        .windows(2)
        .find(|w| hit(w[0].ep_after) && hit(w[1].ep_after))
        .map(|w| w[1].ep_after)
}

fn reaches(ctx: &Ctx<'_>, winning: bool) -> Vec<Reach> {
    let mut out = Vec::new();
    for (gi, g) in ctx.games.iter().enumerate() {
        let (Some(a), Some(o)) = (&g.analysis, g.outcome) else {
            continue;
        };
        let found = if winning {
            first_sustained(&a.plies, |ep| ep >= WINNING_EP)
        } else {
            first_sustained(&a.plies, |ep| ep <= LOSING_EP)
        };
        if let Some(expected) = found {
            out.push(Reach {
                game: gi,
                score: o.score(),
                expected,
            });
        }
    }
    out
}

pub fn summary(ctx: &Ctx<'_>) -> Conversion {
    let win = reaches(ctx, true);
    let lose = reaches(ctx, false);
    let count =
        |v: &[Reach], s: f64| v.iter().filter(|r| (r.score - s).abs() < 1e-9).count() as u32;
    let expected_points = |v: &[Reach]| {
        (!v.is_empty()).then(|| v.iter().map(|r| r.expected).sum::<f64>())
    };
    Conversion {
        winning_games: win.len() as u32,
        winning_won: count(&win, 1.0),
        winning_drawn: count(&win, 0.5),
        winning_lost: count(&win, 0.0),
        winning_score: win.iter().map(|r| r.score).sum(),
        winning_expected_points: expected_points(&win),
        losing_games: lose.len() as u32,
        losing_saved_points: lose.iter().map(|r| r.score).sum(),
        losing_expected_points: expected_points(&lose),
    }
}

fn detect_one(ctx: &Ctx<'_>, winning: bool) -> Option<Candidate> {
    let found = reaches(ctx, winning);
    if found.len() < 5 {
        return None;
    }
    let expected = stats::mean(&found.iter().map(|r| r.expected).collect::<Vec<_>>())?;
    let seg: Vec<Obs> = found
        .iter()
        .map(|r| Obs {
            game: r.game,
            t: t_of(&ctx.games[r.game]),
            v: r.score,
        })
        .collect();
    let analysed = ctx
        .games
        .iter()
        .filter(|g| g.analysis.is_some())
        .count()
        .max(1) as f64;
    let reached = found.len() as f64;
    let spec = TestedSpec {
        id: if winning {
            "conversion:winning:score"
        } else {
            "conversion:losing:score"
        }
        .to_string(),
        family: Family::Conversion,
        unit: Unit::Share,
        n_unit: "games",
        seg,
        rest: None,
        fixed_baseline: expected,
        binary: false,
        higher_is_better: true,
        min_effect: 0.10,
        impact_score: None,
        text: Box::new(move |ev| {
            if winning {
                match ev.kind {
                    Kind::Strength => (
                        "You convert winning positions".to_string(),
                        format!(
                            "In {} games you reached a clearly winning position (75% or better for two moves in a row) and scored {}. The engine's own curve puts such positions at about {}.",
                            ev.n,
                            pct(ev.value),
                            pct(ev.baseline)
                        ),
                        String::new(),
                    ),
                    _ => (
                        "You let winning positions slip".to_string(),
                        format!(
                            "In {} games you reached a clearly winning position (75% or better for two moves in a row) and scored {}. The engine's own curve puts such positions at about {}, so you are giving back {:.2} of a point per game.",
                            ev.n,
                            pct(ev.value),
                            pct(ev.baseline),
                            -ev.effect
                        ),
                        "When you are winning, trade pieces, remove counterplay and ask what your opponent wants before each move. Replay your own thrown wins from the first move that gave the advantage back.".to_string(),
                    ),
                }
            } else {
                match ev.kind {
                    Kind::Strength => (
                        "You fight back from bad positions".to_string(),
                        format!(
                            "In {} games you were clearly worse (25% or less for two moves in a row) and still scored {}, where the engine's curve expects about {}.",
                            ev.n,
                            pct(ev.value),
                            pct(ev.baseline)
                        ),
                        String::new(),
                    ),
                    _ => (
                        "You rarely save a bad position".to_string(),
                        format!(
                            "In {} games you were clearly worse (25% or less for two moves in a row) and scored {}, where the engine's curve expects about {}.",
                            ev.n,
                            pct(ev.value),
                            pct(ev.baseline)
                        ),
                        "In a worse position, avoid simplifying into a lost ending. Keep pieces on, set small problems and look for the swindle before you resign yourself to the loss.".to_string(),
                    ),
                }
            }
        }),
    };
    let mut c = evaluate(spec, ctx)?;
    if c.claim.kind == Kind::Weakness && winning {
        let s = (reached / analysed) * (-c.claim.effect);
        c.claim.impact = Some(Impact {
            score_per_game: s,
            rating_points: stats::rating_points_for_score(s),
        });
    }
    Some(c)
}

pub fn detect(ctx: &Ctx<'_>) -> Vec<Candidate> {
    [detect_one(ctx, true), detect_one(ctx, false)]
        .into_iter()
        .flatten()
        .collect()
}
