use openply_core::archive::{
    Archive, GameQuery, GameSort, ImportMode, SCHEMA_VERSION, UpsertOutcome,
};
use openply_core::envelope::{export_collection, parse_envelope};
use openply_core::ids::{CanonicalKey, content_game_id, content_ids_for_game};
use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, Backend, Color, DelayKind, EngineProfile, Game,
    GameAnalysis, GameId, GameRatings, GameResult, GradingContext, LinkedAccount, MoveRecord,
    Opening, Platform, Player, START_FEN, SideAccuracy, Source, Speed, SpeedOrigin, TimeControl,
};

fn sample_game(id: &str, white: &str, black: &str, opening: Option<Opening>) -> Game {
    Game {
        id: GameId(id.into()),
        alternate_ids: vec![],
        source: Source::ChessCom,
        platform: Platform::ChessCom,
        external_id: None,
        url: None,
        white: Player {
            name: white.into(),
            rating: Some(1600),
            title: None,
        },
        black: Player {
            name: black.into(),
            rating: Some(1550),
            title: None,
        },
        user_color: None,
        result: GameResult::WhiteWins,
        termination: None,
        time_control: TimeControl {
            raw: "180+2".into(),
            initial_ms: 180_000,
            increment_ms: 2_000,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: vec![],
            daily_seconds_per_move: None,
            speed: Some(Speed::Blitz),
            speed_origin: SpeedOrigin::Platform,
        },
        rated: Some(true),
        started_at: Some(1_714_521_600_000),
        initial_fen: START_FEN.into(),
        moves: vec![
            MoveRecord {
                ply: 1,
                san: "e4".into(),
                uci: "e2e4".into(),
                fen_after: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".into(),
                clock_ms: Some(179_000),
                think_ms: Some(3_000),
            },
            MoveRecord {
                ply: 2,
                san: "e5".into(),
                uci: "e7e5".into(),
                fen_after: "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2".into(),
                clock_ms: Some(178_000),
                think_ms: Some(4_000),
            },
        ],
        opening,
        origin: None,
        pgn: "[Event \"t\"]\n\n1. e4 e5 1-0\n".into(),
        tags: vec!["Alpha".into(), "Übung".into()],
        favourite: false,
        imported_at: 1_714_521_600_000,
        updated_at: 1_714_521_600_000,
    }
}

fn dummy_analysis(game_id: &GameId) -> GameAnalysis {
    let empty = SideAccuracy {
        overall: Some(85.0),
        opening: None,
        middlegame: None,
        endgame: None,
    };
    let accuracy = AccuracyReport {
        method: AccuracyMethod::Lichess,
        white: empty,
        black: empty,
    };
    GameAnalysis {
        game_id: game_id.clone(),
        profile: EngineProfile {
            id: "test-engine".into(),
            version: "1".into(),
            weights_hash: "none".into(),
            backend: Backend::Desktop,
            threads: 1,
            hash_mb: 16,
            skill_limit: None,
            ep_curve_version: "1".into(),
            protocol_version: 1,
        },
        grading: GradingContext {
            white_rating: Some(1600),
            black_rating: Some(1550),
            rules_version: "1".into(),
        },
        status: AnalysisStatus::Complete,
        depth: 12,
        search_ms: None,
        plies: vec![],
        accuracy,
        alt_accuracy: AccuracyReport {
            method: AccuracyMethod::ChessComStyle,
            white: empty,
            black: empty,
        },
        ratings: GameRatings {
            white: Some(1600),
            black: Some(1550),
            method: "test".into(),
        },
        phase_starts: [None, None],
        created_at: 1_714_521_600_000,
    }
}

