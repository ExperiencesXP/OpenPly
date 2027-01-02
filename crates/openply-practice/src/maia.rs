//! Maia-2 human-like move prediction: board tensor encoding, 1,880-move vocabulary, masked
//! softmax decoding, policy trait, deterministic sampling, and zero-download engine fallback.
//!
//! Input/output layout matches the open-source Maia-2 ONNX specification (Tang et al., NeurIPS 2024):
//! * `boards`: `float32 [batch, 18, 8, 8]` from the side-to-move's point of view (Black mirrored)
//! * `elo_self`, `elo_oppo`: `int64 [batch]` Elo bucket in `0..=10`
//! * `logits_move`: `float32 [batch, 1880]` raw logits over the canonical Maia-2 move vocabulary
//! * `logits_value`: `float32 [batch]` optional value logit (`v_stm = clamp(v / 2 + 0.5, 0, 1)`)

use std::collections::HashMap;
use std::sync::OnceLock;

use openply_core::PositionEval;
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{
    CastlingMode, Chess, Color as ShakmatyColor, File, FromSetup, Position, Rank, Role, Square,
};

use crate::PracticeError;
use crate::strength::{MoveChoice, move_probabilities, sample_index};

/// Number of input board feature planes in Maia-2.
pub const MAIA_NUM_CHANNELS: usize = 18;
/// Flat length of one encoded Maia-2 board tensor (`18 * 8 * 8`).
pub const MAIA_BOARD_SIZE: usize = MAIA_NUM_CHANNELS * 64;
/// Size of Maia-2's canonical move vocabulary.
pub const MAIA_NUM_MOVES: usize = 1_880;
/// Number of Maia-2 Elo rating buckets (`<1100` through `>=2000`).
pub const MAIA_NUM_ELO_CATEGORIES: usize = 11;

/// Minimum probability threshold used when sampling human moves to suppress ultra-low-probability
/// noise while preserving realistic human error profiles.
pub const DEFAULT_MIN_P: f64 = 0.01;

/// Which model produced a [`HumanMovePrediction`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanPolicySource {
    /// Local Maia / Maia-2 ONNX neural weights.
    MaiaOnnx,
    /// Deterministic test/mock policy fixture.
    MockPolicy,
    /// Zero-download Stockfish Multi-PV softmax fallback.
    EngineFallback,
}

/// One legal move with its predicted probability of being played by a human at `target_elo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HumanMoveProb {
    pub uci: String,
    pub san: String,
    pub probability: f64,
}

/// Full human move-probability distribution for one position and target rating.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HumanMovePrediction {
    pub fen: String,
    pub target_elo: u16,
    /// Legal moves sorted from most likely to least likely; probabilities sum to 1.0.
    pub moves: Vec<HumanMoveProb>,
    /// Expected score (0..1) from White's point of view, when the model provides a value head.
    pub win_probability: Option<f64>,
    pub source: HumanPolicySource,
}

/// Encoded Maia-2 board tensor (`[18, 8, 8]` flattened as `channel * 64 + rank * 8 + file`).
#[derive(Debug, Clone, PartialEq)]
pub struct EncodedBoard {
    pub planes: Vec<f32>,
    /// `true` when Black is to move and the board was mirrored vertically before encoding.
    pub mirrored: bool,
}

/// A policy backend capable of producing raw Maia-2 move logits (length 1,880) and optional value
/// logit for an encoded position and Elo category pair.
pub trait MaiaPolicy: Send + Sync {
    fn evaluate_logits(
        &self,
        encoded: &EncodedBoard,
        elo_self: i64,
        elo_oppo: i64,
    ) -> Result<(Vec<f32>, Option<f32>), PracticeError>;

    fn source(&self) -> HumanPolicySource {
        HumanPolicySource::MaiaOnnx
    }
}

/// Map a numeric Elo rating (e.g. 800..=2200) into Maia-2's 11 skill buckets (`0..=10`).
///
/// `< 1100 -> 0`, `[1100, 1200) -> 1`, ..., `[1900, 2000) -> 9`, `>= 2000 -> 10`.
pub fn elo_category(elo: u16) -> i64 {
    if elo < 1_100 {
        0
    } else if elo >= 2_000 {
        10
    } else {
        i64::from((elo - 1_100) / 100 + 1)
    }
}

