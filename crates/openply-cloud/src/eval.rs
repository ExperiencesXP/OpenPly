//! Lichess cloud-eval payloads and their conversion to [`openply_core::PositionEval`].
//!
//! Every shape here was checked against the live API on 2026-11-25:
//!
//! ```text
//! GET https://lichess.org/api/cloud-eval?fen=<FEN>&multiPv=3
//! 200 {"fen":"rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
//!      "knodes":119133,"depth":60,
//!      "pvs":[{"moves":"e7e5 g1f3 …","cp":22},{"moves":"c7c6 …","cp":27}]}
//! 200 {"fen":"…/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq g3 0 2","knodes":235,"depth":245,
//!      "pvs":[{"moves":"d8h4","mate":-1}]}            <- Black mates in 1 here
//! 404 {"error":"No cloud evaluation available for that position"}
//! ```
//!
//! Two facts that shape the conversion:
//!
//! * `cp` and `mate` are from **White's** point of view. The second sample is Black to move and
//!   Black delivers mate in one, and the API answers `mate: -1`: from the mover's point of view it
//!   would have been `+1`. [`PositionEval`] scores are from the side to move, so a position with
//!   Black to move is negated.
//! * `moves` is the whole principal variation in UCI, space separated; the first token is the best
//!   move. `pvs` is ordered best first. `multiPv` above 5 is clamped by the server to 5, and the
//!   stored depth differs between the 1-PV and the 3+-PV entries of a position.

use openply_core::{Backend, PositionEval, Score};
use serde::{Deserialize, Serialize};

use crate::validate;

/// One principal variation of a cloud eval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudPv {
    /// The whole PV in UCI, space separated, best first.
    pub moves: String,
    /// Centipawns from White's point of view. Absent when `mate` is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cp: Option<i32>,
    /// Mate distance from White's point of view (negative = White is mated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mate: Option<i32>,
}

impl CloudPv {
    /// The PV as UCI moves; empty when the payload carries none.
    pub fn uci_moves(&self) -> Vec<String> {
        self.moves
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>()
    }

    /// This variation's score from White's point of view, `None` when the payload has neither a
    /// centipawn nor a mate score.
    pub fn white_pov(&self) -> Option<Score> {
        match (self.mate, self.cp) {
            // A mate score wins over a centipawn score if a payload ever carries both.
            (Some(mate), _) => Some(Score::Mate(mate)),
            (None, Some(cp)) => Some(Score::Cp(cp)),
            (None, None) => None,
        }
    }
}

/// One cached position, exactly as `/api/cloud-eval` answered it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudEval {
    /// The FEN the server normalised the request to.
    pub fen: String,
    /// Search size in thousands of nodes (our `Line::nodes` is in nodes).
    #[serde(default)]
    pub knodes: u64,
    /// Search depth. The database holds very deep entries (245 for a mate in 1).
    pub depth: u32,
    #[serde(default)]
    pub pvs: Vec<CloudPv>,
    /// Provider stamp carried through the shared cache; absent means a Lichess response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Backend>,
}