#[test]
fn set_favourites_and_edit_library_tag_preserve_revisions_order_unicode_and_rollback() {
    let archive = Archive::open_in_memory().unwrap();
    let g1 = sample_game("chesscom:10", "PlayerA", "PlayerB", None);
    let g2 = sample_game("chesscom:11", "PlayerA", "PlayerC", None);
    archive.upsert_game(&g1).unwrap();
    archive.upsert_game(&g2).unwrap();

    let rev = |id: &str| {
        archive
            .list_games_with_revisions(&GameQuery::default())
            .unwrap()
            .into_iter()
            .find(|(s, _)| s.id.as_str() == id)
            .unwrap()
            .1
            .game
    };

    // No-op favourite keeps revision unchanged.
    let r1 = rev("chesscom:10");
    archive
        .set_favourites(std::slice::from_ref(&g1.id), false)
        .unwrap();
    assert_eq!(rev("chesscom:10"), r1);

    // Real favourite change bumps revision and persists in both column and game_json.
    archive
        .set_favourites(&[g1.id.clone(), g2.id.clone()], true)
        .unwrap();
    assert!(rev("chesscom:10") > r1);
    assert!(archive.get_game(&g1.id).unwrap().unwrap().favourite);
    assert!(archive.get_game(&g2.id).unwrap().unwrap().favourite);

    // Missing id rolls back the entire batch.
    assert!(
        archive
            .set_favourites(&[g1.id.clone(), GameId("chesscom:missing".into())], false)
            .is_err()
    );
    assert!(archive.get_game(&g1.id).unwrap().unwrap().favourite);

    // Tags: case-insensitive duplicate is a no-op (no revision bump), unicode preserves order.
    let r1_before_tag = rev("chesscom:10");
    archive
        .edit_library_tag(std::slice::from_ref(&g1.id), "alpha", true)
        .unwrap();
    assert_eq!(rev("chesscom:10"), r1_before_tag);

    archive
        .edit_library_tag(std::slice::from_ref(&g1.id), "Endspiel ♔", true)
        .unwrap();
    assert!(rev("chesscom:10") > r1_before_tag);
    let after_add = archive.get_game(&g1.id).unwrap().unwrap();
    assert_eq!(after_add.tags, vec!["Alpha", "Übung", "Endspiel ♔"]);

    // Verify full Game struct matches an equivalent read-modify-write via set_tags.
    let mut expected = after_add.clone();
    expected.tags = vec!["Übung".into(), "Endspiel ♔".into()];
    archive
        .edit_library_tag(std::slice::from_ref(&g1.id), "ALPHA", false)
        .unwrap();
    let after_remove = archive.get_game(&g1.id).unwrap().unwrap();
    assert_eq!(after_remove, expected);
    assert!(!archive.library_tags().unwrap().iter().any(|t| {
        t.eq_ignore_ascii_case("alpha")
            && archive
                .list_games(&GameQuery {
                    tag: Some("alpha".into()),
                    ..Default::default()
                })
                .unwrap()
                .iter()
                .any(|s| s.id == g1.id)
    }));

    // Missing id rolls back tag edit across earlier rows in the batch.
    assert!(
        archive
            .edit_library_tag(
                &[g1.id.clone(), GameId("chesscom:missing".into())],
                "TempTag",
                true
            )
            .is_err()
    );
    assert_eq!(
        archive.get_game(&g1.id).unwrap().unwrap().tags,
        vec!["Übung", "Endspiel ♔"]
    );
}

#[test]
fn streaming_content_ids_and_dedupe_merge_match_reference() {
    let cases = [
        (
            "  PLAYER\u{00A0}ONE ",
            "Spieler 🐺\tZwei",
            Some(1_714_521_600_000),
            true,
        ),
        ("Ünïcode", "日本語プレイヤー", None, false),
        ("", "   ", Some(0), true),
    ];
    for (idx, (white, black, started_at, with_moves)) in cases.into_iter().enumerate() {
        let mut game = sample_game(&format!("chesscom:u{idx}"), white, black, None);
        game.started_at = started_at;
        if !with_moves {
            game.moves.clear();
        }
        let actual = content_ids_for_game(&game);
        let mut expected = vec![content_game_id(&CanonicalKey {
            white: game.white.name.clone(),
            black: game.black.name.clone(),
            date: String::new(),
            result: game.result.as_pgn().to_string(),
            initial_fen: game.initial_fen.clone(),
            sans: game.moves.iter().map(|m| m.san.clone()).collect(),
        })];
        if started_at == Some(1_714_521_600_000) {
            expected.push(content_game_id(&CanonicalKey {
                white: game.white.name.clone(),
                black: game.black.name.clone(),
                date: "2024.05.01".into(),
                result: game.result.as_pgn().to_string(),
                initial_fen: game.initial_fen.clone(),
                sans: game.moves.iter().map(|m| m.san.clone()).collect(),
            }));
        }
        assert_eq!(actual, expected, "case {idx}");
    }

    // Dedupe merge: identical re-import is Unchanged, metadata-only merge keeps analysis,
    // and filling a missing rating invalidates analysis (matching analysis_inputs_match).
    let archive = Archive::open_in_memory().unwrap();
    let mut base = sample_game("chesscom:500", "PlayerA", "PlayerB", None);
    base.white.rating = None;
    let ins = archive.import_game(&base, ImportMode::Manual).unwrap();
    assert_eq!(ins.outcome, UpsertOutcome::Inserted);
    archive.put_analysis(&dummy_analysis(&base.id)).unwrap();

    // Clean duplicate is a no-op and preserves analysis.
    let dup = archive.import_game(&base, ImportMode::Manual).unwrap();
    assert_eq!(dup.outcome, UpsertOutcome::Duplicate);
    assert!(archive.get_analysis(&base.id, None).unwrap().is_some());

    // Metadata-only merge (adding a new tag) updates game but preserves analysis.
    let mut with_tag = base.clone();
    with_tag.tags.push("Tactics".into());
    let merged_meta = archive.import_game(&with_tag, ImportMode::Manual).unwrap();
    assert_eq!(merged_meta.outcome, UpsertOutcome::Updated);
    assert!(archive.get_analysis(&base.id, None).unwrap().is_some());
    assert!(
        archive
            .get_game(&base.id)
            .unwrap()
            .unwrap()
            .tags
            .iter()
            .any(|t| t == "Tactics")
    );

    // Filling missing white rating changes analysis inputs -> clears stale analysis.
    let mut with_rating = with_tag.clone();
    with_rating.white.rating = Some(1620);
    let merged_rating = archive
        .import_game(&with_rating, ImportMode::Manual)
        .unwrap();
    assert_eq!(merged_rating.outcome, UpsertOutcome::Updated);
    assert!(archive.get_analysis(&base.id, None).unwrap().is_none());
    assert_eq!(
        archive.get_game(&base.id).unwrap().unwrap().white.rating,
        Some(1620)
    );
}

