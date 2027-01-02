//! A wide, reproducible set of games for the tests that have to reach as much of the copy as they
//! can: the hand-built games, the real preview games, and random play from many positions with made
//! up grades. The random games make no chess sense. They exist to reach sentences.

use std::sync::OnceLock;

use openply_core::{
    BlunderCause, Color, Game, GameAnalysis, GameEvals, GameId, GameResult, Line, MoveClass,
    PositionEval, Pressure, Score,
};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{Chess, EnPassantMode, Move, Position};

use crate::testkit::{self, Script};
use crate::{CoachAddressing, CoachDetail, CoachPersona, CoachVoice, voice_tests};

pub(crate) struct Case {
    pub id: String,
    pub game: Game,
    pub analysis: GameAnalysis,
    pub evals: Option<GameEvals>,
}

/// Starting points of the random games, with how many games each one gets.
const STARTS: &[(&str, usize)] = &[
    (openply_core::START_FEN, 26),
    (
        "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R w KQkq - 0 5",
        6,
    ),
    (
        "r2q1rk1/ppp2ppp/2npbn2/2b1p3/2B1P3/2NPBN2/PPP2PPP/R2Q1RK1 w - - 0 9",
        6,
    ),
    (
        "r4rk1/pp3ppp/2p2q2/3p4/3P4/2PQ1N2/PP3PPP/R3R1K1 w - - 0 20",
        4,
    ),
    ("4r1k1/5ppp/8/8/8/8/P4PPP/3R2K1 w - - 0 30", 4),
    ("8/5pk1/6p1/3P4/8/6P1/5PK1/8 w - - 0 40", 5),
    ("8/3k4/8/8/3K4/3P4/8/8 w - - 0 50", 4),
    ("6k1/P4ppp/8/8/8/8/p4PPP/6K1 w - - 0 40", 4),
    ("8/8/8/8/8/k7/2q5/K7 b - - 0 60", 1),
    ("7k/8/5K2/6Q1/8/8/8/8 w - - 0 60", 3),
    ("7k/8/6K1/8/8/8/8/R7 w - - 0 60", 2),
    ("3r2k1/1p3ppp/8/3N4/8/1B6/PP3PPP/3R2K1 w - - 0 28", 4),
    (
        "r3k2r/ppp2ppp/8/3qn3/8/2N1B3/PPP2PPP/R2QK2R w KQkq - 0 12",
        5,
    ),
];

/// The deterministic number source of the random games.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n.max(1)
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn share(&mut self) -> f64 {
        self.below(1000) as f64 / 1000.0
    }
}

/// A legal move, with captures, checks, castling and promotions more likely than in chance play.
fn any_move(pos: &Chess, dice: &mut Dice) -> Option<Move> {
    let moves = pos.legal_moves();
    let mut bag = Vec::new();
    for mv in &moves {
        let mut after = pos.clone();
        after.play_unchecked(*mv);
        if after.is_checkmate() && dice.chance(70) {
            return Some(*mv);
        }
        let weight = 1
            + 4 * usize::from(mv.is_capture())
            + 2 * usize::from(after.is_check())
            + 12 * usize::from(mv.is_castle())
            + 5 * usize::from(mv.promotion().is_some());
        bag.extend(std::iter::repeat_n(*mv, weight));
    }
    (!bag.is_empty()).then(|| bag[dice.below(bag.len())])
}

fn line(pos: &Chess, first: Move, plies: usize, dice: &mut Dice) -> Vec<String> {
    let mut at = pos.clone();
    let mut out = Vec::new();
    let mut next = Some(first);
    while let Some(mv) = next {
        out.push(UciMove::from_standard(mv).to_string());
        at.play_unchecked(mv);
        next = (out.len() < plies).then(|| any_move(&at, dice)).flatten();
    }
    out
}

