//! The engine: run every detector over the facts, screen the claims (n gate, false-discovery
//! control, lifecycle), rank the "work on next" list and assemble the report.

use crate::detect::{self, Candidate, Ctx};
use crate::model::*;
use crate::principles;
use crate::stats;

/// Facts the engine cannot know from the games themselves.
#[derive(Debug, Clone, Copy, Default)]
pub struct Meta {
    pub generated_at: i64,
    /// Every game in the archive, filter ignored.
    pub archive_total: u32,
    /// Games matching the filter whose side is unknown.
    pub unattributed: u32,
}

/// Longest list of claims still below the n gate that the report carries.
const MAX_EMERGING: usize = 8;
const FOCUS_ITEMS: usize = 3;
const MAX_UNANALYSED: usize = 5000;

/// Newest first; ties by id so the report never depends on load order.
fn order(games: &mut [GameFacts]) {
    games.sort_by(|a, b| {
        b.started_at
            .unwrap_or(i64::MIN)
            .cmp(&a.started_at.unwrap_or(i64::MIN))
            .then(a.id.cmp(&b.id))
    });
}

pub fn compute(mut games: Vec<GameFacts>, filter: &InsightsFilter, meta: Meta) -> InsightsReport {
    order(&mut games);
    let reference_ms = games.iter().filter_map(|g| g.started_at).max();
    let ctx = Ctx {
        games: &games,
        filter,
        reference_ms,
    };

    let mut cands: Vec<Candidate> = Vec::new();
    cands.extend(detect::openings::detect(&ctx));
    cands.extend(detect::phases::detect(&ctx));
    cands.extend(detect::errors::detect_causes(&ctx));
    cands.extend(detect::errors::detect_pressure(&ctx));
    cands.extend(detect::errors::detect_rushed(&ctx));
    cands.extend(detect::time::detect_scrambles(&ctx));
    cands.extend(detect::time::detect_flags(&ctx));
    cands.extend(detect::time::detect_book_time(&ctx));
    cands.extend(detect::conversion::detect(&ctx));
    cands.extend(detect::splits::detect(&ctx));
    cands.extend(detect::trends::detect_accuracy(&ctx));
    cands.extend(detect::trends::detect_rating(&ctx));
    cands.extend(detect::trends::detect_blunder_rate(&ctx));

    let mut claims = screen(cands, reference_ms);
    let focus = rank_focus(&mut claims);

    let analysed: Vec<&GameFacts> = games.iter().filter(|g| g.analysis.is_some()).collect();
    let games_partial = analysed
        .iter()
        .filter(|g| g.analysis.as_ref().is_some_and(|a| a.partial))
        .count() as u32;
    let mut depth_counts = std::collections::BTreeMap::new();
    let mut move_class_counts = std::collections::BTreeMap::new();
    for analysis in analysed.iter().filter_map(|g| g.analysis.as_ref()) {
        *depth_counts.entry(analysis.depth).or_insert(0) += 1;
        for ply in &analysis.plies {
            *move_class_counts.entry(ply.class).or_insert(0) += 1;
        }
    }
    let analysis_depths = depth_counts
        .into_iter()
        .map(|(depth, games)| AnalysisDepthCount { depth, games })
        .collect();
    let recurring_positions = crate::positions::recurring(&games);
    let unanalysed_ids: Vec<String> = games
        .iter()
        .filter(|g| g.analysis.is_none())
        .take(MAX_UNANALYSED)
        .map(|g| g.id.clone())
        .collect();

    let trends = Trends {
        accuracy: detect::trends::accuracy_series(&ctx),
        rating: detect::trends::rating_series(&ctx),
        openings: detect::openings::table(&ctx),
        phases: detect::phases::table(&ctx),
        causes: detect::errors::causes_table(&ctx),
        pressure: detect::errors::pressure_table(&ctx),
        time: detect::time::profile(&ctx),
        splits: detect::splits::table(&ctx),
        conversion: detect::conversion::summary(&ctx),
    };

    let summary = summarise(&games);
    let principles = principles::aggregate(&games, reference_ms);
    let brilliants = brilliant_moves(&games);
    let tactics_motifs = detect::motifs::aggregate(&games);
    let conversion_ladder = detect::ladders::compute(&games);
    let game_bands = detect::quality::compute(&games);
    let cohort = crate::cohort::benchmark(
        &games,
        summary.mean_accuracy,
        &trends.time,
        &conversion_ladder,
    );
    let skill_profile = detect::skill_profile::compute(
        &games,
        &summary,
        &trends.time,
        &trends.conversion,
        &conversion_ladder,
        &tactics_motifs,
    );
    let coach_brief = detect::brief::build(
        analysed.len() as u32,
        &summary,
        skill_profile.as_ref(),
        cohort.as_ref(),
        &claims,
        &focus,
        &tactics_motifs,
        &conversion_ladder,
        &game_bands,
    );
    let briefs = briefs(
        &games,
        &claims,
        &trends,
        &principles,
        &brilliants,
        &tactics_motifs,
        &conversion_ladder,
        &game_bands,
    );

    InsightsReport {
        generated_at: meta.generated_at,
        filter: filter.clone(),
        games_considered: games.len() as u32,
        games_analysed: analysed.len() as u32,
        games_partial,
        analysis_depths,
        move_class_counts,
        recurring_positions,
        games_unattributed: meta.unattributed,
        archive_total: meta.archive_total,
        unanalysed_ids,
        min_established_n: MIN_ESTABLISHED_N,
        summary,
        claims,
        focus,
        principles,
        brilliants,
        skill_profile,
        cohort,
        tactics_motifs,
        conversion_ladder,
        game_bands,
        coach_brief,
        trends,
        games: briefs,
    }
}