/// Mirror a UCI move vertically (`a2a4 <-> a7a5`), preserving any promotion suffix.
pub fn mirror_uci(uci: &str) -> String {
    let bytes = uci.as_bytes();
    if bytes.len() < 4 {
        return uci.to_string();
    }
    let mirror_rank = |b: u8| -> char {
        if (b'1'..=b'8').contains(&b) {
            char::from(b'9' - (b - b'0'))
        } else {
            char::from(b)
        }
    };
    let mut out = String::with_capacity(uci.len());
    out.push(char::from(bytes[0]));
    out.push(mirror_rank(bytes[1]));
    out.push(char::from(bytes[2]));
    out.push(mirror_rank(bytes[3]));
    if uci.len() > 4 {
        out.push_str(&uci[4..]);
    }
    out
}

fn square_name(sq: usize) -> String {
    const FILES: [char; 8] = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
    let file = FILES[sq % 8];
    let rank = char::from(b'1' + (sq / 8) as u8);
    format!("{file}{rank}")
}

/// Canonical 1,880-entry Maia-2 move vocabulary in exact `maia2.utils.get_all_possible_moves()`
/// order: for each square `a1..h8`, all queen-like moves in descending target-square order, then
/// all knight moves in descending target-square order, followed by the 88 White promotions from
/// rank 7 (`q, r, b, n`).
pub fn all_moves() -> &'static [String] {
    static VOCAB: OnceLock<Vec<String>> = OnceLock::new();
    VOCAB.get_or_init(|| {
        let mut moves = Vec::with_capacity(MAIA_NUM_MOVES);
        for sq in 0..64usize {
            let r = (sq / 8) as isize;
            let f = (sq % 8) as isize;
            let from = square_name(sq);
            for target in (0..64usize).rev() {
                if target == sq {
                    continue;
                }
                let tr = (target / 8) as isize;
                let tf = (target % 8) as isize;
                let dr = (tr - r).abs();
                let df = (tf - f).abs();
                if dr == 0 || df == 0 || dr == df {
                    moves.push(format!("{from}{}", square_name(target)));
                }
            }
            for target in (0..64usize).rev() {
                let tr = (target / 8) as isize;
                let tf = (target % 8) as isize;
                let dr = (tr - r).abs();
                let df = (tf - f).abs();
                if (dr == 1 && df == 2) || (dr == 2 && df == 1) {
                    moves.push(format!("{from}{}", square_name(target)));
                }
            }
        }
        const FILES: [char; 8] = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
        const PROMOS: [char; 4] = ['q', 'r', 'b', 'n'];
        for file in 0..8isize {
            let src = format!("{}7", FILES[file as usize]);
            for df in [0isize, -1, 1] {
                let target_file = file + df;
                if (0..8).contains(&target_file) {
                    let dst = format!("{}8", FILES[target_file as usize]);
                    for promo in PROMOS {
                        moves.push(format!("{src}{dst}{promo}"));
                    }
                }
            }
        }
        debug_assert_eq!(moves.len(), MAIA_NUM_MOVES);
        moves
    })
}

/// Look up a mirrored-frame UCI move's index in the 1,880-move vocabulary.
pub fn move_index(uci: &str) -> Option<usize> {
    static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let map = INDEX.get_or_init(|| {
        all_moves()
            .iter()
            .enumerate()
            .map(|(idx, uci)| (uci.as_str(), idx))
            .collect()
    });
    map.get(uci).copied()
}

fn parse_chess(fen_str: &str) -> Result<Chess, PracticeError> {
    let fen = Fen::from_ascii(fen_str.trim().as_bytes())
        .map_err(|error| PracticeError::Invalid(format!("invalid FEN: {error}")))?;
    Chess::from_setup(fen.into_setup(), CastlingMode::Standard)
        .map_err(|error| PracticeError::Invalid(format!("illegal position: {error}")))
}

fn role_channel(role: Role) -> usize {
    match role {
        Role::Pawn => 0,
        Role::Knight => 1,
        Role::Bishop => 2,
        Role::Rook => 3,
        Role::Queen => 4,
        Role::King => 5,
    }
}