impl CloudEval {
    /// The eval as an [`openply_core::PositionEval`], scores from the side to move and at most
    /// `multipv` lines.
    ///
    /// `fen` is the position that was asked for: the seed is matched to the game by FEN, so the
    /// key the caller used is the one that is kept. Variations with no moves or no score are
    /// dropped; a payload with no usable variation yields a `PositionEval` with no lines, which the
    /// engine crate treats as "not analysed".
    ///
    /// Only the legal prefix of each variation is kept (played from `fen`), so an entry cached
    /// before answers were checked cannot seed an illegal move either; a FEN that does not parse
    /// yields no lines.
    pub fn to_position_eval(&self, fen: &str, multipv: u16) -> PositionEval {
        let white_to_move = white_to_move(fen).unwrap_or(true);
        let width = usize::from(multipv.max(1));
        let asked = validate::position(fen);
        let mut lines = Vec::new();
        for pv in self.pvs.iter().take(width) {
            let Some(white_pov) = pv.white_pov() else {
                continue;
            };
            let mut moves = pv.uci_moves();
            let legal = asked
                .as_ref()
                .map_or(0, |position| validate::legal_prefix(position, &moves));
            moves.truncate(legal);
            let Some(first) = moves.first() else {
                continue;
            };
            lines.push(openply_core::Line {
                uci: first.clone(),
                // Viewpoint conversion: White's score is the mover's score when White moves.
                score: if white_to_move {
                    white_pov
                } else {
                    white_pov.negate()
                },
                pv: moves,
                depth: self.depth_u16(),
                nodes: (self.knodes > 0).then(|| self.knodes.saturating_mul(1000)),
            });
        }
        PositionEval {
            fen: fen.to_string(),
            depth: self.depth_u16(),
            lines,
            source: self.source.or(Some(Backend::Lichess)),
            search_ms: None,
        }
    }

    /// The depth clamped to [`validate::MAX_CLOUD_DEPTH`] (no real search is deeper), as the
    /// domain's `u16`.
    pub fn depth_u16(&self) -> u16 {
        u16::try_from(self.depth.min(validate::MAX_CLOUD_DEPTH)).unwrap_or(u16::MAX)
    }

    /// This answer checked against the position that was asked for, ready to cache.
    ///
    /// Refused (`Err`) when the answer names another position, or when it carries variations but
    /// none of them starts with a legal move. Otherwise each variation is cut to its legal prefix,
    /// variations with no legal move or no score are dropped, and the depth is clamped.
    pub fn checked(mut self, asked_fen: &str) -> Result<CloudEval, String> {
        let asked = validate::position(asked_fen)
            .ok_or_else(|| "the requested FEN is not a legal position".to_string())?;
        if !self.fen.trim().is_empty() && !validate::same_position(&asked, &self.fen) {
            return Err("the answer is for a different position".to_string());
        }
        let offered = self.pvs.len();
        self.pvs.retain_mut(|pv| {
            let moves = pv.uci_moves();
            let legal = validate::legal_prefix(&asked, &moves);
            if legal == 0 || pv.white_pov().is_none() {
                return false;
            }
            if legal < moves.len() {
                pv.moves = moves[..legal].join(" ");
            }
            true
        });
        if offered > 0 && self.pvs.is_empty() {
            return Err("no variation starts with a legal move".to_string());
        }
        self.depth = self.depth.min(validate::MAX_CLOUD_DEPTH);
        Ok(self)
    }
}