/// Most evidence games a single claim contributes labels for.
const BRIEFS_PER_CLAIM: usize = 200;

fn brilliant_moves(games: &[GameFacts]) -> Vec<BrilliantMove> {
    let mut out: Vec<&BrilliantMove> = games
        .iter()
        .flat_map(|g| g.analysis.iter().flat_map(|a| a.brilliants.iter()))
        .collect();
    out.sort_by(|a, b| {
        b.started_at
            .unwrap_or(i64::MIN)
            .cmp(&a.started_at.unwrap_or(i64::MIN))
            .then(a.game_id.cmp(&b.game_id))
            .then(a.ply.cmp(&b.ply))
    });
    out.into_iter().cloned().collect()
}

/// Labels for every game the UI can link to from a claim, opening, motif, ladder, or quality band.
#[allow(clippy::too_many_arguments)]
fn briefs(
    games: &[GameFacts],
    claims: &[Claim],
    trends: &Trends,
    principles: &[PrincipleInsight],
    brilliants: &[BrilliantMove],
    tactics_motifs: &[TacticsMotifRow],
    conversion_ladder: &ConversionLadder,
    game_bands: &[GameQualityBand],
) -> std::collections::BTreeMap<String, GameBrief> {
    let by_id: std::collections::HashMap<&str, &GameFacts> =
        games.iter().map(|g| (g.id.as_str(), g)).collect();
    let mut wanted: std::collections::BTreeSet<&str> = Default::default();
    for c in claims {
        wanted.extend(c.game_ids.iter().take(BRIEFS_PER_CLAIM).map(String::as_str));
        wanted.extend(c.example_ids.iter().map(String::as_str));
    }
    for r in &trends.openings {
        wanted.extend(r.game_ids.iter().take(BRIEFS_PER_CLAIM).map(String::as_str));
        wanted.extend(r.example_ids.iter().map(String::as_str));
    }
    for r in &trends.splits {
        wanted.extend(r.example_ids.iter().map(String::as_str));
    }
    for p in principles {
        wanted.extend(p.examples.iter().map(|e| e.game_id.as_str()));
    }
    for m in brilliants {
        wanted.insert(m.game_id.as_str());
    }
    for m in tactics_motifs {
        wanted.extend(m.examples.iter().map(|e| e.game_id.as_str()));
    }
    for rung in conversion_ladder
        .ahead
        .iter()
        .chain(conversion_ladder.behind.iter())
    {
        wanted.extend(rung.examples.iter().map(|e| e.game_id.as_str()));
    }
    for band in game_bands {
        wanted.extend(band.example_ids.iter().map(String::as_str));
    }
    wanted
        .into_iter()
        .filter_map(|id| by_id.get(id).map(|g| (id.to_string(), brief(g))))
        .collect()
}

