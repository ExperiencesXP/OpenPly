//! Writes an archive with the code of tag `v0.2.0`, for the upgrade test.
//!
//! This file is not part of the workspace: `make-archive.sh` copies it into a checkout of the tag
//! and builds it there, so that 0.2.0 itself creates every table and row. Players, games, notes and
//! keys are invented. Evaluations come from a small material search below, not from an engine.
//!
//! Usage: `make-archive <new openply.sqlite> <games> <extra puzzles>`

use std::path::Path;

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_app::openings::recompute_openings;
use openply_app::settings::Settings;
use openply_core::archive::{
    AccountSyncCheckpoint, AnalysisStudy, Archive, DecisionEntry, ImportMode, OwnerSide,
    ReviewBookmark, ReviewProgress, ReviewStatus, StudyMove, StudySourceGame, StudyTree,
};
use openply_core::{
    AccuracyMethod, AnalysisStatus, Backend, Color, EngineProfile, Game, GameAnalysis, GameEvals,
    GradingContext, Line, LinkedAccount, Platform, PositionEval, Score,
};
use openply_import::pgn::parse_pgn;
use openply_practice::lessons::lessons;
use openply_practice::repertoire::{ReviewSchedule, mine_repertoire, repertoire_from_pgn};
use openply_practice::store::PracticeStore;
use openply_practice::tablebase::{TablebaseMove, TablebaseResponse};
use openply_puzzles::generate::generate_from_analysis;
use openply_puzzles::model::{PuzzleQuery, PuzzleSource};
use openply_puzzles::store::PuzzleStore;
use openply_puzzles::woodpecker::{WoodpeckerOptions, WoodpeckerProgress};
use serde_json::json;
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Move, Position, Role};

/// 2026-06-01 12:00 UTC. Everything is dated from here, so two runs agree.
const NOW: i64 = 1_780_315_200_000;
const DAY: i64 = 86_400_000;
const OWNER: &str = "Inkwell_Rook";
const RIVALS: [&str; 6] = [
    "TeapotGambit",
    "quiet_bishop_77",
    "Marzipan-Knight",
    "zugzwang_otter",
    "LanternPawn",
    "velvet_endgame",
];
const OPENINGS: [&str; 6] = [
    "e4 e5 Nf3 Nc6 Bb5 a6",
    "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6",
    "d4 d5 c4 e6 Nc3 Nf6",
    "e4 e6 d4 d5 Nc3 Bb4",
    "d4 Nf6 c4 g6 Nc3 Bg7 e4 d6",
    "e4 e5 Nf3 Nc6 Bc4 Bc5",
];
/// A position "read from a screenshot": the study that holds it is local only.
const SCREENSHOT_FEN: &str = "4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1";

/// SplitMix64: small, seeded and the same on every platform.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }
}

fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 100,
        Role::Knight => 310,
        Role::Bishop => 320,
        Role::Rook => 500,
        Role::Queen => 920,
        Role::King => 0,
    }
}

/// Material and a little centralisation, for the side to move.
fn evaluate(position: &Chess) -> i32 {
    let mut score = 0;
    for (square, piece) in position.board().clone() {
        let (file, rank) = (square.file() as i32, square.rank() as i32);
        let central = 6 - (2 * file - 7).abs().max((2 * rank - 7).abs());
        let worth = value(piece.role) + 4 * central;
        score += if piece.color == position.turn() {
            worth
        } else {
            -worth
        };
    }
    score
}

/// The side to move takes the best capture there is, or stands still.
fn quiet(position: &Chess, mut alpha: i32, beta: i32, depth: u8) -> i32 {
    let still = evaluate(position);
    if still >= beta || depth == 0 {
        return still;
    }
    alpha = alpha.max(still);
    for capture in position.capture_moves() {
        let mut next = position.clone();
        next.play_unchecked(capture);
        alpha = alpha.max(-quiet(&next, -beta, -alpha, depth - 1));
        if alpha >= beta {
            break;
        }
    }
    alpha
}