/// Encode a chess position into Maia-2's `[18, 8, 8]` float32 tensor.
pub fn encode_position(fen_str: &str) -> Result<EncodedBoard, PracticeError> {
    let position = parse_chess(fen_str)?;
    let mirrored = position.turn() == ShakmatyColor::Black;
    let mut planes = vec![0.0f32; MAIA_BOARD_SIZE];

    let board = position.board();
    for (square, piece) in board.iter() {
        let sq = usize::from(square);
        let target = if mirrored { sq ^ 56 } else { sq };
        let own = piece.color == position.turn();
        let channel = role_channel(piece.role) + if own { 0 } else { 6 };
        planes[channel * 64 + target] = 1.0;
    }

    // Channel 12: side-to-move plane (always 1.0 after mirroring).
    planes[12 * 64..13 * 64].fill(1.0);

    // Channels 13..=16: castling rights K, Q, k, q (after mirroring), cleaned to standard squares.
    let castles = position.castles();
    let has_right = |color: ShakmatyColor, side: shakmaty::CastlingSide| -> bool {
        let rook_sq = match (color, side) {
            (ShakmatyColor::White, shakmaty::CastlingSide::KingSide) => Square::H1,
            (ShakmatyColor::White, shakmaty::CastlingSide::QueenSide) => Square::A1,
            (ShakmatyColor::Black, shakmaty::CastlingSide::KingSide) => Square::H8,
            (ShakmatyColor::Black, shakmaty::CastlingSide::QueenSide) => Square::A8,
        };
        let king_sq = match color {
            ShakmatyColor::White => Square::E1,
            ShakmatyColor::Black => Square::E8,
        };
        castles.has(color, side)
            && board.piece_at(king_sq)
                == Some(shakmaty::Piece {
                    color,
                    role: Role::King,
                })
            && board.piece_at(rook_sq)
                == Some(shakmaty::Piece {
                    color,
                    role: Role::Rook,
                })
    };
    let rights = if mirrored {
        [
            has_right(ShakmatyColor::Black, shakmaty::CastlingSide::KingSide),
            has_right(ShakmatyColor::Black, shakmaty::CastlingSide::QueenSide),
            has_right(ShakmatyColor::White, shakmaty::CastlingSide::KingSide),
            has_right(ShakmatyColor::White, shakmaty::CastlingSide::QueenSide),
        ]
    } else {
        [
            has_right(ShakmatyColor::White, shakmaty::CastlingSide::KingSide),
            has_right(ShakmatyColor::White, shakmaty::CastlingSide::QueenSide),
            has_right(ShakmatyColor::Black, shakmaty::CastlingSide::KingSide),
            has_right(ShakmatyColor::Black, shakmaty::CastlingSide::QueenSide),
        ]
    };
    for (idx, has) in rights.into_iter().enumerate() {
        if has {
            let start = (13 + idx) * 64;
            planes[start..start + 64].fill(1.0);
        }
    }

    // Channel 17: en-passant target square (verbatim from FEN, mirrored if Black to move).
    if let Some(ep_field) = fen_str.split_whitespace().nth(3)
        && ep_field != "-"
        && let Ok(ep_sq) = ep_field.parse::<Square>()
    {
        let sq = usize::from(ep_sq);
        let target = if mirrored { sq ^ 56 } else { sq };
        planes[17 * 64 + target] = 1.0;
    }

    Ok(EncodedBoard { planes, mirrored })
}

/// Mask raw 1,880-length Maia-2 logits to legal moves and apply numerically stable softmax.
pub fn decode_legal_moves(
    fen_str: &str,
    logits: &[f32],
    value_logit: Option<f32>,
    target_elo: u16,
    source: HumanPolicySource,
) -> Result<HumanMovePrediction, PracticeError> {
    if logits.len() < MAIA_NUM_MOVES {
        return Err(PracticeError::Invalid(format!(
            "expected at least {MAIA_NUM_MOVES} policy logits, got {}",
            logits.len()
        )));
    }
    let position = parse_chess(fen_str)?;
    let mirrored = position.turn() == ShakmatyColor::Black;
    let legal = position.legal_moves();
    if legal.is_empty() {
        return Err(PracticeError::Invalid(
            "no legal moves in this position".to_string(),
        ));
    }

    let mut scored: Vec<(String, String, f64)> = Vec::with_capacity(legal.len());
    for mv in legal {
        let uci = UciMove::from_move(mv, CastlingMode::Standard).to_string();
        let san = SanPlus::from_move(position.clone(), mv).to_string();
        let lookup = if mirrored {
            mirror_uci(&uci)
        } else {
            uci.clone()
        };
        let logit = move_index(&lookup)
            .and_then(|idx| logits.get(idx).copied())
            .filter(|v| v.is_finite())
            .map(f64::from)
            .unwrap_or(-20.0);
        scored.push((uci, san, logit));
    }

    let max_logit = scored
        .iter()
        .map(|(_, _, l)| *l)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut weights: Vec<f64> = scored
        .iter()
        .map(|(_, _, l)| (l - max_logit).exp())
        .collect();
    let total: f64 = weights.iter().sum();
    if total > 0.0 {
        for w in &mut weights {
            *w /= total;
        }
    } else {
        let uniform = 1.0 / scored.len() as f64;
        weights.fill(uniform);
    }

    let mut moves: Vec<HumanMoveProb> = scored
        .into_iter()
        .zip(weights)
        .map(|((uci, san, _), probability)| HumanMoveProb {
            uci,
            san,
            probability,
        })
        .collect();

    moves.sort_by(|a, b| {
        b.probability
            .total_cmp(&a.probability)
            .then_with(|| a.uci.cmp(&b.uci))
    });

    let win_probability = value_logit.filter(|v| v.is_finite()).map(|v| {
        let stm = (f64::from(v) / 2.0 + 0.5).clamp(0.0, 1.0);
        if mirrored { 1.0 - stm } else { stm }
    });

    Ok(HumanMovePrediction {
        fen: fen_str.to_string(),
        target_elo,
        moves,
        win_probability,
        source,
    })
}

