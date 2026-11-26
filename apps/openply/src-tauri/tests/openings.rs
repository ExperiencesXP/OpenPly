use openply_app::openings::recompute_openings;
use openply_core::archive::Archive;
use openply_core::{AccuracyMethod, Color, Game, GameId, GameResult, LinkedAccount, Opening, Platform};

const PGN: &str = "[Event \"Archive shape\"]\n[White \"ExperiencePoint\"]\n[Black \"Opponent\"]\n[Result \"1-0\"]\n[ECO \"B01\"]\n\n1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 1-0";

fn legacy_game(index: usize) -> Game {
    let mut game = openply_import::pgn::parse_pgn(PGN, Some(Platform::ChessCom), 1_800_000_000_000)
        .into_iter()
        .next()
        .unwrap()
        .unwrap();
    game.id = GameId(format!("chesscom:legacy-{index}"));
    game.external_id = Some(format!("legacy-{index}"));
    game.alternate_ids.clear();
    game.started_at = Some(1_800_000_000_000 + index as i64 * 86_400_000);
    game.result = if index % 3 == 0 {
        GameResult::WhiteWins
    } else if index % 3 == 1 {
        GameResult::BlackWins
    } else {
        GameResult::Draw
    };
    game.user_color = Some(Color::White);
    // This is the owner's real v2 archive shape: an empty string, not NULL, with only a platform ECO.
    game.opening = Some(Opening::new(Some("B01".into()), String::new(), None));
    game
}

#[test]
fn recomputes_legacy_empty_names_before_insights() {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "ExperiencePoint".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();
    for index in 0..30 {
        archive.upsert_game(&legacy_game(index)).unwrap();
    }
    assert!(archive
        .list_games(&Default::default())
        .unwrap()
        .iter()
        .all(|game| game.opening.as_ref().is_some_and(|opening| opening.name.is_empty())));

    assert_eq!(recompute_openings(&archive).unwrap(), 30);
    assert_eq!(recompute_openings(&archive).unwrap(), 0, "book-versioned recomputation is lazy");

    let summaries = archive.list_games(&Default::default()).unwrap();
    assert!(summaries.iter().all(|summary| {
        summary.opening.as_ref().is_some_and(|opening| {
            opening.name == "Sicilian Defense: Najdorf Variation"
                && opening.family == "Sicilian Defense"
                && opening.variation.as_deref() == Some("Najdorf Variation")
                && opening.book_plies == Some(10)
        })
    }));
    let full = archive.get_game(&GameId("chesscom:legacy-0".into())).unwrap().unwrap();
    assert_eq!(
        full.opening.unwrap().book_version.as_deref(),
        Some(openply_analysis::book::OPENING_BOOK_VERSION)
    );

    let report = openply_insights::insights(&archive, &Default::default(), AccuracyMethod::Lichess, 0).unwrap();
    assert_eq!(report.games_considered, 30);
    let row = report.trends.openings.iter().find(|row| row.name == "Sicilian Defense").unwrap();
    assert_eq!(row.games, 30);
    assert_eq!(row.game_ids.len(), 30);
    assert_eq!(row.wins + row.draws + row.losses, 30);
}
