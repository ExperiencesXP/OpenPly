use openply_core::{Color, MoveClass, Speed};
use openply_puzzles::model::{
    MissDelay, Puzzle, PuzzleOrigin, PuzzleQuery, PuzzleSource, PuzzleSpeedFilter,
    PuzzleTimeControl,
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
        blunder_cause: None,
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
fn solved_slow_mistakes_return_sooner_and_bullet_ones_later_but_misses_alike() {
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
            .record_attempt(
                "rapid-review",
                false,
                1_000,
                "mistakes",
                true,
                MissDelay::default()
            )
            .unwrap()
            .due_at,
        Some(1_000 + DAY)
    );
    assert_eq!(
        store
            .record_attempt(
                "rapid-review",
                false,
                2_000,
                "mistakes",
                true,
                MissDelay::default()
            )
            .unwrap()
            .due_at,
        Some(2_000 + DAY)
    );
    assert_eq!(
        store
            .record_attempt(
                "rapid-review",
                true,
                3_000,
                "mistakes",
                true,
                MissDelay::default()
            )
            .unwrap()
            .due_at,
        Some(3_000 + 10 * DAY)
    );
    assert_eq!(
        store
            .record_attempt(
                "bullet-review",
                false,
                1_000,
                "mistakes",
                true,
                MissDelay::default()
            )
            .unwrap()
            .due_at,
        Some(1_000 + DAY)
    );
    assert_eq!(
        store
            .record_attempt(
                "bullet-review",
                true,
                2_000,
                "mistakes",
                true,
                MissDelay::default()
            )
            .unwrap()
            .due_at,
        Some(2_000 + 42 * DAY)
    );
}

#[test]
fn every_filter_keeps_the_rank_rating_id_order_across_sources() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    store.ensure_starter().unwrap();
    store
        .import_puzzles(&[
            game_puzzle("bullet", 900, Speed::Bullet, 60_000, 0),
            game_puzzle("rapid", 1600, Speed::Rapid, 600_000, 0),
            game_puzzle("blitz", 1500, Speed::Blitz, 180_000, 0),
        ])
        .unwrap();
    let all = PuzzleQuery {
        limit: 1000,
        ..PuzzleQuery::default()
    };
    let everything = store.list(&all).unwrap();
    assert_eq!(everything.len(), 303);
    let theme = everything[200].themes[0].clone();
    let queries = [
        all.clone(),
        PuzzleQuery {
            min_rating: Some(1200),
            max_rating: Some(1800),
            ..all.clone()
        },
        PuzzleQuery {
            theme: Some(theme),
            min_rating: Some(1000),
            ..all.clone()
        },
        PuzzleQuery {
            theme: Some("no such theme".into()),
            ..all
        },
    ];
    for query in queries {
        // The contract, spelled out without SQL: filter, then sort by rank, rating and id.
        let mut expected: Vec<&Puzzle> = everything
            .iter()
            .filter(|puzzle| {
                query.min_rating.is_none_or(|min| puzzle.rating >= min)
                    && query.max_rating.is_none_or(|max| puzzle.rating <= max)
                    && query
                        .theme
                        .as_ref()
                        .is_none_or(|theme| puzzle.themes.contains(theme))
            })
            .collect();
        expected.sort_by_key(|puzzle| (puzzle.speed_rank(), puzzle.rating, puzzle.id.clone()));
        let listed = store.list(&query).unwrap();
        assert_eq!(listed.iter().collect::<Vec<_>>(), expected, "{query:?}");
        let limited = store
            .list(&PuzzleQuery {
                limit: 5,
                ..query.clone()
            })
            .unwrap();
        assert_eq!(limited, listed[..listed.len().min(5)]);
    }
}