fn leak(list: Vec<String>) -> &'static [&'static str] {
    let list: Vec<&'static str> = list
        .into_iter()
        .map(|item| &*Box::leak(item.into_boxed_str()))
        .collect();
    Box::leak(list.into_boxed_slice())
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

fn random_case(number: usize, start: &str) -> Case {
    let mut dice =
        Dice(0x9e37_79b9_7f4a_7c15 ^ (number as u64 + 1).wrapping_mul(0x1234_5678_9abc_def1));
    let mut pos = crate::motifs::parse_position(start).expect("start");
    let mut sans = Vec::new();
    let mut boards = vec![pos.clone()];
    let mut scripts = Vec::new();
    for ply in 1..=64u16 {
        let Some(mv) = any_move(&pos, &mut dice) else {
            break;
        };
        sans.push(SanPlus::from_move(pos.clone(), mv).to_string());
        scripts.push(script(ply, &pos, mv, &mut dice));
        pos.play_unchecked(mv);
        boards.push(pos.clone());
    }
    let sans: Vec<&str> = sans.iter().map(String::as_str).collect();
    let mut game = testkit::game_from_fen_san(&format!("random:{number}"), start, &sans);
    game.user_color = Some(if number.is_multiple_of(2) {
        Color::White
    } else {
        Color::Black
    });
    let (result, termination) = match number % 7 {
        0 => (GameResult::WhiteWins, "Time forfeit"),
        1 => (GameResult::BlackWins, "Normal"),
        2 => (GameResult::Draw, "Normal"),
        3 => (GameResult::WhiteWins, "Morphy won by resignation"),
        4 => (GameResult::BlackWins, "Abandoned"),
        5 => (GameResult::WhiteWins, "Morphy won by checkmate"),
        _ => (GameResult::Unknown, "Unterminated"),
    };
    game.result = result;
    game.termination = Some(termination.to_string());
    testkit::apply_clocks(&mut game, &scripts);
    let mut analysis = testkit::analysis_for(&game, &scripts);
    for ply in &mut analysis.plies {
        ply.turning_point = dice.chance(8);
    }
    let evals = GameEvals {
        game_id: GameId(game.id.0.clone()),
        profile: analysis.profile.clone(),
        positions: boards
            .iter()
            .enumerate()
            .map(|(index, board)| PositionEval {
                fen: Fen::from_position(board, EnPassantMode::Legal).to_string(),
                depth: 16,
                lines: lines(board, analysis.plies.get(index), &mut dice),
                source: None,
                search_ms: None,
            })
            .collect(),
    };
    Case {
        id: game.id.0.clone(),
        game,
        analysis,
        evals: Some(evals),
    }
}

fn script(ply: u16, pos: &Chess, played: Move, dice: &mut Dice) -> Script {
    let mut after = pos.clone();
    after.play_unchecked(played);
    let only = pos.legal_moves().len() == 1;
    let class = match dice.below(100) {
        _ if only => MoveClass::Forced,
        0..=11 if ply <= 8 => MoveClass::Book,
        0..=17 => MoveClass::Best,
        18..=26 => MoveClass::Excellent,
        27..=36 => MoveClass::Good,
        37..=49 => MoveClass::Inaccuracy,
        50..=63 => MoveClass::Mistake,
        64..=71 => MoveClass::Miss,
        72..=87 => MoveClass::Blunder,
        88..=93 => MoveClass::Great,
        _ => MoveClass::Brilliant,
    };
    let before = 0.05 + 0.9 * dice.share();
    let loss = match class {
        MoveClass::Inaccuracy => 0.05 + 0.05 * dice.share(),
        MoveClass::Mistake | MoveClass::Miss => 0.10 + 0.10 * dice.share(),
        MoveClass::Blunder => 0.20 + 0.5 * dice.share(),
        MoveClass::Good => 0.03,
        MoveClass::Excellent => 0.01,
        _ => 0.0,
    };
    let mut script = Script::new(ply, class, before, (before - loss).max(0.0));
    let error = class.retry_eligible();
    let mut other = any_move(pos, dice);
    if error && other == Some(played) {
        other = pos.legal_moves().into_iter().find(|mv| *mv != played);
    }
    if let Some(best) = if error || dice.chance(30) {
        other
    } else {
        Some(played)
    } {
        let pv = leak(line(pos, best, 6, dice));
        script = script.best(pv[0], pv);
        if dice.chance(25) {
            script = script.best_class(if dice.chance(50) {
                MoveClass::Great
            } else {
                MoveClass::Brilliant
            });
        }
    }
    if error {
        script = script.cause(CAUSES[dice.below(CAUSES.len())]);
    }
    if after.is_checkmate() {
        script.ep_before = 1.0;
        script.ep_after = 1.0;
        script = script.mate(1).score_after(Score::Mate(1));
    } else {
        if dice.chance(12) {
            script = script.mate(2 + dice.below(4) as i32);
            if error && dice.chance(60) {
                script = script.score_after(Score::Cp(dice.below(900) as i32 - 200));
            }
        }
        if error && dice.chance(15) {
            script = script.score_after(Score::Mate(-1 - dice.below(4) as i32));
        }
    }
    let think = [400, 900, 3_000, 8_000, 25_000, 70_000, 190_000][dice.below(7)];
    let clock = [500, 1_000, 4_000, 18_000, 45_000, 300_000, 4_000_000][dice.below(7)];
    if dice.chance(60) {
        script = script.clock(think, clock);
        script = script.pressure(
            [
                Pressure::Comfortable,
                Pressure::Low,
                Pressure::Scramble,
                Pressure::Forced,
            ][dice.below(4)],
        );
    }
    script
}

fn lines(board: &Chess, ply: Option<&openply_core::PlyAnalysis>, dice: &mut Dice) -> Vec<Line> {
    let mut firsts: Vec<Move> = Vec::new();
    if let Some(best) = ply.and_then(|p| p.best_uci.as_deref())
        && let Some(mv) = crate::brilliant::move_in(board, best)
    {
        firsts.push(mv);
    }
    for _ in 0..4 {
        if let Some(mv) = any_move(board, dice)
            && !firsts.contains(&mv)
        {
            firsts.push(mv);
        }
    }
    let mut score = 500 - dice.below(1000) as i32;
    firsts
        .into_iter()
        .take(3)
        .map(|mv| {
            let pv = line(board, mv, 6, dice);
            let shown = if dice.chance(8) {
                Score::Mate(1 + dice.below(4) as i32)
            } else {
                Score::Cp(score)
            };
            score -= [5, 20, 90, 250][dice.below(4)];
            Line {
                uci: pv[0].clone(),
                score: shown,
                pv,
                depth: 16,
                nodes: None,
            }
        })
        .collect()
}

pub(crate) fn cases() -> &'static [Case] {
    static CASES: OnceLock<Vec<Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let mut all = Vec::new();
        for (index, (game, analysis)) in voice_tests::games().into_iter().enumerate() {
            all.push(Case {
                id: format!("built:{index}"),
                game,
                analysis,
                evals: None,
            });
        }
        for number in 1..=3 {
            let (game, analysis, evals) = testkit::preview_game(number);
            all.push(Case {
                id: format!("preview:{number}"),
                game,
                analysis,
                evals: Some(evals),
            });
        }
        let starts = STARTS
            .iter()
            .flat_map(|(fen, times)| std::iter::repeat_n(*fen, *times));
        all.extend(
            starts
                .enumerate()
                .map(|(number, fen)| random_case(number, fen)),
        );
        all
    })
}