fn brief(g: &GameFacts) -> GameBrief {
    GameBrief {
        id: g.id.clone(),
        platform: Some(crate::detect::splits::platform_word(g.platform).into()),
        opponent: g.opponent.clone(),
        opponent_rating: g.opponent_rating,
        outcome: g.outcome,
        color: g.color,
        started_at: g.started_at,
        speed: g.speed,
        opening: g.opening_name.clone(),
        accuracy: g.analysis.as_ref().and_then(|a| a.accuracy),
        analysed: g.analysis.is_some(),
    }
}

fn summarise(games: &[GameFacts]) -> Summary {
    let (mut w, mut d, mut l) = (0u32, 0u32, 0u32);
    for g in games {
        match g.outcome {
            Some(Outcome::Win) => w += 1,
            Some(Outcome::Draw) => d += 1,
            Some(Outcome::Loss) => l += 1,
            None => {}
        }
    }
    let decided = w + d + l;
    // Games are newest first, so the first 20 analysed accuracies are the most recent ones.
    let accs: Vec<f64> = games
        .iter()
        .filter_map(|g| g.analysis.as_ref()?.accuracy)
        .collect();
    let recent: Vec<f64> = accs.iter().copied().take(20).collect();
    let previous: Vec<f64> = accs.iter().copied().skip(20).take(20).collect();
    let dates = games.iter().filter_map(|g| g.started_at);
    Summary {
        wins: w,
        draws: d,
        losses: l,
        score: (decided > 0).then(|| (w as f64 + 0.5 * d as f64) / decided as f64),
        peak_rating: games.iter().filter_map(|g| g.user_rating).max(),
        current_rating: games.iter().find_map(|g| g.started_at.and(g.user_rating)),
        mean_accuracy: stats::mean(&accs),
        recent_accuracy: (recent.len() >= 5).then(|| stats::mean(&recent)).flatten(),
        // The screens call these "the 20 before".
        previous_accuracy: (previous.len() == 20)
            .then(|| stats::mean(&previous))
            .flatten(),
        first_game_at: dates.clone().min(),
        last_game_at: dates.max(),
    }
}

/// Apply the gates to every candidate and return the claims worth showing.
///
/// * a claim is `established` only with n >= 20 observations in 20 or more games AND a surviving
///   Benjamini-Hochberg screen over every claim that could be established (counted facts need
///   only the n gate: they assert a number, not a difference);
/// * below the gate a claim is `emerging`, shown only when it looks promising, and capped;
/// * a claim that was significant in the older half and has gone away in the recent half is
///   `resolved`; one whose newest evidence is 90 days older than the newest game is `stale`.
pub fn screen(cands: Vec<Candidate>, reference_ms: Option<i64>) -> Vec<Claim> {
    let gate = |c: &Candidate| c.claim.n >= MIN_ESTABLISHED_N && c.game_count >= MIN_ESTABLISHED_N;
    let testable: Vec<usize> = (0..cands.len())
        .filter(|&i| cands[i].tested && cands[i].p.is_some() && gate(&cands[i]))
        .collect();
    let bh = stats::benjamini_hochberg(
        &testable
            .iter()
            .map(|&i| cands[i].p.unwrap_or(1.0))
            .collect::<Vec<_>>(),
        FDR_Q,
    );
    let older: Vec<usize> = (0..cands.len())
        .filter(|&i| {
            cands[i].tested && cands[i].old_n >= MIN_ESTABLISHED_N && cands[i].p_old.is_some()
        })
        .collect();
    let bh_old = stats::benjamini_hochberg(
        &older
            .iter()
            .map(|&i| cands[i].p_old.unwrap_or(1.0))
            .collect::<Vec<_>>(),
        FDR_Q,
    );

    let mut out: Vec<Claim> = Vec::new();
    for (i, mut cand) in cands.into_iter().enumerate() {
        let pos = testable.iter().position(|&t| t == i);
        let old_pos = older.iter().position(|&t| t == i);
        let status;
        if !cand.tested {
            // Counted facts: the n gate alone.
            status = if gate_n(&cand) {
                Status::Established
            } else {
                Status::Emerging
            };
            if status == Status::Emerging && !cand.promising {
                continue;
            }
        } else if old_pos.is_some_and(|o| bh_old.rejected[o])
            && cand.recent_n >= 10
            && cand.recent_gone
        {
            status = Status::Resolved;
            cand.claim.q_value = old_pos.map(|o| bh_old.adjusted[o]);
            cand.claim.body.push_str(
                " In the more recent half of these games the gap has closed, so this no longer holds.",
            );
            cand.claim.action = String::new();
            cand.claim.impact = None;
        } else if let Some(p) = pos {
            cand.claim.q_value = Some(bh.adjusted[p]);
            if bh.rejected[p] {
                status = Status::Established;
            } else {
                continue; // enough data, no real difference: noise, not an insight
            }
        } else {
            if !cand.promising {
                continue;
            }
            status = Status::Emerging;
        }
        cand.claim.status = status;
        if matches!(status, Status::Established | Status::Emerging)
            && let (Some(last), Some(reference)) = (cand.claim.last_game_at, reference_ms)
            && reference - last > STALE_AFTER_MS
        {
            cand.claim.status = Status::Stale;
            cand.claim.action = String::new();
            cand.claim.impact = None;
        }
        out.push(cand.claim);
    }

    // Keep the strongest emerging claims only.
    let mut emerging: Vec<usize> = (0..out.len())
        .filter(|&i| out[i].status == Status::Emerging)
        .collect();
    emerging.sort_by(|&a, &b| {
        out[a]
            .p_value
            .unwrap_or(1.0)
            .total_cmp(&out[b].p_value.unwrap_or(1.0))
            .then(out[a].id.cmp(&out[b].id))
    });
    let drop: std::collections::HashSet<usize> = emerging.into_iter().skip(MAX_EMERGING).collect();
    let mut kept: Vec<Claim> = out
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !drop.contains(i))
        .map(|(_, c)| c)
        .collect();

    let rank = |s: Status| match s {
        Status::Established => 0,
        Status::Resolved => 1,
        Status::Emerging => 2,
        Status::Stale => 3,
    };
    kept.sort_by(|a, b| {
        rank(a.status)
            .cmp(&rank(b.status))
            .then_with(|| {
                let ia = a.impact.as_ref().map_or(0.0, |i| i.rating_points);
                let ib = b.impact.as_ref().map_or(0.0, |i| i.rating_points);
                ib.total_cmp(&ia)
            })
            .then_with(|| b.effect.abs().total_cmp(&a.effect.abs()))
            .then_with(|| a.id.cmp(&b.id))
    });
    kept
}

