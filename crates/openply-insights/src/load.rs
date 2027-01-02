//! Reads the archive into [`GameFacts`]. The loader goes through [`ArchiveReader`] so the desktop
//! shell can take its archive lock one call at a time instead of holding it for the whole read.

use openply_analysis::cause::refresh_blunder_causes;
use openply_analysis::clock::even_pace_budget_ms;
use openply_core::archive::{Archive, GameQuery, GameRevision, GameSummary, OwnerSide};
use openply_core::timecontrol::parse_pgn_time_control;
use openply_core::{
    AccuracyMethod, AccuracyReport, Color, Game, GameAnalysis, GameId, GameResult, Result,
    SideAccuracy, Speed,
};

use crate::cache::{FactsKey, InsightsCache, Listed};
use crate::model::*;

/// The reads the loader needs. `Archive` implements it directly.
pub trait ArchiveReader {
    fn list(&self, query: &GameQuery) -> Result<Vec<GameSummary>>;
    fn game(&self, id: &GameId) -> Result<Option<Game>>;
    fn analysis(&self, id: &GameId) -> Result<Option<GameAnalysis>>;
    fn count(&self) -> Result<u64>;
    fn count_matching(&self, query: &GameQuery) -> Result<u64> {
        if *query == GameQuery::default() {
            self.count()
        } else {
            Ok(self.list(query)?.len() as u64)
        }
    }
    fn analysed_game(&self, summary: &GameSummary) -> Result<(Option<Game>, Option<GameAnalysis>)> {
        Ok((self.game(&summary.id)?, self.analysis(&summary.id)?))
    }
    /// [`ArchiveReader::list`] with each game's content revision, which lets
    /// [`crate::insights_cached`] reuse facts for games that did not change. A reader without
    /// revisions answers `None` and every game is read afresh.
    fn list_with_revisions(
        &self,
        query: &GameQuery,
    ) -> Result<Vec<(GameSummary, Option<GameRevision>)>> {
        Ok(self.list(query)?.into_iter().map(|s| (s, None)).collect())
    }
}

impl ArchiveReader for Archive {
    fn list(&self, query: &GameQuery) -> Result<Vec<GameSummary>> {
        self.list_games(query)
    }
    fn list_with_revisions(
        &self,
        query: &GameQuery,
    ) -> Result<Vec<(GameSummary, Option<GameRevision>)>> {
        Ok(self
            .list_games_with_revisions(query)?
            .into_iter()
            .map(|(summary, revision)| (summary, Some(revision)))
            .collect())
    }
    fn game(&self, id: &GameId) -> Result<Option<Game>> {
        self.get_game(id)
    }
    fn analysis(&self, id: &GameId) -> Result<Option<GameAnalysis>> {
        self.get_analysis(id, None)
    }
    fn analysed_game(&self, summary: &GameSummary) -> Result<(Option<Game>, Option<GameAnalysis>)> {
        self.listed_game_analysis(summary)
    }
    fn count(&self) -> Result<u64> {
        self.count_games(&GameQuery::default())
    }
    fn count_matching(&self, query: &GameQuery) -> Result<u64> {
        self.count_games(query)
    }
}

#[derive(Debug, Clone)]
pub struct Loaded {
    pub games: Vec<GameFacts>,
    pub unattributed: u32,
    pub archive_total: u32,
}

/// The query the filter maps to (colour is the archive owner's colour).
/// Practice sessions are training data, not the player's rated history: exclude them.
pub fn query_for(filter: &InsightsFilter) -> GameQuery {
    GameQuery {
        platform: filter.platform,
        speed: filter.speed,
        user_color: filter.color,
        exclude_tag: Some("practice".to_string()),
        started_after: filter.since_ms,
        started_before: filter.until_ms,
        date_only_from: filter.date_only_from,
        date_only_to: filter.date_only_to,
        ..GameQuery::default()
    }
}

fn outcome(result: GameResult, color: Color) -> Option<Outcome> {
    match (result, color) {
        (GameResult::Draw, _) => Some(Outcome::Draw),
        (GameResult::WhiteWins, Color::White) | (GameResult::BlackWins, Color::Black) => {
            Some(Outcome::Win)
        }
        (GameResult::WhiteWins, Color::Black) | (GameResult::BlackWins, Color::White) => {
            Some(Outcome::Loss)
        }
        (GameResult::Unknown, _) => None,
    }
}

fn side(report: &AccuracyReport, color: Color) -> SideAccuracy {
    match color {
        Color::White => report.white,
        Color::Black => report.black,
    }
}

