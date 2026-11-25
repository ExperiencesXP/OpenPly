use openply_core::{Color, MoveClass, Speed};
use openply_puzzles::model::{
    Puzzle, PuzzleOrigin, PuzzleQuery, PuzzleSource, PuzzleSpeedFilter, PuzzleTimeControl,
};
use openply_puzzles::starter::starter_puzzles;
use openply_puzzles::store::PuzzleStore;

const DAY: i64 = 86_400_000;

fn game_puzzle(id: &str, rating: i32, speed: Speed, initial_ms: u64, increment_ms: u64) -> Puzzle {
    let mut puzzle = starter_puzzles().unwrap().remove(0);
    puzzle.id = id.into();
    puzzle.rating = rating;
    puzzle.source = PuzzleSource::Game;
    puzzle.origin = Some(PuzzleOrigin {
        game_id: format!("game:{id}"),
        ply: 9,
        opponent: "opponent".into(),
        player_color: Color::White,
        mistake_class: MoveClass::Blunder,
        time_control: Some(PuzzleTimeControl {
            raw: format!("{}+{}", initial_ms / 1000, increment_ms / 1000),
            initial_ms,
            increment_ms,
            speed: Some(speed),
        }),
    });
    puzzle
}

#[test]
fn selection_ranks_slow_games_first_and_filters_each_speed() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    store
        .import_puzzles(&[
            game_puzzle("bullet", 1100, Speed::Bullet, 60_000, 1_000),
            game_puzzle("blitz", 1200, Speed::Blitz, 180_000, 2_000),
            game_puzzle("rapid", 1500, Speed::Rapid, 600_000, 5_000),
            game_puzzle("classical", 1000, Speed::Classical, 7_200_000, 30_000),
        ])
        .unwrap();
    let ids = |filter| {
        store
            .list(&PuzzleQuery {
                source: Some(PuzzleSource::Game),
                speed_filter: filter,
                limit: 20,
                ..PuzzleQuery::default()
            })
            .unwrap()
            .into_iter()
            .map(|puzzle| puzzle.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(PuzzleSpeedFilter::Any),
        ["classical", "rapid", "blitz", "bullet"]
    );
    assert_eq!(
        ids(PuzzleSpeedFilter::RapidClassical),
        ["classical", "rapid"]
    );
    assert_eq!(ids(PuzzleSpeedFilter::Blitz), ["blitz"]);
    assert_eq!(ids(PuzzleSpeedFilter::Bullet), ["bullet"]);
}

#[test]
fn spaced_repetition_surfaces_slow_mistakes_sooner_and_bullet_later() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    store
        .import_puzzles(&[
            game_puzzle("rapid-review", 1500, Speed::Rapid, 600_000, 5_000),
            game_puzzle("bullet-review", 1100, Speed::Bullet, 60_000, 1_000),
        ])
        .unwrap();
    assert_eq!(
        store
            .record_attempt("rapid-review", false, 1_000, "mistakes")
            .unwrap()
            .due_at,
        Some(1_000 + DAY)
    );
    assert_eq!(
        store
            .record_attempt("rapid-review", false, 2_000, "mistakes")
            .unwrap()
            .due_at,
        Some(2_000 + DAY)
    );
    assert_eq!(
        store
            .record_attempt("rapid-review", true, 3_000, "mistakes")
            .unwrap()
            .due_at,
        Some(3_000 + 10 * DAY)
    );
    assert_eq!(
        store
            .record_attempt("bullet-review", false, 1_000, "mistakes")
            .unwrap()
            .due_at,
        Some(1_000 + 2 * DAY)
    );
}
