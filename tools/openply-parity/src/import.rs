use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use openply_core::{Game, Platform};
use openply_import::pgn::parse_pgn;

use crate::io::{write_atomic, write_json};
use crate::labels::{Labels, ParsedLabels, cross_check, parse_labels};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRow {
    pub game: String,
    pub plies: usize,
    pub labelled_plies: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub rows: Vec<ImportRow>,
    pub warnings: Vec<String>,
}

struct SourceFile {
    path: PathBuf,
    stem: String,
    raw: String,
    games: Vec<Game>,
    labels: Option<ParsedLabels>,
}

pub fn import_corpus(input: &Path, out: &Path, force: bool) -> Result<ImportSummary, String> {
    if !input.is_dir() {
        return Err(format!(
            "input directory {} does not exist",
            input.display()
        ));
    }
    let mut paths = Vec::new();
    collect_input_files(input, out, &mut paths)?;
    paths.sort();
    if paths.is_empty() {
        return Err(format!(
            "no .pgn, .txt, or .json input files found under {}",
            input.display()
        ));
    }

    let mut summary = ImportSummary::default();
    let mut files = Vec::new();
    for path in paths {
        match read_source(&path, &mut summary.warnings) {
            Ok(file) => files.push(file),
            Err(error) => summary.warnings.push(error),
        }
    }
    let game_count = files.iter().map(|file| file.games.len()).sum::<usize>();
    if game_count == 0 {
        return Err("no PGN games could be parsed from the input".to_string());
    }

    let mut used_labels = BTreeSet::new();
    let mut used_slugs = BTreeMap::<String, usize>::new();
    for file_index in 0..files.len() {
        for game_index in 0..files[file_index].games.len() {
            let (slug, mut warnings, labelled_plies, labels, raw_labels) = {
                let file = &files[file_index];
                let game = &file.games[game_index];
                let base = game_slug(file, game, game_index);
                let count = used_slugs.entry(base.clone()).or_default();
                *count += 1;
                let slug = if *count == 1 {
                    base
                } else {
                    format!("{base}-{}", *count)
                };
                let choice = choose_labels(
                    &files,
                    file_index,
                    game,
                    game_count,
                    &used_labels,
                    &mut summary.warnings,
                );
                let mut warnings = Vec::new();
                let (mut labels, raw_labels) = if let Some(label_index) = choice {
                    used_labels.insert(label_index);
                    let source = files[label_index]
                        .labels
                        .as_ref()
                        .expect("chosen labels exist");
                    warnings.extend(source.warnings.clone());
                    (
                        source.labels.clone(),
                        source_raw_labels(&files[label_index]),
                    )
                } else {
                    warnings.push("no labels matched this game".to_string());
                    (
                        Labels {
                            source: "chesscom".to_string(),
                            ..Labels::default()
                        },
                        String::new(),
                    )
                };
                labels.game_id = Some(game.id.0.clone());
                warnings.extend(cross_check(&labels, game.moves.len()));
                let labelled_plies = labels
                    .moves
                    .iter()
                    .map(|row| usize::from(row.white.is_some()) + usize::from(row.black.is_some()))
                    .sum();
                (slug, warnings, labelled_plies, labels, raw_labels)
            };

            let dir = out.join(&slug);
            if dir.join("labels.json").exists() && !force {
                warnings.push(
                    "kept existing labels.json and source files (use --force to replace)"
                        .to_string(),
                );
            } else {
                let game = &files[file_index].games[game_index];
                write_json(&dir.join("game.json"), game)?;
                write_json(&dir.join("labels.json"), &labels)?;
                let mut pgn = game.pgn.clone();
                pgn.push('\n');
                write_atomic(&dir.join("source.pgn"), pgn.as_bytes())?;
                write_atomic(&dir.join("labels.txt"), raw_labels.as_bytes())?;
            }
            summary.rows.push(ImportRow {
                game: slug,
                plies: files[file_index].games[game_index].moves.len(),
                labelled_plies,
                warnings,
            });
        }
    }

    for (index, file) in files.iter().enumerate() {
        if file.labels.is_some() && !used_labels.contains(&index) {
            summary.warnings.push(format!(
                "{}: labels did not match any game",
                file.path.display()
            ));
        }
    }
    Ok(summary)
}

fn collect_input_files(dir: &Path, out: &Path, paths: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read input {}: {error}", dir.display()))?
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|error| format!("cannot read input entry: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    for path in entries {
        if path == out || path.starts_with(out) {
            continue;
        }
        if path.is_dir() {
            collect_input_files(&path, out, paths)?;
            continue;
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(extension.as_str(), "pgn" | "txt" | "json") {
            paths.push(path);
        }
    }
    Ok(())
}

fn read_source(path: &Path, warnings: &mut Vec<String>) -> Result<SourceFile, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("game")
        .to_ascii_lowercase();
    if extension == "json" {
        let labels: Labels = serde_json::from_str(&raw)
            .map_err(|error| format!("cannot parse labels {}: {error}", path.display()))?;
        return Ok(SourceFile {
            path: path.to_path_buf(),
            stem,
            raw,
            games: Vec::new(),
            labels: Some(ParsedLabels {
                labels,
                warnings: Vec::new(),
            }),
        });
    }

    let parsed_labels = parse_labels(&raw);
    let labels = (parsed_labels.labels.counts.is_some() || !parsed_labels.labels.moves.is_empty())
        .then_some(parsed_labels);
    let mut games = Vec::new();
    if let Some(pgn) = pgn_slice(&raw) {
        for result in parse_pgn(pgn, Some(Platform::ChessCom), 0) {
            match result {
                Ok(game) => games.push(game),
                Err(error) => warnings.push(format!("{}: {error}", path.display())),
            }
        }
    }
    Ok(SourceFile {
        path: path.to_path_buf(),
        stem,
        raw,
        games,
        labels,
    })
}