/// Predict human move probabilities at `target_elo` using any [`MaiaPolicy`] implementation.
pub fn predict_human_moves_with_policy(
    fen: &str,
    target_elo: u16,
    opponent_elo: Option<u16>,
    policy: &dyn MaiaPolicy,
) -> Result<HumanMovePrediction, PracticeError> {
    let encoded = encode_position(fen)?;
    let elo_self = elo_category(target_elo);
    let elo_oppo = elo_category(opponent_elo.unwrap_or(target_elo));
    let (logits, value) = policy.evaluate_logits(&encoded, elo_self, elo_oppo)?;
    decode_legal_moves(fen, &logits, value, target_elo, policy.source())
}

/// Zero-download fallback: derive a human move-probability distribution from Stockfish's Multi-PV
/// evaluation using the rating-conditioned softmax in [`crate::strength`].
pub fn predict_human_moves_from_eval(
    evaluation: &PositionEval,
    target_elo: u16,
) -> Result<HumanMovePrediction, PracticeError> {
    let position = parse_chess(&evaluation.fen)?;
    let probs = move_probabilities(evaluation, Some(target_elo));
    if probs.is_empty() {
        return Err(PracticeError::Invalid(
            "evaluation contains no candidate lines".to_string(),
        ));
    }
    let mut moves = Vec::with_capacity(evaluation.lines.len());
    for (line, probability) in evaluation.lines.iter().zip(probs) {
        let san = UciMove::from_ascii(line.uci.as_bytes())
            .ok()
            .and_then(|uci| uci.to_move(&position).ok())
            .map(|mv| SanPlus::from_move(position.clone(), mv).to_string())
            .unwrap_or_else(|| line.uci.clone());
        moves.push(HumanMoveProb {
            uci: line.uci.clone(),
            san,
            probability,
        });
    }
    moves.sort_by(|a, b| {
        b.probability
            .total_cmp(&a.probability)
            .then_with(|| a.uci.cmp(&b.uci))
    });
    Ok(HumanMovePrediction {
        fen: evaluation.fen.clone(),
        target_elo,
        moves,
        win_probability: None,
        source: HumanPolicySource::EngineFallback,
    })
}

/// Deterministically sample one move from a [`HumanMovePrediction`], applying an optional
/// `min_p` filter (discarding moves below `min_p` probability unless all moves fall below it)
/// and renormalizing before sampling with `seed`.
pub fn sample_human_move(
    prediction: &HumanMovePrediction,
    seed: u64,
    min_p: f64,
) -> Option<MoveChoice> {
    if prediction.moves.is_empty() {
        return None;
    }
    let filtered: Vec<&HumanMoveProb> = prediction
        .moves
        .iter()
        .filter(|m| m.probability >= min_p)
        .collect();
    let pool: Vec<&HumanMoveProb> = if filtered.is_empty() {
        prediction.moves.iter().collect()
    } else {
        filtered
    };
    let total: f64 = pool.iter().map(|m| m.probability).sum();
    let probabilities: Vec<f64> = if total > 0.0 {
        pool.iter().map(|m| m.probability / total).collect()
    } else {
        vec![1.0 / pool.len() as f64; pool.len()]
    };
    let selected = sample_index(&probabilities, &prediction.fen, seed)?;
    Some(MoveChoice {
        uci: pool[selected].uci.clone(),
        probabilities,
    })
}