#[test]
fn owner_lower_index_upgrades_v0305_archive_and_is_used_by_query_plan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("owner.sqlite");
    {
        let archive = Archive::open(&path).unwrap();
        archive
            .upsert_account(&LinkedAccount {
                platform: Platform::ChessCom,
                username: "MixedCasePlayer".into(),
                synced_until: None,
                last_sync_at: None,
                enabled: true,
                is_owner: true,
            })
            .unwrap();
        archive
            .import_game(
                &sample_game("chesscom:99", "mixedcaseplayer", "OpponentOne", None),
                ImportMode::Manual,
            )
            .unwrap();
    }

    // Simulate an existing v0.3.0-5 archive (schema version 18, without idx_accounts_owner_lower).
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("DROP INDEX IF EXISTS idx_accounts_owner_lower", [])
            .unwrap();
        let ver: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
    }

    // Reopening creates the derived index cleanly without bumping SCHEMA_VERSION.
    let archive = Archive::open(&path).unwrap();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    let listed = archive
        .list_games(&GameQuery {
            user_color: Some(Color::White),
            sort: Some(GameSort::RatingFirst),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id.as_str(), "chesscom:99");

    drop(archive);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let plan: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT EXISTS (
                SELECT 1 FROM accounts a
                WHERE a.platform = 'chesscom' AND a.is_owner = 1 AND lower(a.username) = 'mixedcaseplayer'
            )",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        plan.iter()
            .any(|step| step.contains("idx_accounts_owner_lower")),
        "expected idx_accounts_owner_lower in plan: {plan:?}"
    );
}

#[test]
fn envelope_export_and_parse_roundtrip_preserves_games_and_empty_collection() {
    let empty_json = export_collection(&[], 1_714_521_600_000).unwrap();
    let empty_parsed = parse_envelope(&empty_json, false).unwrap();
    assert!(empty_parsed.is_empty());

    let mut g1 = sample_game(
        "chesscom:777",
        "Ünïcode",
        "PlayerB",
        Some(Opening::new(
            Some("C20".into()),
            "King's Pawn".into(),
            Some(2),
        )),
    );
    g1.favourite = true;
    g1.user_color = Some(Color::White);
    let exported = export_collection(std::slice::from_ref(&g1), 1_714_521_600_000).unwrap();
    let parsed = parse_envelope(&exported, false).unwrap();
    assert_eq!(parsed.len(), 1);
    let back = parsed[0].as_ref().unwrap();
    assert_eq!(back.id, g1.id);
    assert_eq!(back.white.name, g1.white.name);
    assert_eq!(back.black.name, g1.black.name);
    assert_eq!(back.moves.len(), g1.moves.len());
    assert_eq!(back.moves[0].san, "e4");
    assert_eq!(back.moves[0].clock_ms, Some(179_000));
    assert_eq!(back.user_color, g1.user_color);
    assert_eq!(back.result, g1.result);
    assert_eq!(
        back.opening.as_ref().map(|o| o.name.as_str()),
        Some("King's Pawn")
    );
    assert_eq!(back.pgn, g1.pgn);
}
