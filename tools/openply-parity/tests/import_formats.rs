use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use openply_parity::import::import_corpus;
use openply_parity::labels::Labels;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(name: &str) -> Self {
        let root = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!(
            "openply-parity-{name}-{}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("scratch directory");
        Self(path)
    }

    fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.0.join(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn imports_the_real_mixed_labels_and_pgn_file() {
    let scratch = ScratchDir::new("mixed-import");
    let input = scratch.join("input");
    let output = scratch.join("corpus");
    std::fs::create_dir(&input).expect("input directory");
    let raw = include_str!("fixtures/kjsdiweh-labels-as-typed.txt");
    std::fs::write(input.join("owner-notes.txt"), raw).expect("input fixture");

    let summary = import_corpus(&input, &output, false).expect("mixed file imports");
    assert_eq!(summary.rows.len(), 1);
    assert_eq!(summary.rows[0].game, "chesscom-187829337638");
    assert_eq!(summary.rows[0].plies, 61);
    assert_eq!(summary.rows[0].labelled_plies, 61);
    assert_eq!(summary.rows[0].warnings.len(), 1);
    assert!(
        summary.rows[0].warnings[0].contains("black forced")
            && summary.rows[0].warnings[0].contains("summary 0")
            && summary.rows[0].warnings[0].contains("rows 1"),
        "{:?}",
        summary.rows[0]
    );

    let dir = output.join("chesscom-187829337638");
    let game: openply_core::Game =
        serde_json::from_str(&std::fs::read_to_string(dir.join("game.json")).expect("game.json"))
            .expect("game parses");
    assert_eq!(game.external_id.as_deref(), Some("187829337638"));
    assert_eq!(game.white.rating, Some(763));
    assert_eq!(game.black.rating, Some(670));
    assert_eq!(game.moves.len(), 61);
    let labels: Labels = serde_json::from_str(
        &std::fs::read_to_string(dir.join("labels.json")).expect("labels.json"),
    )
    .expect("labels parse");
    assert_eq!(labels.moves.len(), 31);
    assert_eq!(
        labels.moves[7].note.as_deref(),
        Some("if we sacrifice the bishop, simply best")
    );
    assert!(
        std::fs::read_to_string(dir.join("source.pgn"))
            .expect("source.pgn")
            .contains(
                "[Link \"https://www.chess.com/analysis/game/live/187829337638/review?move=60\"]"
            )
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("labels.txt")).expect("labels.txt"),
        raw
    );
}

#[test]
fn matches_adjacent_labels_by_stem_and_never_overwrites_without_force() {
    let scratch = ScratchDir::new("adjacent-import");
    let input = scratch.join("input");
    let output = scratch.join("corpus");
    std::fs::create_dir(&input).expect("input directory");
    let raw = include_str!("fixtures/kjsdiweh-labels-as-typed.txt");
    let pgn_start = raw.find("[Event ").expect("PGN in fixture");
    std::fs::write(input.join("game.pgn"), &raw[pgn_start..]).expect("PGN fixture");
    std::fs::write(input.join("game.txt"), &raw[..pgn_start]).expect("label fixture");

    import_corpus(&input, &output, false).expect("adjacent files import");
    let labels_path = output.join("chesscom-187829337638/labels.json");
    let original = std::fs::read_to_string(&labels_path).expect("labels.json");
    std::fs::write(&labels_path, "do not overwrite").expect("sentinel");
    let skipped = import_corpus(&input, &output, false).expect("non-force import");
    assert!(
        skipped.rows[0]
            .warnings
            .iter()
            .any(|warning| warning.contains("kept existing labels.json"))
    );
    assert_eq!(
        std::fs::read_to_string(&labels_path).expect("preserved labels"),
        "do not overwrite"
    );

    import_corpus(&input, &output, true).expect("forced import");
    assert_eq!(
        std::fs::read_to_string(&labels_path).expect("replaced labels"),
        original
    );
}

#[test]
fn accepts_corpus_shaped_labels_json_and_multi_game_pgn() {
    let scratch = ScratchDir::new("json-and-multi-import");
    let input = scratch.join("input");
    let output = scratch.join("corpus");
    std::fs::create_dir(&input).expect("input directory");
    let raw = include_str!("fixtures/kjsdiweh-labels-as-typed.txt");
    let pgn_start = raw.find("[Event ").expect("PGN in fixture");
    std::fs::write(input.join("game.pgn"), &raw[pgn_start..]).expect("PGN fixture");
    std::fs::write(
        input.join("labels.json"),
        include_str!("fixtures/kjsdiweh-labels-expected.json"),
    )
    .expect("JSON fixture");
    import_corpus(&input, &output, false).expect("labels.json imports");
    let labels: Labels = serde_json::from_str(
        &std::fs::read_to_string(output.join("chesscom-187829337638/labels.json"))
            .expect("labels.json"),
    )
    .expect("labels parse");
    assert_eq!(labels.moves.len(), 31);

    let multi_input = scratch.join("multi-input");
    std::fs::create_dir(&multi_input).expect("multi-input directory");
    std::fs::write(
        multi_input.join("collection.pgn"),
        "[Event \"One\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 *\n\n[Event \"Two\"]\n[White \"C\"]\n[Black \"D\"]\n[Result \"*\"]\n\n1. d4 d5 *\n",
    )
    .expect("multi-game fixture");
    let multi = import_corpus(&multi_input, &scratch.join("multi-corpus"), false)
        .expect("multi-game PGN imports");
    assert_eq!(multi.rows.len(), 2);
    assert_eq!(multi.rows[0].game, "collection-1");
    assert_eq!(multi.rows[1].game, "collection-2");
    assert_eq!(multi.rows[0].plies, 2);
    assert_eq!(multi.rows[1].plies, 2);
}

#[test]
fn prefers_a_same_stem_label_file_over_embedded_fallback_labels() {
    let scratch = ScratchDir::new("stem-precedence-import");
    let input = scratch.join("input");
    std::fs::create_dir(&input).expect("input directory");
    std::fs::write(
        input.join("game.txt"),
        "1. blunder, blunder\n\n[Event \"One\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 *\n",
    )
    .expect("mixed fixture");
    std::fs::write(
        input.join("game.json"),
        "{\"source\":\"chesscom\",\"moves\":[{\"move\":1,\"white\":\"best\",\"black\":\"book\"}]}",
    )
    .expect("same-stem labels");

    import_corpus(&input, &scratch.join("corpus"), false).expect("import");
    let labels: Labels = serde_json::from_str(
        &std::fs::read_to_string(scratch.join("corpus/game/labels.json")).expect("labels.json"),
    )
    .expect("labels parse");
    assert_eq!(labels.moves[0].white.as_deref(), Some("best"));
    assert_eq!(labels.moves[0].black.as_deref(), Some("book"));
}
