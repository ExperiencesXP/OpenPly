//! Per-game performance-rating estimate (spec 3.4): documented formula, anchored to both players'
//! ratings, always labelled "estimate" in the UI.

use openply_core::{GameRatings, PlyAnalysis};

pub fn estimate_game_ratings(
    plies: &[PlyAnalysis],
    white_rating: Option<u16>,
    black_rating: Option<u16>,
) -> GameRatings {
    let _ = (plies, white_rating, black_rating);
    unimplemented!("lane G")
}