fn brilliant_moves(game: &Game, analysis: &GameAnalysis, color: Color) -> Vec<BrilliantMove> {
    analysis
        .plies
        .iter()
        .filter(|p| p.color == color && p.class == openply_core::MoveClass::Brilliant)
        .map(|p| BrilliantMove {
            game_id: game.id.as_str().to_string(),
            ply: p.ply,
            san: p.san.clone(),
            uci: p.uci.clone(),
            class: p.class,
            fen_after: game
                .moves
                .iter()
                .find(|m| m.ply == p.ply)
                .map(|m| m.fen_after.clone())
                .unwrap_or_default(),
            color,
            started_at: game.started_at,
        })
        .collect()
}

fn score_cp_after(score: openply_core::Score, ep_after: f64) -> Option<i32> {
    match score {
        openply_core::Score::Cp(0) if (ep_after - 0.5).abs() > 0.02 => None,
        openply_core::Score::Cp(cp) => Some(cp.clamp(-1000, 1000)),
        openply_core::Score::Mate(m) => Some(if m > 0 { 1000 } else { -1000 }),
    }
}

pub fn analysis_facts(
    analysis: &GameAnalysis,
    color: Color,
    method: AccuracyMethod,
    game: Option<&Game>,
) -> AnalysisFacts {
    let report = if analysis.accuracy.method == method {
        &analysis.accuracy
    } else {
        &analysis.alt_accuracy
    };
    let acc = side(report, color);
    let move_fens: std::collections::HashMap<u16, &str> = game
        .map(|g| {
            g.moves
                .iter()
                .filter(|m| !m.fen_after.is_empty())
                .map(|m| (m.ply, m.fen_after.as_str()))
                .collect()
        })
        .unwrap_or_default();

    AnalysisFacts {
        accuracy: acc.overall,
        phase_accuracy: [acc.opening, acc.middlegame, acc.endgame],
        partial: analysis.status == openply_core::AnalysisStatus::Partial,
        depth: analysis.depth,
        positions: game.map_or_else(Vec::new, |game| {
            crate::positions::samples(game, analysis, color)
        }),
        plies: analysis
            .plies
            .iter()
            .filter(|p| p.color == color)
            .map(|p| {
                let cp_after = score_cp_after(p.score_after, p.ep_after);
                let keep_fen = cp_after.is_some_and(|cp| cp.abs() >= 300)
                    || p.ep_after >= 0.75
                    || p.ep_after <= 0.25
                    || p.ep_loss >= 0.15;
                let fen_after = if keep_fen {
                    move_fens.get(&p.ply).map(|s| (*s).to_string())
                } else {
                    None
                };
                PlyFacts {
                    ply: p.ply,
                    san: p.san.clone(),
                    phase: p.phase,
                    class: p.class,
                    ep_before: p.ep_before,
                    ep_after: p.ep_after,
                    ep_loss: p.ep_loss,
                    cp_after,
                    fen_after,
                    think_ms: p.think_ms,
                    pressure: p.pressure,
                    cause: p.blunder_cause,
                    motifs: p.motifs.clone(),
                }
            })
            .collect(),
        brilliants: game.map_or_else(Vec::new, |g| brilliant_moves(g, analysis, color)),
        motif_events: crate::detect::motifs::extract_for_game(game, analysis, color),
    }
}

/// Whether a PGN `Termination` value says the game was decided on the clock. Only the reason is
/// read: chess.com writes the winner's username first ("Sometimes won by resignation"), and a name
/// containing "time" must not turn a resignation into a flag. chess.com usernames have no spaces,
/// so the name is the token before "won"; Lichess values ("Time forfeit") carry no name.
pub(crate) fn is_time_forfeit(termination: Option<&str>) -> bool {
    let Some(t) = termination else { return false };
    let lower = t.to_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let reason = match tokens.as_slice() {
        [_name, "won", rest @ ..] => rest.join(" "),
        all => all.join(" "),
    };
    !reason.contains("abandon")
        && (reason.contains("time forfeit")
            || reason.contains("on time")
            || reason.contains("timeout")
            || reason == "time")
}

/// Load every game that matches `filter` and belongs to the archive owner.
pub fn load(
    reader: &dyn ArchiveReader,
    filter: &InsightsFilter,
    method: AccuracyMethod,
) -> Result<Loaded> {
    let listed = list(reader, filter, method)?;
    materialise(reader, listed, method, None)
}