/// Runs `check` over every case with four workers and returns the results in case order.
pub(crate) fn each<T: Send>(check: impl Fn(usize, &Case) -> T + Sync) -> Vec<T> {
    const WORKERS: usize = 4;
    let cases = cases();
    let check = &check;
    let mut found: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|worker| {
                scope.spawn(move || {
                    cases
                        .iter()
                        .enumerate()
                        .skip(worker)
                        .step_by(WORKERS)
                        .map(|(index, case)| (index, check(index, case)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect()
    });
    found.sort_by_key(|(index, _)| *index);
    found.into_iter().map(|(_, value)| value).collect()
}

/// Every personality for a case, with the length and the way of addressing moving on from case to
/// case so that all combinations turn up.
pub(crate) fn voices(case: usize) -> impl Iterator<Item = CoachVoice> {
    CoachPersona::ALL
        .into_iter()
        .enumerate()
        .map(move |(index, persona)| CoachVoice {
            addressing: [
                CoachAddressing::You,
                CoachAddressing::Colors,
                CoachAddressing::Names,
            ][(case + index) % 3],
            detail: [
                CoachDetail::Detailed,
                CoachDetail::Normal,
                CoachDetail::Brief,
                CoachDetail::Detailed,
            ][(case / 3 + index) % 4],
            persona,
            ..CoachVoice::default()
        })
}