/// The side to move of a FEN, or `None` when the FEN is not even two fields long.
fn white_to_move(fen: &str) -> Option<bool> {
    match fen.split_whitespace().nth(1)? {
        "w" => Some(true),
        "b" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A position with Black to move where Black is a little worse (White +0.22).
    const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
    /// Black to move, Black mates in one (`…Qh4#`): the live API answers `mate: -1`.
    const FOOLS_MATE: &str = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq g3 0 2";
    /// White to move, `Qxf7#` mates in one.
    const SCHOLARS_MATE: &str =
        "r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4";

    fn eval(depth: u32, pvs: Vec<CloudPv>) -> CloudEval {
        CloudEval {
            fen: String::new(),
            knodes: 119_133,
            depth,
            pvs,
            source: None,
        }
    }

    #[test]
    fn black_to_move_scores_are_negated_into_the_movers_view() {
        // Live payload for the position after 1.e4.
        let payload = eval(
            60,
            vec![CloudPv {
                moves: "e7e5 g1f3 b8c6".into(),
                cp: Some(22),
                mate: None,
            }],
        );
        let converted = payload.to_position_eval(AFTER_E4, 3);
        assert_eq!(converted.depth, 60);
        assert_eq!(converted.fen, AFTER_E4);
        assert_eq!(converted.source, Some(openply_core::Backend::Lichess));
        let line = converted.best().expect("one line");
        assert_eq!(line.uci, "e7e5");
        assert_eq!(line.pv, vec!["e7e5", "g1f3", "b8c6"]);
        assert_eq!(
            line.score,
            Score::Cp(-22),
            "White is +0.22, so Black to move is -22"
        );
        assert_eq!(line.nodes, Some(119_133_000));
    }

    #[test]
    fn white_to_move_scores_are_kept() {
        let payload = eval(
            75,
            vec![CloudPv {
                moves: "e2e4 e7e5".into(),
                cp: Some(19),
                mate: None,
            }],
        );
        let converted = payload.to_position_eval(openply_core::START_FEN, 1);
        assert_eq!(converted.best().unwrap().score, Score::Cp(19));
    }

    #[test]
    fn mates_are_converted_with_the_same_viewpoint() {
        // Black to move and Black mates in one: White's -1 is Black's +1.
        let black = eval(
            245,
            vec![CloudPv {
                moves: "d8h4".into(),
                cp: None,
                mate: Some(-1),
            }],
        )
        .to_position_eval(FOOLS_MATE, 1);
        assert_eq!(black.best().unwrap().score, Score::Mate(1));
        assert_eq!(black.best().unwrap().pv, vec!["d8h4"]);

        // White to move and White mates in one: nothing to negate.
        let white = eval(
            120,
            vec![CloudPv {
                moves: "h5f7".into(),
                cp: None,
                mate: Some(1),
            }],
        )
        .to_position_eval(SCHOLARS_MATE, 1);
        assert_eq!(white.best().unwrap().score, Score::Mate(1));

        // A mated White (Black mates next, White to move) stays negative.
        let losing = eval(
            100,
            vec![CloudPv {
                moves: "f2f3".into(),
                cp: None,
                mate: Some(-3),
            }],
        )
        .to_position_eval(openply_core::START_FEN, 1);
        assert_eq!(losing.best().unwrap().score, Score::Mate(-3));
    }

    #[test]
    fn multipv_trims_the_returned_lines_and_keeps_their_order() {
        let payload = eval(
            61,
            vec![
                CloudPv {
                    moves: "c2c4 e7e5".into(),
                    cp: Some(19),
                    mate: None,
                },
                CloudPv {
                    moves: "e2e4 e7e5".into(),
                    cp: Some(17),
                    mate: None,
                },
                CloudPv {
                    moves: "g1f3 e7e6".into(),
                    cp: Some(14),
                    mate: None,
                },
            ],
        );
        let two = payload.to_position_eval(openply_core::START_FEN, 2);
        assert_eq!(two.lines.len(), 2);
        assert_eq!(two.best().unwrap().uci, "c2c4");
        assert_eq!(two.lines[1].uci, "e2e4");
        let all = payload.to_position_eval(openply_core::START_FEN, 9);
        assert_eq!(all.lines.len(), 3, "more than the payload holds is fine");
        assert_eq!(all.lines[2].score, Score::Cp(14));
    }

    #[test]
    fn unusable_variations_are_dropped() {
        let payload = eval(
            40,
            vec![
                CloudPv {
                    moves: String::new(),
                    cp: Some(12),
                    mate: None,
                },
                CloudPv {
                    moves: "e2e4 e7e5".into(),
                    cp: None,
                    mate: None,
                },
                CloudPv {
                    moves: "d2d4 d7d5".into(),
                    cp: Some(3),
                    mate: None,
                },
            ],
        );
        let converted = payload.to_position_eval(openply_core::START_FEN, 3);
        assert_eq!(converted.lines.len(), 1);
        assert_eq!(converted.best().unwrap().uci, "d2d4");
    }

    #[test]
    fn an_empty_payload_is_a_position_with_no_lines() {
        let converted = eval(0, Vec::new()).to_position_eval(AFTER_E4, 3);
        assert_eq!(converted.depth, 0);
        assert!(converted.lines.is_empty());
        assert!(converted.best().is_none());
    }

    #[test]
    fn an_unreadable_fen_seeds_nothing() {
        let payload = eval(
            10,
            vec![CloudPv {
                moves: "e2e4".into(),
                cp: Some(20),
                mate: None,
            }],
        );
        assert!(payload.to_position_eval("garbage", 1).lines.is_empty());
    }

    #[test]
    fn depths_beyond_any_real_search_are_clamped() {
        let payload = eval(70_000, Vec::new());
        assert_eq!(payload.depth_u16(), 250);
        assert_eq!(eval(245, Vec::new()).depth_u16(), 245);
    }

    #[test]
    fn only_the_legal_prefix_of_a_variation_seeds() {
        let payload = eval(
            40,
            vec![
                // Illegal from the first move: dropped.
                CloudPv {
                    moves: "e1e8 e7e5".into(),
                    cp: Some(900),
                    mate: None,
                },
                // Legal, then nonsense: cut after the legal part.
                CloudPv {
                    moves: "d2d4 d7d5 a1a8 junk".into(),
                    cp: Some(3),
                    mate: None,
                },
            ],
        );
        let converted = payload.to_position_eval(openply_core::START_FEN, 3);
        assert_eq!(converted.lines.len(), 1);
        assert_eq!(converted.best().unwrap().pv, vec!["d2d4", "d7d5"]);
    }

    #[test]
    fn checked_refuses_another_position_and_unplayable_answers() {
        let mut answer = eval(
            60,
            vec![CloudPv {
                moves: "e7e5 g1f3 zz".into(),
                cp: Some(22),
                mate: None,
            }],
        );
        answer.fen = AFTER_E4.to_string();
        let checked = answer.clone().checked(AFTER_E4).expect("same position");
        assert_eq!(checked.pvs[0].moves, "e7e5 g1f3");

        // The answer names a different position than the one asked for.
        assert!(answer.clone().checked(openply_core::START_FEN).is_err());

        // Every variation is illegal from the asked position.
        let mut illegal = eval(
            60,
            vec![CloudPv {
                moves: "e2e4".into(),
                cp: Some(22),
                mate: None,
            }],
        );
        illegal.fen = AFTER_E4.to_string();
        assert!(illegal.checked(AFTER_E4).is_err());

        // Depth is clamped when the answer is kept.
        let mut deep = eval(
            90_000,
            vec![CloudPv {
                moves: "e2e4".into(),
                cp: Some(20),
                mate: None,
            }],
        );
        deep.fen = openply_core::START_FEN.to_string();
        assert_eq!(deep.checked(openply_core::START_FEN).unwrap().depth, 250);
    }

    #[test]
    fn the_live_payloads_deserialise() {
        let payload: CloudEval = serde_json::from_str(
            r#"{"fen":"rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1","knodes":119133,"depth":60,"pvs":[{"moves":"e7e5 g1f3","cp":22},{"moves":"c7c6 d2d4","cp":27}]}"#,
        )
        .expect("the recorded shape parses");
        assert_eq!(payload.depth, 60);
        assert_eq!(payload.knodes, 119_133);
        assert_eq!(payload.pvs[1].cp, Some(27));
        assert_eq!(payload.pvs[1].mate, None);

        let mate: CloudEval = serde_json::from_str(
            r#"{"fen":"rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq g3 0 2","knodes":235,"depth":245,"pvs":[{"moves":"d8h4","mate":-1}]}"#,
        )
        .expect("the mate shape parses");
        assert_eq!(mate.pvs[0].mate, Some(-1));
        assert_eq!(mate.pvs[0].cp, None);
    }

    #[test]
    fn cached_payloads_round_trip() {
        let payload = eval(
            60,
            vec![CloudPv {
                moves: "e7e5 g1f3".into(),
                cp: Some(22),
                mate: None,
            }],
        );
        let json = serde_json::to_string(&payload).unwrap();
        assert_eq!(serde_json::from_str::<CloudEval>(&json).unwrap(), payload);
    }
}