/// The cheap first step of a load: the matching games with their owner colour and, when the
/// reader knows revisions, the key their facts are cached under. Reads no game or analysis.
pub(crate) fn list(
    reader: &dyn ArchiveReader,
    filter: &InsightsFilter,
    method: AccuracyMethod,
) -> Result<Listed> {
    let base_query = query_for(&InsightsFilter::default());
    let query = query_for(filter);
    let unfiltered = query == base_query;
    let summaries = reader.list_with_revisions(&query)?;
    let summary_count = summaries.len() as u64;
    let mut games = Vec::with_capacity(summaries.len());
    let mut unattributed = 0u32;
    for (s, revision) in summaries {
        let color = match s.owner_side {
            OwnerSide::White => Color::White,
            OwnerSide::Black => Color::Black,
            OwnerSide::Both | OwnerSide::Neither => {
                // An ambiguous or absent owner is not evidence about the user's play.
                unattributed += 1;
                continue;
            }
        };
        let key = revision.map(|revision| FactsKey::new(revision, color, method));
        games.push((s, color, key));
    }
    let archive_total = if unfiltered {
        summary_count
    } else {
        reader.count_matching(&base_query)?
    };
    Ok(Listed {
        unfiltered,
        games,
        unattributed,
        archive_total: u32::try_from(archive_total).unwrap_or(u32::MAX),
    })
}

/// The second step: facts for every listed game, from `cache` where the game's revision, colour
/// and accuracy method are unchanged since they were derived, otherwise read and derived afresh
/// (and cached for next time).
pub(crate) fn materialise(
    reader: &dyn ArchiveReader,
    listed: Listed,
    method: AccuracyMethod,
    cache: Option<&InsightsCache>,
) -> Result<Loaded> {
    if let Some(cache) = cache
        && listed.unfiltered
    {
        // Every game is listed: forget the ones that were removed or are no longer the owner's.
        cache.retain_facts(listed.games.iter().map(|(s, _, _)| s.id.as_str()));
    }
    let mut games = Vec::with_capacity(listed.games.len());
    for (summary, color, key) in listed.games {
        let cached = match (cache, &key) {
            (Some(cache), Some(key)) => cache.facts(summary.id.as_str(), key),
            _ => None,
        };
        let facts = match cached {
            Some(facts) => facts,
            None => {
                let facts = game_facts(reader, &summary, color, method)?;
                if let (Some(cache), Some(key)) = (cache, key) {
                    cache.store_facts(summary.id.as_str(), key, facts.clone());
                }
                facts
            }
        };
        games.push(facts);
    }
    Ok(Loaded {
        games,
        unattributed: listed.unattributed,
        archive_total: listed.archive_total,
    })
}

/// Read one game (and its analysis, when it has one) and derive its facts for the owner.
pub(crate) fn game_facts(
    reader: &dyn ArchiveReader,
    s: &GameSummary,
    color: Color,
    method: AccuracyMethod,
) -> Result<GameFacts> {
    let outcome = outcome(s.result, color);
    let tc = parse_pgn_time_control(&s.time_control_raw);
    let (user, opp) = match color {
        Color::White => (&s.white, &s.black),
        Color::Black => (&s.black, &s.white),
    };
    let has_analysis = s.analysis_depth.is_some();
    // Termination lives in the full game record; only a loss can be a loss on time. The
    // principles need the played moves, so an analysed game is read in full as well.
    let may_have_flagged = outcome == Some(Outcome::Loss)
        && !tc.is_correspondence()
        && !matches!(s.speed, Some(Speed::Daily | Speed::Correspondence));
    let (full_game, mut stored) = if has_analysis {
        reader.analysed_game(s)?
    } else if may_have_flagged {
        (reader.game(&s.id)?, None)
    } else {
        (None, None)
    };
    let lost_on_time = may_have_flagged
        && full_game
            .as_ref()
            .is_some_and(|g| is_time_forfeit(g.termination.as_deref()));
    // An analysis stored before the finer causes existed still says "other"; its lines say why.
    if let (Some(game), Some(analysis)) = (&full_game, &mut stored) {
        refresh_blunder_causes(game, analysis);
    }
    let analysis = stored
        .as_ref()
        .map(|a| analysis_facts(a, color, method, full_game.as_ref()));
    let principles = match (&full_game, &stored) {
        (Some(game), Some(a)) => crate::principles::facts_for(game, a, color),
        _ => Vec::new(),
    };
    Ok(GameFacts {
        id: s.id.as_str().to_string(),
        started_at: s.started_at,
        speed: s.speed,
        correspondence: tc.is_correspondence(),
        platform: s.platform,
        color,
        outcome,
        lost_on_time,
        user_rating: user.rating,
        opponent_rating: opp.rating,
        opponent: opp.name.clone(),
        eco: s.opening.as_ref().and_then(|o| o.eco.clone()),
        opening_name: s.opening.as_ref().map(|o| o.name.clone()),
        budget_ms: even_pace_budget_ms(&tc),
        analysis,
        principles,
    })
}