/// Every legal move, best first, with its score and the best reply.
fn search(position: &Chess) -> Vec<(Move, Score, Vec<String>)> {
    let uci = |mv: Move| mv.to_uci(CastlingMode::Standard).to_string();
    let mut found = Vec::new();
    for mv in position.legal_moves() {
        let mut next = position.clone();
        next.play_unchecked(mv);
        if next.is_checkmate() {
            found.push((mv, i32::MAX, Score::Mate(1), vec![uci(mv)]));
            continue;
        }
        let mut worst = i32::MAX;
        let mut reply = None;
        for answer in next.legal_moves() {
            let mut after = next.clone();
            after.play_unchecked(answer);
            let score = if after.is_checkmate() {
                -30_000
            } else {
                quiet(&after, -32_000, worst.min(32_000), 3)
            };
            if score < worst {
                worst = score;
                reply = Some(answer);
            }
        }
        // No answer and no mate is a stalemate.
        let (rank, score) = match reply {
            None => (0, Score::Cp(0)),
            Some(_) if worst == -30_000 => (worst, Score::Mate(-1)),
            Some(_) => (worst, Score::Cp(worst)),
        };
        let pv = std::iter::once(uci(mv)).chain(reply.map(uci)).collect();
        found.push((mv, rank, score, pv));
    }
    // A stable order for equal scores keeps the output the same from run to run.
    found.sort_by_key(|(_, rank, _, pv)| (std::cmp::Reverse(*rank), pv.clone()));
    found
        .into_iter()
        .map(|(mv, _, score, pv)| (mv, score, pv))
        .collect()
}

fn position_eval(position: &Chess, found: &[(Move, Score, Vec<String>)]) -> PositionEval {
    PositionEval {
        fen: Fen::from_position(position, EnPassantMode::Legal).to_string(),
        depth: if found.is_empty() { 0 } else { 18 },
        lines: found
            .iter()
            .take(3)
            .map(|(_, score, pv)| Line {
                uci: pv[0].clone(),
                score: *score,
                pv: pv.clone(),
                depth: 18,
                nodes: Some(120_000),
            })
            .collect(),
        source: None,
    }
}

fn profile() -> EngineProfile {
    EngineProfile {
        id: "stockfish".into(),
        version: "18".into(),
        weights_hash: "invented".into(),
        backend: Backend::Desktop,
        threads: 2,
        hash_mb: 256,
        skill_limit: None,
        ep_curve_version: "1".into(),
        protocol_version: 1,
    }
}

/// One invented game with the evaluations of all its positions, as an import would build it.
fn invent(index: usize) -> (Game, GameEvals) {
    let mut random = Random(0x0020_0000 + index as u64);
    let owner_white = random.below(2) == 0;
    let rival = RIVALS[random.below(RIVALS.len())];
    let limit = 30 + random.below(70);
    let mut position = Chess::default();
    let mut positions = Vec::new();
    let mut movetext = String::new();
    let mut clocks = [600_u64, 600];
    let mut opening = OPENINGS[random.below(OPENINGS.len())].split(' ');
    let mut result = "1/2-1/2";
    for ply in 0..limit {
        let found = search(&position);
        positions.push(position_eval(&position, &found));
        if found.is_empty() {
            break;
        }
        let mv = match opening.next() {
            Some(san) => san
                .parse::<SanPlus>()
                .unwrap()
                .san
                .to_move(&position)
                .unwrap(),
            None => {
                let pick = match random.below(20) {
                    0..=11 => 0,
                    12..=17 => random.below(4),
                    _ => random.below(found.len()),
                };
                found[pick.min(found.len() - 1)].0
            }
        };
        let side = ply % 2;
        clocks[side] = clocks[side]
            .saturating_sub(1 + random.below(14) as u64)
            .max(1);
        if side == 0 {
            movetext.push_str(&format!("{}. ", ply / 2 + 1));
        }
        let san = SanPlus::from_move_and_play_unchecked(&mut position, mv);
        movetext.push_str(&format!(
            "{san} {{ [%clk 0:{:02}:{:02}] }} ",
            clocks[side] / 60,
            clocks[side] % 60
        ));
    }
    if position.is_checkmate() {
        result = if position.turn().is_white() {
            "0-1"
        } else {
            "1-0"
        };
    } else {
        let score = evaluate(&position) * if position.turn().is_white() { 1 } else { -1 };
        if score.abs() > 250 {
            result = if score > 0 { "1-0" } else { "0-1" };
        }
    }
    // A game that ended on the board already has the evaluation of its last position.
    if positions.len() == movetext.matches('{').count() {
        positions.push(position_eval(&position, &search(&position)));
    }
    let started = NOW - (index as i64 + 1) * DAY / 3;
    let date = time_of(started);
    let chesscom = index % 3 != 0;
    let (white, black) = if owner_white {
        (OWNER, rival)
    } else {
        (rival, OWNER)
    };
    let site = if chesscom {
        format!(
            "[Site \"Chess.com\"]\n[Link \"https://www.chess.com/game/live/{}\"]",
            900_000_000_000 + index as u64
        )
    } else {
        format!("[Site \"https://lichess.org/{}\"]", lichess_id(index))
    };
    let pgn = format!(
        "[Event \"Invented game {index}\"]\n{site}\n[UTCDate \"{}\"]\n[UTCTime \"{}\"]\n\
         [White \"{white}\"]\n[Black \"{black}\"]\n[Result \"{result}\"]\n\
         [WhiteElo \"{}\"]\n[BlackElo \"{}\"]\n[TimeControl \"600\"]\n\n{movetext}{result}\n",
        date.0,
        date.1,
        1350 + random.below(300),
        1350 + random.below(300),
    );
    let mut game = parse_pgn(&pgn, None, NOW)
        .remove(0)
        .expect("an invented game parses");
    game.user_color = Some(if owner_white {
        Color::White
    } else {
        Color::Black
    });
    assert_eq!(game.moves.len() + 1, positions.len(), "{pgn}");
    let evals = GameEvals {
        game_id: game.id.clone(),
        profile: profile(),
        positions,
    };
    (game, evals)
}

