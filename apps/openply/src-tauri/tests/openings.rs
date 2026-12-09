use openply_app::openings::{archive_opening_explorer, recompute_openings};
use openply_core::archive::Archive;
use openply_core::{
    AccuracyMethod, Color, Game, GameId, GameResult, LinkedAccount, Opening, Platform,
};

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
    game.result = if index.is_multiple_of(3) {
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
    assert!(
        archive
            .list_games(&Default::default())
            .unwrap()
            .iter()
            .all(|game| game
                .opening
                .as_ref()
                .is_some_and(|opening| opening.name.is_empty()))
    );

    assert_eq!(recompute_openings(&archive).unwrap(), 30);
    assert_eq!(
        recompute_openings(&archive).unwrap(),
        0,
        "book-versioned recomputation is lazy"
    );

    let summaries = archive.list_games(&Default::default()).unwrap();
    assert!(summaries.iter().all(|summary| {
        summary.opening.as_ref().is_some_and(|opening| {
            opening.name == "Sicilian Defense: Najdorf Variation"
                && opening.family == "Sicilian Defense"
                && opening.variation.as_deref() == Some("Najdorf Variation")
                && opening.book_plies == Some(10)
        })
    }));
    let full = archive
        .get_game(&GameId("chesscom:legacy-0".into()))
        .unwrap()
        .unwrap();
    assert_eq!(
        full.opening.unwrap().book_version.as_deref(),
        Some(openply_analysis::book::OPENING_BOOK_VERSION)
    );

    let report =
        openply_insights::insights(&archive, &Default::default(), AccuracyMethod::Lichess, 0)
            .unwrap();
    assert_eq!(report.games_considered, 30);
    let row = report
        .trends
        .openings
        .iter()
        .find(|row| row.name == "Sicilian Defense")
        .unwrap();
    assert_eq!(row.games, 30);
    assert_eq!(row.game_ids.len(), 30);
    assert_eq!(row.wins + row.draws + row.losses, 30);
}

#[test]
fn archive_explorer_groups_transpositions_by_position_and_owner_result() {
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
    let add = |id: &str, black_owner: bool, result: &str, moves: &str, started_at: i64| {
        let (white, black) = if black_owner {
            ("Opponent", "ExperiencePoint")
        } else {
            ("ExperiencePoint", "Opponent")
        };
        let pgn = format!(
            "[Event \"Explorer\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n[Result \"{result}\"]\n\n{moves} {result}"
        );
        let mut game = openply_import::pgn::parse_pgn(&pgn, Some(Platform::ChessCom), started_at)
            .into_iter()
            .next()
            .unwrap()
            .unwrap();
        game.id = GameId(id.into());
        game.external_id = Some(id.into());
        game.alternate_ids.clear();
        game.started_at = Some(started_at);
        archive.upsert_game(&game).unwrap();
    };
    add(
        "direct",
        false,
        "1-0",
        "1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6",
        1_000,
    );
    add(
        "transposed",
        true,
        "1-0",
        "1. Nf3 d6 2. e4 c5 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6",
        2_000,
    );
    add(
        "sideline",
        false,
        "1/2-1/2",
        "1. e4 c5 2. Nf3 d6 3. a3",
        3_000,
    );
    add("elsewhere", false, "0-1", "1. d4 d5 2. c4 e6", 4_000);

    let fen = "rnbqkbnr/pp2pppp/3p4/2p5/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 0 3";
    let explorer = archive_opening_explorer(&archive, fen).unwrap();
    assert_eq!(explorer.opening.unwrap().family, "Sicilian Defense");
    assert!(explorer.book_moves.iter().any(|mv| mv.uci == "d2d4"));
    assert_eq!(explorer.own_games.len(), 3);
    assert_eq!(explorer.moves.len(), 2);

    let d4 = explorer.moves.iter().find(|mv| mv.uci == "d2d4").unwrap();
    assert_eq!(d4.san, "d4");
    assert_eq!((d4.games, d4.wins, d4.draws, d4.losses), (2, 1, 0, 1));
    assert_eq!(d4.score, 0.5);
    assert_eq!(d4.last_played, Some(2_000));
    assert_eq!(d4.game_ids, vec!["transposed", "direct"]);
    let transposed = explorer
        .own_games
        .iter()
        .find(|game| game.id == "transposed")
        .unwrap();
    assert_eq!(transposed.ply, 4);
    assert_eq!(transposed.color, Color::Black);

    let a3 = explorer.moves.iter().find(|mv| mv.uci == "a2a3").unwrap();
    assert_eq!((a3.games, a3.draws, a3.score), (1, 1, 0.5));
    assert_eq!(a3.game_ids, vec!["sideline"]);
}

#[test]
fn archive_explorer_does_not_merge_legal_en_passant_with_no_capture() {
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
    let add = |id: &str, pgn: &str| {
        let mut game = openply_import::pgn::parse_pgn(pgn, Some(Platform::ChessCom), 1_000)
            .into_iter()
            .next()
            .unwrap()
            .unwrap();
        game.id = GameId(id.into());
        game.external_id = Some(id.into());
        game.alternate_ids.clear();
        archive.upsert_game(&game).unwrap();
    };
    add(
        "legal-en-passant",
        "[White \"ExperiencePoint\"]\n[Black \"Opponent\"]\n[Result \"1-0\"]\n\n1. e4 a6 2. e5 d5 3. Nf3 c6 1-0",
    );
    add(
        "no-en-passant",
        "[White \"ExperiencePoint\"]\n[Black \"Opponent\"]\n[Result \"1-0\"]\n[SetUp \"1\"]\n[FEN \"rnbqkbnr/1pp1pppp/p7/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq - 0 3\"]\n\n3. Nc3 c6 1-0",
    );

    // White can play exd6 here. That legal en-passant option changes the available moves, so this
    // position must remain distinct from the otherwise identical board with no en-passant target.
    let target = "rnbqkbnr/1pp1pppp/p7/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 3";
    let explorer = archive_opening_explorer(&archive, target).unwrap();
    assert_eq!(explorer.own_games.len(), 1);
    assert_eq!(explorer.own_games[0].id, "legal-en-passant");
    assert_eq!(explorer.moves.len(), 1);
    assert_eq!(explorer.moves[0].uci, "g1f3");
}

#[test]
fn archive_explorer_merges_uncapturable_en_passant_fields() {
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
    let pgn = "[White \"ExperiencePoint\"]\n[Black \"Opponent\"]\n[Result \"1-0\"]\n\n1. e4 c5 1-0";
    let mut game = openply_import::pgn::parse_pgn(pgn, Some(Platform::ChessCom), 1_000)
        .into_iter()
        .next()
        .unwrap()
        .unwrap();
    game.id = GameId("after-e4".into());
    game.external_id = Some("after-e4".into());
    game.alternate_ids.clear();
    archive.upsert_game(&game).unwrap();

    // No black pawn can capture on e3 after 1.e4. As with standard EPD/FEN normalisation, the
    // non-capturable target is discarded and therefore identifies the same archive position as '-'.
    let target = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
    let explorer = archive_opening_explorer(&archive, target).unwrap();
    assert_eq!(
        explorer.fen,
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
    );
    assert_eq!(explorer.own_games.len(), 1);
    assert_eq!(explorer.own_games[0].id, "after-e4");
    assert_eq!(explorer.moves.len(), 1);
    assert_eq!(explorer.moves[0].uci, "c7c5");
}