/// Tiny deterministic Elo-conditioned mock policy for offline tests and fixtures.
///
/// Prefers central/developing moves at higher Elo buckets and spreads probability more broadly
/// (including pawn pushes and edge moves) at lower Elo buckets, without requiring any ONNX weights.
#[derive(Debug, Default, Clone)]
pub struct MockMaiaPolicy {
    /// Optional explicit per-UCI logit overrides (in mirrored White-to-move frame).
    pub overrides: HashMap<String, f32>,
}

impl MockMaiaPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_override(mut self, uci: impl Into<String>, logit: f32) -> Self {
        self.overrides.insert(uci.into(), logit);
        self
    }
}

fn sq_centrality(sq: Square) -> f32 {
    let f = f32::from(u8::from(sq.file())) - 3.5;
    let r = f32::from(u8::from(sq.rank())) - 3.5;
    let dist = (f * f + r * r).sqrt();
    (5.0 - dist).max(0.0) / 5.0
}

impl MaiaPolicy for MockMaiaPolicy {
    fn evaluate_logits(
        &self,
        _encoded: &EncodedBoard,
        elo_self: i64,
        _elo_oppo: i64,
    ) -> Result<(Vec<f32>, Option<f32>), PracticeError> {
        let skill = (elo_self.clamp(0, 10) as f32) / 10.0;
        let mut logits = vec![0.0f32; MAIA_NUM_MOVES];
        for (idx, uci) in all_moves().iter().enumerate() {
            if let Some(&forced) = self.overrides.get(uci) {
                logits[idx] = forced;
                continue;
            }
            let bytes = uci.as_bytes();
            let to_file = File::new(u32::from(bytes[2].saturating_sub(b'a')));
            let to_rank = Rank::new(u32::from(bytes[3].saturating_sub(b'1')));
            let dst = Square::from_coords(to_file, to_rank);
            let center = sq_centrality(dst);
            // Higher Elo concentrates mass on central/classical squares and castling; lower Elo
            // flattens temperature so non-best moves are picked more frequently.
            let castle_bonus = if uci == "e1g1" || uci == "e1c1" {
                0.8 * skill
            } else {
                0.0
            };
            let promo_bonus = if uci.ends_with('q') {
                1.5 + 1.5 * skill
            } else {
                0.0
            };
            logits[idx] = center * (0.6 + 2.4 * skill) + castle_bonus + promo_bonus;
        }
        Ok((logits, Some(0.0)))
    }