fn lichess_id(mut index: usize) -> String {
    let mut id = String::from("Inv");
    for _ in 0..5 {
        id.push(char::from(b'a' + (index % 26) as u8));
        index /= 26;
    }
    id
}

/// PGN date and time of a Unix timestamp (days to civil, after Hinnant).
fn time_of(ms: i64) -> (String, String) {
    let seconds = ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let of_day = seconds.rem_euclid(86_400);
    (
        format!("{year:04}.{month:02}.{:02}", doy - (153 * mp + 2) / 5 + 1),
        format!(
            "{:02}:{:02}:{:02}",
            of_day / 3600,
            of_day % 3600 / 60,
            of_day % 60
        ),
    )
}

fn grade(game: &Game, evals: &GameEvals) -> GameAnalysis {
    let context = GradingContext {
        white_rating: game.white.rating,
        black_rating: game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    };
    grade_game(game, evals, &context, &GradeOptions::default(), NOW)
        .expect("an invented game grades")
}

fn games_with_evals(count: usize) -> Vec<(Game, GameEvals)> {
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                scope.spawn(move || {
                    (worker..count)
                        .step_by(workers)
                        .map(|index| (index, invent(index)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut all: Vec<_> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        all.sort_by_key(|(index, _)| *index);
        all.into_iter().map(|(_, pair)| pair).collect()
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, games, puzzles] = args.as_slice() else {
        panic!("usage: make-archive <new openply.sqlite> <games> <extra puzzles>");
    };
    let path = Path::new(path);
    let games: usize = games.parse().expect("a number of games");
    let puzzles: usize = puzzles.parse().expect("a number of puzzles");
    assert!(!path.exists(), "{} already exists", path.display());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();

    // What a first start creates.
    let archive = Archive::open(path).unwrap();
    let store = PuzzleStore::open(path).unwrap();
    store.ensure_starter().unwrap();
    let practice = PracticeStore::open(path).unwrap();
    if games > 0 {
        assert!(games >= 12, "fewer than 12 games cannot fill every table");
        fill(&archive, &store, &practice, games);
    }
    add_puzzles(&store, puzzles);
    let version = archive.schema_version().unwrap();
    println!(
        "{}: schema {version}, {RULES_VERSION}, {games} games",
        path.display()
    );
}

fn fill(archive: &Archive, store: &PuzzleStore, practice: &PracticeStore, count: usize) {
    for (platform, name, owner) in [
        (Platform::ChessCom, OWNER, true),
        (Platform::Lichess, OWNER, true),
        (Platform::Lichess, RIVALS[0], false),
    ] {
        let account = LinkedAccount {
            platform,
            username: name.into(),
            synced_until: Some(NOW - DAY),
            last_sync_at: Some(NOW - DAY),
            enabled: true,
            is_owner: owner,
        };
        archive.upsert_account(&account).unwrap();
        if owner {
            let checkpoint = AccountSyncCheckpoint {
                through_ms: NOW - DAY,
                pending_game_ids: ["InvPend1".to_string()].into(),
            };
            archive
                .save_account_sync(&account, true, None, &checkpoint)
                .unwrap();
        }
    }

    let mut kept = Vec::new();
    for (index, (game, mut evals)) in games_with_evals(count).into_iter().enumerate() {
        archive.import_game(&game, ImportMode::Automatic).unwrap();
        // Every twelfth game still waits for its analysis.
        if index % 12 == 11 {
            continue;
        }
        if index % 12 == 9 {
            // Stopped after the first pass, so the analysis is only partial.
            for line in evals.positions.iter_mut().flat_map(|eval| {
                eval.depth = eval.depth.min(12);
                eval.lines.iter_mut()
            }) {
                line.depth = 12;
            }
        }
        let analysis = grade(&game, &evals);
        assert_eq!(analysis.status == AnalysisStatus::Partial, index % 12 == 9);
        if index % 12 == 10 {
            // Graded, but its evaluations are gone: it cannot be regraded.
            archive.put_analysis(&analysis).unwrap();
        } else {
            archive.put_evals_and_analysis(&evals, &analysis).unwrap();
        }
        store
            .import_puzzles(&generate_from_analysis(
                &game,
                &analysis,
                Some(&evals),
                false,
            ))
            .unwrap();
        if index % 5 == 0 {
            archive
                .set_tags(
                    &game.id,
                    &["study later".into(), format!("batch {}", index % 7)],
                )
                .unwrap();
        }
        archive.set_favourite(&game.id, index % 4 == 0).unwrap();
        if index % 6 == 0 {
            notes_for(archive, &game, &analysis, index);
        }
        if kept.len() < 12 {
            kept.push(game);
        }
    }
    library_edits(archive, &kept);
    // Every start does this.
    recompute_openings(archive).unwrap();
    settings(archive, &kept);
    training(store, practice, &kept);
}

fn notes_for(archive: &Archive, game: &Game, analysis: &GameAnalysis, index: usize) {
    let ply = &analysis.plies[8];
    let entry = DecisionEntry {
        id: format!("decision-{index}"),
        game_id: game.id.0.clone(),
        ply: 9,
        fen: game.moves[7].fen_after.clone(),
        color: "w".into(),
        user_eval: "slightly_better".into(),
        candidate_uci: ply.uci.clone(),
        candidate_san: ply.san.clone(),
        confidence: 3,
        reasoning: "I liked the centre — “más espacio”.".into(),
        tags: vec!["centre".into()],
        revealed_at: Some(NOW),
        engine_best_uci: ply.best_uci.clone(),
        engine_best_san: None,
        engine_eval_cp: Some(35),
        engine_eval_label: Some("+0.35".into()),
        played_uci: Some(ply.uci.clone()),
        played_san: Some(ply.san.clone()),
        played_class: Some("good".into()),
        coach_summary: Some("A calm move.".into()),
        matched_best: Some(false),
        eval_accurate: Some(true),
        missed_defense: false,
        created_at: NOW,
        updated_at: NOW,
    };
    archive.save_decision_entry(&entry, NOW).unwrap();
    let progress = ReviewProgress {
        game_id: game.id.0.clone(),
        status: if index % 12 == 0 {
            ReviewStatus::Reviewed
        } else {
            ReviewStatus::InReview
        },
        key_moments_total: 5,
        examined_plies: vec![9, 14],
        examined_variations: vec!["9:best".into()],
        examined_explanations: vec![9],
        last_ply: Some(14),
        updated_at: NOW,
    };
    archive.save_review_progress(&progress, NOW).unwrap();
}

fn library_edits(archive: &Archive, kept: &[Game]) {
    let bookmarks: Vec<ReviewBookmark> = kept[..3]
        .iter()
        .map(|game| ReviewBookmark {
            game_id: game.id.0.clone(),
            ply: 10,
            position: game.moves[9].fen_after.clone(),
            game: format!("{} – {}", game.white.name, game.black.name),
            note: "Où est le roi? Look again.\nSecond line.".into(),
            branches: Some(json!([{ "uci": game.moves[10].uci, "children": [] }])),
        })
        .collect();
    archive.replace_review_bookmarks(&bookmarks, NOW).unwrap();

    archive
        .set_game_owner_override(&kept[1].id, Some(OwnerSide::Both))
        .unwrap();
    archive.delete_games(&[kept[2].id.clone()]).unwrap();

    // An edited game keeps its original PGN and the evaluations of the moves that did not change.
    let before = archive.get_game(&kept[3].id).unwrap().unwrap();
    let last = before.moves.last().unwrap().san.clone();
    let cut = before.pgn.rfind(&last).unwrap();
    let edited = format!(
        "{} *\n",
        before.pgn[..cut]
            .trim_end()
            .trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
    );
    let edited = parse_pgn(&edited, None, NOW).remove(0).unwrap();
    assert_eq!(edited.moves.len() + 1, before.moves.len());
    let outcome = archive
        .save_game_pgn_with_outcome(&before, &edited)
        .unwrap();
    assert!(
        outcome.invalidated && outcome.retained_positions > 0,
        "{outcome:?}"
    );

    let study =
        |id: &str, name: &str, fen: &str, uci: &str, local_only, source_game| AnalysisStudy {
            id: id.into(),
            name: name.into(),
            source_game,
            local_only,
            tree: StudyTree {
                fen: fen.into(),
                comment: "Try this again".into(),
                moves: vec![StudyMove {
                    parent: 0,
                    uci: uci.into(),
                    comment: "!".into(),
                }],
                selected: 1,
            },
        };
    let source = StudySourceGame {
        game_id: kept[4].id.0.clone(),
        ply: Some(4),
    };
    for study in [
        study(
            "study-1",
            "Openings to try",
            openply_core::START_FEN,
            "e2e4",
            false,
            Some(source),
        ),
        study(
            "study-2",
            "From a screenshot",
            SCREENSHOT_FEN,
            "d2d5",
            true,
            None,
        ),
    ] {
        archive.save_analysis_study(&study, NOW).unwrap();
    }

    // A practice game played from the screenshot position, which 0.2.0 could not mark.
    let pgn = format!(
        "[Event \"Practice\"]\n[White \"You\"]\n[Black \"Computer\"]\n[Result \"1-0\"]\n\
         [SetUp \"1\"]\n[FEN \"{SCREENSHOT_FEN}\"]\n\n1. Rxd5 Ke7 1-0\n"
    );
    let mut game = parse_pgn(&pgn, Some(Platform::Practice), NOW)
        .remove(0)
        .unwrap();
    game.platform = Platform::Practice;
    game.user_color = Some(Color::White);
    game.tags = vec!["practice".into()];
    archive.upsert_game(&game).unwrap();
}

/// Everything the user can set, away from its default wherever that is possible.
fn settings(archive: &Archive, kept: &[Game]) {
    let mut settings = serde_json::to_value(Settings::default()).unwrap();
    for (key, value) in [
        ("analysis_depth", json!("maximum")),
        ("coach_addressing", json!("names")),
        ("coach_avatar", json!(false)),
        ("voice", json!(true)),
        ("accuracy_method", json!(AccuracyMethod::ChessComStyle)),
        ("turning_point_layer", json!(true)),
        ("class_labels", json!({ "brilliant": "Fireworks" })),
        ("engine_threads", json!(2)),
        ("boundary_margin_pct", json!(2.5)),
        ("cloud_evals", json!(true)),
        ("coach_ai_provider", json!("ollama")),
        ("coach_ai_ollama_model", json!("invented-model:1b")),
        ("coach_ai_ollama_pinned", json!(["invented-model:1b"])),
        ("update_channel", json!("prerelease")),
    ] {
        assert!(settings.get(key).is_some(), "0.2.0 has no setting {key}");
        settings[key] = value;
    }
    serde_json::from_value::<Settings>(settings)
        .unwrap()
        .save(archive)
        .unwrap();
    archive
        .save_library_collection("Losses to study", Some(&json!({ "owner_result": "loss" })))
        .unwrap();
    archive
        .set_setting(
            "analysis.queue_resume",
            &json!({ "paused": true, "jobs": [{ "id": kept[5].id.0, "target": "deep", "progressive": true }] }),
        )
        .unwrap();
    archive
        .put_cached_position(openply_core::START_FEN, &json!({ "depth": 40, "cp": 22 }))
        .unwrap();
}

fn training(store: &PuzzleStore, practice: &PracticeStore, kept: &[Game]) {
    let list = |source| {
        store
            .list(&PuzzleQuery {
                source: Some(source),
                limit: 40,
                ..PuzzleQuery::default()
            })
            .unwrap()
    };
    for source in [PuzzleSource::Game, PuzzleSource::LichessStarter] {
        for (index, puzzle) in list(source).iter().take(15).enumerate() {
            let at = NOW - (15 - index as i64) * 60_000;
            store
                .record_attempt(&puzzle.id, index % 3 != 0, at, "rated")
                .unwrap();
        }
    }
    let options = WoodpeckerOptions {
        source: PuzzleSource::Lichess,
        size: 25,
        min_rating: None,
        max_rating: None,
        themes: Vec::new(),
    };
    let set = store.create_woodpecker(&options, &[], NOW).unwrap();
    // One finished cycle, and a second one stopped in the middle.
    for (cycle, slots) in [(1, 25), (2, 4)] {
        for slot in 0..slots {
            let progress = WoodpeckerProgress {
                set_id: set.id,
                cycle,
                slot,
                elapsed_ms: 4_000 + i64::from(slot),
                step: 0,
                solved: Some(slot % 4 != 0),
            };
            store
                .save_woodpecker(&progress, NOW + i64::from(cycle * 100 + slot))
                .unwrap();
        }
    }

    for (index, lesson) in lessons().iter().take(4).enumerate() {
        practice
            .record_lesson(lesson.id.as_ref(), index != 1, 12, NOW)
            .unwrap();
    }
    let mined = mine_repertoire("My games", Color::White, kept, 12);
    let written = repertoire_from_pgn(
        "Prepared lines",
        Color::Black,
        "[Event \"Line\"]\n[Result \"*\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 *\n",
        12,
    )
    .unwrap();
    for repertoire in [&mined, &written] {
        practice.put_repertoire(repertoire).unwrap();
        for (index, position) in repertoire.positions.iter().take(6).enumerate() {
            let schedule = ReviewSchedule::new(NOW).review(index % 2 == 0, NOW);
            practice
                .save_review(
                    &repertoire.id,
                    &position.fen,
                    &position.moves[0].uci,
                    &schedule,
                )
                .unwrap();
        }
    }
    practice.set_tablebase_enabled(true).unwrap();
    let answer = TablebaseResponse {
        category: "win".into(),
        dtm: Some(17),
        dtz: Some(1),
        checkmate: false,
        stalemate: false,
        insufficient_material: false,
        moves: vec![TablebaseMove {
            uci: "e2e4".into(),
            san: "e4".into(),
            category: "loss".into(),
            dtm: Some(-16),
            dtz: Some(-1),
            checkmate: false,
            zeroing: true,
            stalemate: false,
            insufficient_material: false,
        }],
    };
    practice
        .cache_tablebase("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", &answer, NOW)
        .unwrap();
}

/// Stand-ins for the downloaded Lichess database: the starter puzzles again under invented ids.
fn add_puzzles(store: &PuzzleStore, count: usize) {
    let starter = store
        .list(&PuzzleQuery {
            source: Some(PuzzleSource::LichessStarter),
            limit: 100,
            ..PuzzleQuery::default()
        })
        .unwrap();
    let all: Vec<_> = (0..count)
        .map(|index| {
            let mut puzzle = starter[index % starter.len()].clone();
            puzzle.id = format!("invented-{index}");
            puzzle.source = PuzzleSource::Lichess;
            puzzle.rating = 600 + (index % 2200) as i32;
            puzzle
        })
        .collect();
    for chunk in all.chunks(10_000) {
        store.import_puzzles(chunk).unwrap();
    }
}