fn gate_n(c: &Candidate) -> bool {
    c.claim.n >= MIN_ESTABLISHED_N
        && c.game_count >= MIN_ESTABLISHED_N
        && c.claim.game_ids.len() as u32 >= crate::detect::MIN_EMERGING_GAMES
}

/// The short "work on next" list: weaknesses ranked by estimated rating impact, established ones
/// first, at most two per family so the list does not read as one problem three times.
fn rank_focus(claims: &mut [Claim]) -> Vec<Focus> {
    let mut eligible: Vec<usize> = (0..claims.len())
        .filter(|&i| {
            claims[i].kind == Kind::Weakness
                && matches!(claims[i].status, Status::Established | Status::Emerging)
                && claims[i].impact.is_some()
        })
        .collect();
    let tier = |s: Status| u8::from(s != Status::Established);
    eligible.sort_by(|&a, &b| {
        tier(claims[a].status)
            .cmp(&tier(claims[b].status))
            .then_with(|| {
                let ia = claims[a].impact.as_ref().map_or(0.0, |i| i.rating_points);
                let ib = claims[b].impact.as_ref().map_or(0.0, |i| i.rating_points);
                ib.total_cmp(&ia).then(claims[a].id.cmp(&claims[b].id))
            })
    });
    let mut per_family: std::collections::BTreeMap<String, u32> = Default::default();
    let mut chosen = Vec::new();
    for i in eligible {
        let fam = format!("{:?}", claims[i].family);
        let used = per_family.entry(fam).or_default();
        if *used >= 2 {
            continue;
        }
        *used += 1;
        chosen.push(i);
        if chosen.len() == FOCUS_ITEMS {
            break;
        }
    }
    chosen
        .into_iter()
        .enumerate()
        .map(|(r, i)| {
            let rank = r as u32 + 1;
            claims[i].focus_rank = Some(rank);
            Focus {
                rank,
                claim_id: claims[i].id.clone(),
                headline: claims[i].title.clone(),
                reason: claims[i].body.clone(),
                action: claims[i].action.clone(),
                rating_points: claims[i].impact.as_ref().map(|im| im.rating_points),
                example_ids: claims[i].example_ids.clone(),
            }
        })
        .collect()
}