    fn source(&self) -> HumanPolicySource {
        HumanPolicySource::MockPolicy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{Line, Score};

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

    #[test]
    fn canonical_vocabulary_has_exact_1880_unique_moves_matching_maia2_order() {
        let vocab = all_moves();
        assert_eq!(vocab.len(), MAIA_NUM_MOVES);
        assert_eq!(vocab[0], "a1h8");
        assert_eq!(vocab[1], "a1a8");
        assert_eq!(vocab[20], "a1b1");
        assert_eq!(vocab[21], "a1b3");
        assert_eq!(vocab[22], "a1c2");
        assert_eq!(vocab.last().map(String::as_str), Some("h7g8n"));
        assert_eq!(
            move_index("e2e4"),
            Some(vocab.iter().position(|m| m == "e2e4").unwrap())
        );
        assert_eq!(
            move_index("e1g1"),
            Some(vocab.iter().position(|m| m == "e1g1").unwrap())
        );
        assert_eq!(
            move_index("a7a8q"),
            Some(vocab.iter().position(|m| m == "a7a8q").unwrap())
        );
        // Every entry is unique.
        let unique: std::collections::HashSet<&str> = vocab.iter().map(String::as_str).collect();
        assert_eq!(unique.len(), MAIA_NUM_MOVES);
    }

    #[test]
    fn elo_buckets_cover_800_to_2200() {
        assert_eq!(elo_category(800), 0);
        assert_eq!(elo_category(1099), 0);
        assert_eq!(elo_category(1100), 1);
        assert_eq!(elo_category(1500), 5);
        assert_eq!(elo_category(1999), 9);
        assert_eq!(elo_category(2000), 10);
        assert_eq!(elo_category(2200), 10);
    }

    #[test]
    fn encoding_mirrors_black_to_move_and_preserves_castling_and_ep() {
        let white = encode_position(START).unwrap();
        assert_eq!(white.planes.len(), MAIA_BOARD_SIZE);
        assert!(!white.mirrored);
        // White pawn on e2 (rank 1, file 4 -> sq 12), channel 0.
        assert_eq!(white.planes[12], 1.0);
        // Turn plane all ones.
        assert!(white.planes[12 * 64..13 * 64].iter().all(|&v| v == 1.0));
        // All four castling planes all ones.
        for ch in 13..=16 {
            assert!(
                white.planes[ch * 64..(ch + 1) * 64]
                    .iter()
                    .all(|&v| v == 1.0)
            );
        }

        let black = encode_position(AFTER_E4).unwrap();
        assert!(black.mirrored);
        // After mirroring Black-to-move: Black's own pawn on e7 maps to e2 (sq 12) in channel 0.
        assert_eq!(black.planes[12], 1.0);
        // White's pawn on e4 (sq 28) mirrors to e5 (sq 28 ^ 56 = 36) in opponent pawn channel 6.
        assert_eq!(black.planes[6 * 64 + 36], 1.0);

        let ep_fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        let ep_enc = encode_position(ep_fen).unwrap();
        // e3 = rank 2, file 4 = sq 20 -> mirrored = 20 ^ 56 = 44 (e6).
        assert_eq!(ep_enc.planes[17 * 64 + 44], 1.0);
    }

    #[test]
    fn mock_policy_predicts_normalized_legal_distribution_and_handles_black_mirroring() {
        let policy = MockMaiaPolicy::new().with_override("e2e4", 6.0);
        let white_pred = predict_human_moves_with_policy(START, 1500, None, &policy).unwrap();
        assert_eq!(white_pred.source, HumanPolicySource::MockPolicy);
        assert_eq!(white_pred.moves.len(), 20);
        assert_eq!(white_pred.moves[0].uci, "e2e4");
        assert_eq!(white_pred.moves[0].san, "e4");
        let sum: f64 = white_pred.moves.iter().map(|m| m.probability).sum();
        assert!((sum - 1.0).abs() < 1e-9);

        // When Black is to move, mirrored override "e2e4" corresponds to Black's "e7e5".
        let black_pred = predict_human_moves_with_policy(AFTER_E4, 1500, None, &policy).unwrap();
        assert_eq!(black_pred.moves[0].uci, "e7e5");
        assert_eq!(black_pred.moves[0].san, "e5");

        // Sampling is deterministic for a fixed seed.
        let a = sample_human_move(&black_pred, 42, DEFAULT_MIN_P).unwrap();
        let b = sample_human_move(&black_pred, 42, DEFAULT_MIN_P).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.uci, "e7e5");
    }

    #[test]
    fn higher_elo_concentrates_probability_more_than_lower_elo() {
        let policy = MockMaiaPolicy::new();
        let low = predict_human_moves_with_policy(START, 800, None, &policy).unwrap();
        let high = predict_human_moves_with_policy(START, 2200, None, &policy).unwrap();
        assert!(high.moves[0].probability > low.moves[0].probability);
    }

    #[test]
    fn zero_download_engine_fallback_produces_valid_human_distribution() {
        let eval = PositionEval {
            fen: START.to_string(),
            depth: 12,
            source: None,
            search_ms: None,
            lines: vec![
                Line {
                    uci: "e2e4".into(),
                    pv: vec!["e2e4".into()],
                    score: Score::Cp(30),
                    depth: 12,
                    nodes: None,
                },
                Line {
                    uci: "d2d4".into(),
                    pv: vec!["d2d4".into()],
                    score: Score::Cp(25),
                    depth: 12,
                    nodes: None,
                },
                Line {
                    uci: "g1f3".into(),
                    pv: vec!["g1f3".into()],
                    score: Score::Cp(15),
                    depth: 12,
                    nodes: None,
                },
            ],
        };
        let pred = predict_human_moves_from_eval(&eval, 1200).unwrap();
        assert_eq!(pred.source, HumanPolicySource::EngineFallback);
        assert_eq!(pred.moves.len(), 3);
        assert_eq!(pred.moves[0].san, "e4");
        let sum: f64 = pred.moves.iter().map(|m| m.probability).sum();
        assert!((sum - 1.0).abs() < 1e-9);
    }
}