fn pgn_slice(raw: &str) -> Option<&str> {
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim_start_matches('\u{feff}').trim_start();
        if is_pgn_header(trimmed) {
            return raw.get(offset..);
        }
        offset += line.len();
    }
    None
}

fn is_pgn_header(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('[') else {
        return false;
    };
    let Some((name, _)) = rest.split_once(char::is_whitespace) else {
        return false;
    };
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn choose_labels(
    files: &[SourceFile],
    file_index: usize,
    game: &Game,
    game_count: usize,
    used: &BTreeSet<usize>,
    warnings: &mut Vec<String>,
) -> Option<usize> {
    let game_id = game.id.0.clone();
    let id_matches = matching_labels(files, used, |file| {
        file.labels
            .as_ref()
            .and_then(|labels| label_game_id(file, labels))
            .is_some_and(|id| id == game_id)
    });
    if id_matches.len() == 1 {
        return Some(id_matches[0]);
    }
    if id_matches.len() > 1 {
        warnings.push(format!(
            "{game_id}: {} label files claim this game id; leaving them unmatched",
            id_matches.len()
        ));
        return None;
    }

    let stem = normalized_stem(&files[file_index].stem);
    let stem_matches = matching_labels(files, used, |file| normalized_stem(&file.stem) == stem)
        .into_iter()
        .filter(|index| *index != file_index)
        .collect::<Vec<_>>();
    if stem_matches.len() == 1 {
        return Some(stem_matches[0]);
    }
    if stem_matches.len() > 1 {
        warnings.push(format!(
            "{}: multiple label files match stem {stem:?}",
            files[file_index].path.display()
        ));
        return None;
    }

    if files[file_index].games.len() == 1
        && files[file_index].labels.is_some()
        && !used.contains(&file_index)
    {
        return Some(file_index);
    }

    let label_count = files.iter().filter(|file| file.labels.is_some()).count();
    if game_count == 1 && label_count == 1 {
        return files.iter().position(|file| file.labels.is_some());
    }
    None
}

fn matching_labels(
    files: &[SourceFile],
    used: &BTreeSet<usize>,
    predicate: impl Fn(&SourceFile) -> bool,
) -> Vec<usize> {
    files
        .iter()
        .enumerate()
        .filter(|(index, file)| !used.contains(index) && file.labels.is_some() && predicate(file))
        .map(|(index, _)| index)
        .collect()
}

fn label_game_id(file: &SourceFile, labels: &ParsedLabels) -> Option<String> {
    if let Some(id) = &labels.labels.game_id {
        return normalize_game_id(id);
    }
    if let Some(index) = file.raw.find("chesscom:") {
        let tail = &file.raw[index + "chesscom:".len()..];
        let id = leading_digits(tail);
        if !id.is_empty() {
            return Some(format!("chesscom:{id}"));
        }
    }
    let index = file.raw.find("chess.com")?;
    let tail = &file.raw[index..];
    let digit_start = tail.find(|character: char| character.is_ascii_digit())?;
    let id = leading_digits(&tail[digit_start..]);
    (!id.is_empty()).then(|| format!("chesscom:{id}"))
}

fn normalize_game_id(raw: &str) -> Option<String> {
    let raw = raw.trim().trim_matches(['"', '\'']);
    if raw.chars().all(|c| c.is_ascii_digit()) && !raw.is_empty() {
        return Some(format!("chesscom:{raw}"));
    }
    if let Some(id) = raw.strip_prefix("chesscom:") {
        return Some(format!("chesscom:{}", leading_digits(id)));
    }
    let digits = raw
        .split(|character: char| !character.is_ascii_digit())
        .rfind(|part| part.len() >= 6)?;
    Some(format!("chesscom:{digits}"))
}

fn leading_digits(raw: &str) -> &str {
    let end = raw
        .char_indices()
        .find_map(|(index, character)| (!character.is_ascii_digit()).then_some(index))
        .unwrap_or(raw.len());
    &raw[..end]
}

fn normalized_stem(stem: &str) -> &str {
    for suffix in [".labels", "-labels", "_labels"] {
        if let Some(stem) = stem.strip_suffix(suffix) {
            return stem;
        }
    }
    stem
}

fn source_raw_labels(file: &SourceFile) -> String {
    file.raw.clone()
}

fn game_slug(file: &SourceFile, game: &Game, game_index: usize) -> String {
    if let Some(id) = &game.external_id {
        return format!("chesscom-{id}");
    }
    let mut slug = file
        .stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    slug = slug.trim_matches(['-', '_']).to_string();
    if slug.is_empty() {
        slug = "game".to_string();
    }
    if file.games.len() > 1 {
        slug.push_str(&format!("-{}", game_index + 1));
    }
    slug
}
