use std::collections::BTreeSet;

use openply_practice::lessons::{Goal, lessons};
use serde::Deserialize;
use shakmaty::{CastlingMode, Chess, Position, fen::Fen};

#[derive(Deserialize)]
struct Fixture {
    id: String,
    category: String,
    dtm: Option<i32>,
}

fn position(fen: &str) -> Chess {
    fen.parse::<Fen>()
        .expect("fixture FEN parses")
        .into_position::<Chess>(CastlingMode::Standard)
        .expect("lesson position is legal")
}

#[test]
fn every_lesson_is_legal_and_matches_its_recorded_tablebase_result() {
    let fixtures: Vec<Fixture> = serde_json::from_str(include_str!("../fixtures/lessons.json"))
        .expect("recorded tablebase fixture parses");
    let catalogue = lessons();
    assert_eq!(catalogue.len(), fixtures.len());
    assert!(catalogue.len() >= 17);

    let mut ids = BTreeSet::new();
    for fixture in fixtures {
        let lesson = catalogue
            .iter()
            .find(|lesson| lesson.id == fixture.id)
            .unwrap_or_else(|| panic!("missing lesson {}", fixture.id));
        assert!(ids.insert(&lesson.id), "duplicate lesson id");
        let chess = position(lesson.fen);
        let pieces = chess.board().occupied().count();
        assert!(pieces <= 7, "{} has {pieces} pieces", lesson.id);
        assert!(!lesson.title.is_empty());
        assert!(!lesson.lesson.is_empty());

        match lesson.goal {
            Goal::Win => assert_eq!(fixture.category, "win", "{}", lesson.id),
            Goal::Draw => assert_eq!(fixture.category, "draw", "{}", lesson.id),
            Goal::MateIn(moves) => {
                assert_eq!(fixture.category, "win", "{}", lesson.id);
                assert_eq!(fixture.dtm, Some(moves as i32), "{}", lesson.id);
            }
        }
    }
}

#[test]
fn categories_cover_the_complete_requested_endgame_curriculum() {
    let categories: BTreeSet<_> = lessons().iter().map(|lesson| lesson.category).collect();
    for expected in [
        "basic_mates",
        "pawn_endings",
        "rook_endings",
        "minor_piece_endings",
        "queen_endings",
    ] {
        assert!(categories.contains(&expected), "missing {expected}");
    }
}
