import type {
  BrilliantMove,
  Claim,
  FocusItem,
  GameBrief,
  InsightsFilterWire,
  InsightsReport,
  MoveClassCounts,
  OpeningRow,
  Outcome,
  PositionChoice,
  RecurringPosition,
  Series,
  SplitRow,
} from './insightsTypes';
import { aggregatePreviewPrinciples } from './previewPrinciples';
import { MOVE_CLASSES, type AccuracyMethod, type Color, type PrincipleResult, type Speed } from './types';

/**
 * Browser-preview insights. The desktop app computes the real report in Rust
 * (crates/openply-insights); the preview has no engine, so this builds a deterministic report of the
 * same shape from the preview archive: results, openings, colours and speeds are real aggregates of
 * the preview games, and the engine-derived figures (accuracy, phases, clock) are seeded stand-ins.
 * It exists so the screen can be designed and tested in a browser. Nothing here is product analysis.
 */

export interface PreviewPositionSample {
  fen: string;
  uci: string;
  san: string;
  ply: number;
  ep_loss: number;
}

export interface PreviewFact {
  id: string;
  t: number;
  color: Color;
  outcome: Outcome | null;
  opening: string | null;
  eco: string | null;
  speed: Speed | null;
  platform: string;
  analysed: boolean;
  analysisDepth?: number;
  moveClassCounts?: MoveClassCounts;
  positions?: PreviewPositionSample[];
  opponent: string;
  opponentRating: number | null;
  rating: number | null;
  /** The owner's eight principle results for this game (the Rust engine's, from the fixture). */
  principles?: PrincipleResult[];
  /** Real Brilliant plies from the analysed preview fixture. */
  brilliants?: BrilliantMove[];
}

export type PreviewMode = '' | 'empty' | 'unanalysed' | 'few' | 'error' | 'slow';

const MIN_N = 20;
const DAY = 86_400_000;

function hash(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return (h ^ (h >>> 15)) >>> 0;
}
const unit = (s: string): number => hash(s) / 4294967296;
const score = (o: Outcome | null): number => (o === 'win' ? 1 : o === 'draw' ? 0.5 : 0);

function wilson(successes: number, n: number): [number, number] {
  if (n <= 0) return [0, 1];
  const z = 1.959964;
  const p = successes / n;
  const d = 1 + (z * z) / n;
  const c = (p + (z * z) / (2 * n)) / d;
  const m = (z * Math.sqrt((p * (1 - p)) / n + (z * z) / (4 * n * n))) / d;
  return [Math.max(0, c - m), Math.min(1, c + m)];
}

function normalP(z: number): number {
  const x = Math.abs(z) / Math.SQRT2;
  const t = 1 / (1 + 0.3275911 * x);
  const poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
  return 2 * (1 - 0.5 * (1 + (1 - poly * Math.exp(-x * x))));
}

function family(name: string): string {
  return name.split(':')[0]?.trim() ?? name;
}

function brief(f: PreviewFact, accuracy: number | null): GameBrief {
  return {
    id: f.id,
    opponent: f.opponent,
    opponent_rating: f.opponentRating,
    outcome: f.outcome,
    color: f.color,
    started_at: f.t,
    speed: f.speed,
    opening: f.opening,
    accuracy,
    analysed: f.analysed,
  };
}

function previewRecurringPositions(facts: PreviewFact[]): RecurringPosition[] {
  const positions = new Map<string, Map<string, PositionChoice>>();
  for (const fact of facts) {
    const seen = new Set<string>();
    for (const sample of fact.positions ?? []) {
      const key = sample.fen.trim().split(/\s+/).slice(0, 4).join(' ');
      if (!key || seen.has(key)) continue;
      seen.add(key);
      const choices = positions.get(key) ?? new Map<string, PositionChoice>();
      positions.set(key, choices);
      const choice = choices.get(sample.uci) ?? { uci: sample.uci, san: sample.san, games: 0, mean_ep_loss: 0, examples: [] };
      choice.games++;
      choice.mean_ep_loss += (sample.ep_loss - choice.mean_ep_loss) / choice.games;
      if (choice.examples.length < 3) choice.examples.push({ game_id: fact.id, ply: sample.ply, opponent: fact.opponent });
      choices.set(sample.uci, choice);
    }
  }
  return [...positions]
    .filter(([, choices]) => choices.size > 1)
    .map(([fen, byMove]) => {
      const choices = [...byMove.values()].sort((a, b) => a.mean_ep_loss - b.mean_ep_loss || a.uci.localeCompare(b.uci));
      return { fen: `${fen} 0 1`, games: choices.reduce((n, choice) => n + choice.games, 0), choices };
    })
    .map((position) => ({ position, spread: position.choices.at(-1)!.mean_ep_loss - position.choices[0].mean_ep_loss }))
    .sort((a, b) => b.spread - a.spread || b.position.games - a.position.games || a.position.fen.localeCompare(b.position.fen))
    .slice(0, 12)
    .map(({ position }) => position);
}

export function buildPreviewInsights(
  all: PreviewFact[],
  filter: InsightsFilterWire,
  now: number,
  mode: PreviewMode,
  total: number,
  unattributed = 0,
  method: AccuracyMethod = 'lichess',
): InsightsReport {
  const facts = all
    .filter((f) => !filter.speed || f.speed === filter.speed)
    .filter((f) => !filter.color || f.color === filter.color)
    .filter((f) => filter.since_ms == null || f.t >= filter.since_ms)
    .filter((f) => filter.until_ms == null || f.t <= filter.until_ms)
    .map((f) => (mode === 'unanalysed' ? { ...f, analysed: false } : f))
    .sort((a, b) => b.t - a.t || a.id.localeCompare(b.id));
  if (mode === 'few') {
    let kept = 0;
    for (const f of facts) {
      if (f.analysed && kept++ >= 8) f.analysed = false;
    }
  }
  const analysedFacts = facts.filter((f) => f.analysed);
  const acc = (f: PreviewFact): number => {
    const progress = (f.t - (facts[facts.length - 1]?.t ?? f.t)) / Math.max(1, (facts[0]?.t ?? f.t) - (facts[facts.length - 1]?.t ?? f.t));
    const base = 71 + progress * 9 + (unit(f.id) - 0.5) * 16;
    // Preview-only variation: the desktop report selects the two stored formulas in Rust.
    const value = method === 'chess_com_style' ? base - 2.4 + (unit(`${f.id}:method`) - 0.5) * 1.6 : base;
    return Math.max(40, Math.min(97, value));
  };
  const phaseAccuracy = (value: number): number => Math.max(0, Math.min(100, value - (method === 'chess_com_style' ? 2.4 : 0)));
  const accOf = new Map(analysedFacts.map((f) => [f.id, acc(f)] as const));
  const briefs: Record<string, GameBrief> = {};
  const keep = (ids: string[]): void => {
    for (const id of ids) {
      const f = facts.find((x) => x.id === id);
      if (f) briefs[id] = brief(f, accOf.get(id) ?? null);
    }
  };

  /* ---- results and openings (real aggregates) ------------------------------------------- */
  const decided = facts.filter((f) => f.outcome);
  const wins = decided.filter((f) => f.outcome === 'win').length;
  const draws = decided.filter((f) => f.outcome === 'draw').length;
  const losses = decided.filter((f) => f.outcome === 'loss').length;

  const openingRow = (
    color: Color,
    name: string,
    familyName: string,
    variation: string | null,
    list: PreviewFact[],
  ) => {
    const w = list.filter((f) => f.outcome === 'win').length;
    const d = list.filter((f) => f.outcome === 'draw').length;
    const l = list.length - w - d;
    const pts = w + d / 2;
    const [lo, hi] = wilson(pts, list.length);
    const accs = list.map((f) => accOf.get(f.id)).filter((x): x is number => x != null);
    const ordered = [...list].sort((a, b) => b.t - a.t);
    const worst = [...list].sort((a, b) => score(a.outcome) - score(b.outcome) || b.t - a.t);
    const row: OpeningRow = {
      color,
      name,
      family: familyName,
      variation,
      eco: list[0]?.eco ?? null,
      games: list.length,
      wins: w,
      draws: d,
      losses: l,
      score: pts / list.length,
      score_low: lo,
      score_high: hi,
      opening_accuracy: accs.length ? accs.reduce((a, b) => a + b, 0) / accs.length - 4 : null,
      analysed: accs.length,
      game_ids: ordered.map((f) => f.id),
      example_ids: worst.slice(0, 5).map((f) => f.id),
    };
    return { row, w, d, l, pts, ordered, worst };
  };

  const groups = new Map<string, PreviewFact[]>();
  for (const f of decided) {
    if (!f.opening) continue;
    const key = `${f.color}|${family(f.opening)}`;
    const list = groups.get(key) ?? [];
    list.push(f);
    groups.set(key, list);
  }
  const openings: OpeningRow[] = [];
  const claims: Claim[] = [];
  for (const [key, list] of groups) {
    const [color, name] = key.split('|') as [Color, string];
    const { row, w, d, l, pts, ordered, worst } = openingRow(color, name, name, null, list);
    openings.push(row);
    // The same comparison the engine makes: this family's score against the same colour elsewhere.
    const rest = decided.filter((f) => f.color === color && !(f.opening && family(f.opening) === name));
    if (list.length >= 5 && rest.length >= 5) {
      const restMean = rest.reduce((a, f) => a + score(f.outcome), 0) / rest.length;
      const mean = pts / list.length;
      const restVar = rest.reduce((a, f) => a + (score(f.outcome) - restMean) ** 2, 0) / (rest.length - 1);
      const segVar = list.reduce((a, f) => a + (score(f.outcome) - mean) ** 2, 0) / (list.length - 1);
      const se = Math.sqrt(segVar / list.length + restVar / rest.length) || 1;
      const effect = mean - restMean;
      const p = normalP(effect / se);
      if (p < 0.15 && Math.abs(effect) >= 0.12) {
        const weak = effect < 0;
        const share = list.length / Math.max(1, decided.length);
        const cw = color === 'w' ? 'White' : 'Black';
        claims.push({
          id: `openings:result:${color}:${name.toLowerCase().replace(/[^a-z0-9]+/g, '-')}`,
          family: 'openings',
          kind: weak ? 'weakness' : 'strength',
          status: list.length >= MIN_N && p < 0.01 ? 'established' : 'emerging',
          basis: 'tested',
          title: weak ? `${name} is costing you points as ${cw}` : `${name} works for you as ${cw}`,
          body: `As ${cw} you score ${Math.round(mean * 100)}% in the ${name} (${list.length} games, ${w} wins, ${d} draws, ${l} losses) against ${Math.round(restMean * 100)}% in your other ${cw} games, ${Math.round(Math.abs(effect) * 100)} points ${weak ? 'lower' : 'higher'}.`,
          action: weak ? `Open your losses in the ${name} and find the first move where the evaluation turned. If it is always the same line, prepare that line; if it is somewhere different each time, the opening is not the cause.` : '',
          n: list.length,
          n_unit: 'games',
          needs_more: Math.max(0, MIN_N - list.length),
          unit: 'share',
          effect,
          ci_low: effect - 1.96 * se,
          ci_high: effect + 1.96 * se,
          baseline: restMean,
          value: mean,
          p_value: p,
          q_value: Math.min(1, p * 8),
          impact: weak ? { score_per_game: share * -effect, rating_points: (share * -effect) / 0.0014391 } : null,
          game_ids: ordered.map((f) => f.id),
          example_ids: (weak ? worst : [...worst].reverse()).slice(0, 5).map((f) => f.id),
          first_game_at: ordered[ordered.length - 1]?.t ?? null,
          last_game_at: ordered[0]?.t ?? null,
          focus_rank: null,
        });
      }
    }
  }
  const variationGroups = new Map<string, PreviewFact[]>();
  for (const f of decided) {
    if (!f.opening?.includes(':')) continue;
    const familyName = family(f.opening);
    const variation = f.opening.split(':').slice(1).join(':').trim();
    if (!variation) continue;
    const key = `${f.color}|${familyName}|${variation}`;
    const list = variationGroups.get(key) ?? [];
    list.push(f);
    variationGroups.set(key, list);
  }
  for (const [key, list] of variationGroups) {
    const [color, familyName, variation] = key.split('|') as [Color, string, string];
    openings.push(openingRow(color, `${familyName}: ${variation}`, familyName, variation, list).row);
  }
  openings.sort((a, b) => b.games - a.games || a.name.localeCompare(b.name));

  /* ---- stand-ins for engine-derived figures ---------------------------------------------- */
  const nA = analysedFacts.length;
  const depths = new Map<number, number>();
  const moveClassCounts: MoveClassCounts = {};
  for (const fact of analysedFacts) {
    const depth = fact.analysisDepth ?? 0;
    depths.set(depth, (depths.get(depth) ?? 0) + 1);
    for (const cls of MOVE_CLASSES) {
      const count = fact.moveClassCounts?.[cls];
      if (count) moveClassCounts[cls] = (moveClassCounts[cls] ?? 0) + count;
    }
  }
  const pick = (seed: string, n: number, source: PreviewFact[]): PreviewFact[] =>
    [...source].sort((a, b) => hash(seed + a.id) - hash(seed + b.id)).slice(0, n).sort((a, b) => b.t - a.t);
  const stand = (
    id: string,
    fam: Claim['family'],
    kind: Claim['kind'],
    title: string,
    body: string,
    action: string,
    n: number,
    n_unit: string,
    effect: number,
    spread: number,
    unitKind: Claim['unit'],
    basis: Claim['basis'],
    impactPts: number | null,
    source: PreviewFact[],
    baseline: number | null,
    value: number | null,
  ): Claim | null => {
    if (source.length === 0 || n < 5) return null;
    const ids = pick(id, Math.min(source.length, Math.max(n >= 20 ? 24 : n, 5)), source);
    const established = n >= MIN_N && source.length >= MIN_N;
    return {
      id,
      family: fam,
      kind,
      status: established ? 'established' : 'emerging',
      basis,
      title,
      body,
      action: kind === 'weakness' ? action : '',
      n,
      n_unit,
      needs_more: Math.max(0, MIN_N - n),
      unit: unitKind,
      effect,
      ci_low: basis === 'tested' ? effect - spread : effect - spread * 0.5,
      ci_high: basis === 'tested' ? effect + spread : effect + spread * 0.5,
      baseline,
      value,
      p_value: basis === 'tested' ? (established ? 0.004 : 0.09) : null,
      q_value: basis === 'tested' && established ? 0.021 : null,
      impact: impactPts != null && kind === 'weakness' ? { score_per_game: impactPts * 0.00144, rating_points: impactPts } : null,
      game_ids: ids.map((f) => f.id),
      example_ids: ids.slice(0, 5).map((f) => f.id),
      first_game_at: ids[ids.length - 1]?.t ?? null,
      last_game_at: ids[0]?.t ?? null,
      focus_rank: null,
    };
  };
  const lost = decided.filter((f) => f.outcome === 'loss' && f.analysed);
  const add = (c: Claim | null): void => {
    if (c) claims.push(c);
  };
  if (nA >= 5) {
    add(stand('phases:accuracy:endgame', 'phases', 'weakness', 'Your endgame is your weakest phase', `Across ${nA} analysed games your endgame accuracy runs 9.4 accuracy points below your accuracy in the other phases of the same game.`, 'Drill the basic endgames (king and pawn, rook endings, Lucena and Philidor). Endgame accuracy rises fastest with a small fixed set of positions you can play without thinking.', nA, 'games', -9.4, 3.6, 'accuracy_points', 'tested', 38, analysedFacts, null, null));
    add(stand('phases:accuracy:opening', 'phases', 'strength', 'Your opening is your strongest phase', `Across ${nA} analysed games your opening accuracy runs 5.1 accuracy points above your accuracy in the other phases of the same game.`, '', nA, 'games', 5.1, 2.4, 'accuracy_points', 'tested', null, analysedFacts, null, null));
    add(stand('errors:pressure:low_clock', 'errors', 'weakness', 'Your errors cluster when the clock is low', `With a low clock you make a mistake, miss or blunder on 27% of your moves (${nA * 6} moves) against 11% with time in hand, 16 points more.`, 'Decide earlier. Set a rough budget for the opening and spend the thinking time on the first critical moment of the middlegame, so you arrive at the scramble with more than a minute left.', nA * 6, 'moves', 0.16, 0.06, 'share', 'tested', 31, analysedFacts, 0.11, 0.27));
    add(stand('errors:cause:hung_piece', 'errors', 'weakness', 'Hung pieces are your most common blunder', `42% of your ${Math.max(5, nA * 2)} blunders (${Math.round(Math.max(5, nA * 2) * 0.42)} blunders) fall under "hung a piece".`, 'Before you release a move, check what the piece you just moved was protecting and what your opponent\'s last move attacks. One extra look per move removes most of these.', Math.max(5, nA * 2), 'blunders', 0.42, 0.06, 'share', 'descriptive', 24, analysedFacts, null, 0.42));
    add(stand('trends:accuracy:blitz', 'trends', 'strength', 'Your blitz accuracy is climbing', `Across ${nA} analysed blitz games your accuracy has risen 6.2 accuracy points.`, '', nA, 'games', 6.2, 2.9, 'accuracy_points', 'tested', null, analysedFacts, null, null));
  }
  if (lost.length >= 5) {
    const flagged = Math.max(5, Math.round(lost.length * 0.28));
    add(stand('time:flag:losses', 'time', 'weakness', 'You lose games on the clock', `${flagged} of your ${lost.length} losses (${Math.round((flagged / lost.length) * 100)}%) ended on time. In ${Math.round(flagged / 2)} of them the evaluation was still at least equal on your last move.`, 'Count your clock against the position: if you are better and under a minute, simplify and play on increment-safe moves. Practise the same speed with a longer control until the clock stops deciding games.', lost.length, 'losses', flagged / lost.length, 0.1, 'share', 'descriptive', 22, lost, null, flagged / lost.length));
  }
  claims.sort((a, b) => Number(b.status === 'established') - Number(a.status === 'established') || (b.impact?.rating_points ?? 0) - (a.impact?.rating_points ?? 0));
  const eligible = claims.filter((c) => c.kind === 'weakness' && c.impact && (c.status === 'established' || c.status === 'emerging'));
  eligible.sort((a, b) => Number(b.status === 'established') - Number(a.status === 'established') || (b.impact?.rating_points ?? 0) - (a.impact?.rating_points ?? 0));
  const focus: FocusItem[] = [];
  const perFamily = new Map<string, number>();
  for (const c of eligible) {
    const used = perFamily.get(c.family) ?? 0;
    if (used >= 2 || focus.length >= 3) continue;
    perFamily.set(c.family, used + 1);
    c.focus_rank = focus.length + 1;
    focus.push({ rank: focus.length + 1, claim_id: c.id, headline: c.title, reason: c.body, action: c.action, rating_points: c.impact?.rating_points ?? null, example_ids: c.example_ids });
  }
  const principles = aggregatePreviewPrinciples(
    analysedFacts.flatMap((f) => (f.principles ? [{ id: f.id, t: f.t, principles: f.principles }] : [])),
    facts[0]?.t ?? null,
  );
  for (const p of principles) keep(p.examples.map((e) => e.game_id));
  const brilliants = analysedFacts
    .flatMap((f) => f.brilliants ?? [])
    .filter((m) => m.class === 'brilliant')
    .sort((a, b) => (b.started_at ?? 0) - (a.started_at ?? 0) || a.game_id.localeCompare(b.game_id) || a.ply - b.ply);
  keep(brilliants.map((m) => m.game_id));
  for (const c of claims) keep([...c.game_ids.slice(0, 200), ...c.example_ids]);
  for (const o of openings) keep([...o.game_ids.slice(0, 200), ...o.example_ids]);

  /* ---- series --------------------------------------------------------------------------- */
  const series = (pick: (f: PreviewFact) => number | null, source: PreviewFact[]): Series[] => {
    const by = new Map<string, PreviewFact[]>();
    for (const f of source) {
      if (!f.speed || pick(f) == null) continue;
      const list = by.get(f.speed) ?? [];
      list.push(f);
      by.set(f.speed, list);
    }
    return [...by.entries()]
      .filter(([, list]) => list.length >= 3)
      .map(([speed, list]) => {
        const asc = [...list].sort((a, b) => a.t - b.t);
        const win: number[] = [];
        return {
          speed,
          points: asc.map((f) => {
            const v = pick(f) as number;
            win.push(v);
            if (win.length > 15) win.shift();
            return { game_id: f.id, t: f.t, value: v, rolling: win.reduce((a, b) => a + b, 0) / win.length };
          }),
        };
      });
  };
  const accuracy = series((f) => accOf.get(f.id) ?? null, analysedFacts);
  const rating = series((f) => f.rating, facts);

  /* ---- splits (real aggregates) --------------------------------------------------------- */
  const splitRow = (dimension: string, key: string, label: string, list: PreviewFact[]): SplitRow | null => {
    const d = list.filter((f) => f.outcome);
    if (d.length === 0) return null;
    const w = d.filter((f) => f.outcome === 'win').length;
    const dr = d.filter((f) => f.outcome === 'draw').length;
    const pts = w + dr / 2;
    const [lo, hi] = wilson(pts, d.length);
    const accs = list.map((f) => accOf.get(f.id)).filter((x): x is number => x != null);
    return { dimension, key, label, games: d.length, wins: w, draws: dr, losses: d.length - w - dr, score: pts / d.length, score_low: lo, score_high: hi, accuracy: accs.length ? accs.reduce((a, b) => a + b, 0) / accs.length : null };
  };
  const tz = filter.tz_offset_min ?? 0;
  const hourKey = (t: number): string => {
    const h = Math.floor((t / 1000 - tz * 60) / 3600) % 24;
    const hh = (h + 24) % 24;
    return hh < 6 ? 'night' : hh < 12 ? 'morning' : hh < 18 ? 'afternoon' : 'evening';
  };
  const splits: SplitRow[] = [];
  const push = (r: SplitRow | null): void => {
    if (r) splits.push(r);
  };
  push(splitRow('color', 'w', 'White', facts.filter((f) => f.color === 'w')));
  push(splitRow('color', 'b', 'Black', facts.filter((f) => f.color === 'b')));
  for (const sp of [...new Set(facts.map((f) => f.speed).filter(Boolean))] as string[]) push(splitRow('speed', sp, sp, facts.filter((f) => f.speed === sp)));
  for (const k of ['night', 'morning', 'afternoon', 'evening']) push(splitRow('hour', k, k, facts.filter((f) => hourKey(f.t) === k)));
  for (const p of [...new Set(facts.map((f) => f.platform))]) push(splitRow('platform', p, p === 'chesscom' ? 'chess.com' : p === 'lichess' ? 'Lichess' : p, facts.filter((f) => f.platform === p)));

  const scale = nA / Math.max(1, nA);
  const meanAcc = nA ? [...accOf.values()].reduce((a, b) => a + b, 0) / nA : null;
  const recent = analysedFacts.slice(0, 20).map((f) => accOf.get(f.id) as number);
  const previous = analysedFacts.slice(20, 40).map((f) => accOf.get(f.id) as number);
  const avg = (v: number[]): number | null => (v.length >= 5 ? v.reduce((a, b) => a + b, 0) / v.length : null);
  void scale;
  const dates = facts.map((f) => f.t);
  return {
    generated_at: now,
    filter,
    games_considered: facts.length,
    games_analysed: nA,
    games_partial: analysedFacts.filter((f) => f.analysisDepth != null && f.analysisDepth < 18).length,
    analysis_depths: [...depths].sort(([a], [b]) => a - b).map(([depth, games]) => ({ depth, games })),
    move_class_counts: moveClassCounts,
    recurring_positions: previewRecurringPositions(analysedFacts),
    games_unattributed: unattributed,
    archive_total: mode === 'empty' ? 0 : total,
    unanalysed_ids: facts.filter((f) => !f.analysed).map((f) => f.id),
    min_established_n: MIN_N,
    summary: {
      wins,
      draws,
      losses,
      score: decided.length ? (wins + draws / 2) / decided.length : null,
      peak_rating: facts.reduce<number | null>((peak, f) => f.rating == null ? peak : Math.max(peak ?? 0, f.rating), null),
      current_rating: facts.find((f) => f.rating != null)?.rating ?? null,
      mean_accuracy: meanAcc,
      recent_accuracy: avg(recent),
      previous_accuracy: avg(previous),
      first_game_at: dates.length ? Math.min(...dates) : null,
      last_game_at: dates.length ? Math.max(...dates) : null,
    },
    claims,
    focus,
    principles,
    brilliants,
    trends: {
      accuracy,
      rating,
      openings,
      phases:
        nA >= 3
          ? [
              { phase: 'opening', accuracy: phaseAccuracy(86.4), acc_low: phaseAccuracy(84.9), acc_high: phaseAccuracy(87.8), games: nA, ep_loss_per_move: 0.012, errors_per_100: 2.4 },
              { phase: 'middlegame', accuracy: phaseAccuracy(78.2), acc_low: phaseAccuracy(76.1), acc_high: phaseAccuracy(80.3), games: nA, ep_loss_per_move: 0.031, errors_per_100: 6.8 },
              { phase: 'endgame', accuracy: phaseAccuracy(69.9), acc_low: phaseAccuracy(66.3), acc_high: phaseAccuracy(73.2), games: Math.round(nA * 0.8), ep_loss_per_move: 0.052, errors_per_100: 11.9 },
            ]
          : [],
      causes:
        nA >= 3
          ? [
              { cause: 'hung_piece', label: 'Hung a piece', count: Math.round(nA * 0.84), share: 0.42 },
              { cause: 'one_move_tactic', label: 'Missed a one-move tactic', count: Math.round(nA * 0.54), share: 0.27 },
              { cause: 'mate', label: 'Allowed a forced mate', count: Math.round(nA * 0.32), share: 0.16 },
              { cause: 'endgame_technique', label: 'Endgame technique', count: Math.round(nA * 0.2), share: 0.1 },
              { cause: 'other', label: 'Other', count: Math.round(nA * 0.1), share: 0.05 },
            ]
          : [],
      pressure:
        nA >= 3
          ? [
              { pressure: 'comfortable', label: 'Comfortable', moves: nA * 600, errors: Math.round(nA * 600 * 0.07), error_rate: 0.07, error_low: 0.062, error_high: 0.079, mean_ep_loss: 0.019 },
              { pressure: 'moderate', label: 'Moderate', moves: nA * 420, errors: Math.round(nA * 420 * 0.1), error_rate: 0.1, error_low: 0.09, error_high: 0.112, mean_ep_loss: 0.027 },
              { pressure: 'low', label: 'Low', moves: nA * 240, errors: Math.round(nA * 240 * 0.17), error_rate: 0.17, error_low: 0.15, error_high: 0.192, mean_ep_loss: 0.044 },
              { pressure: 'scramble', label: 'Scramble', moves: nA * 110, errors: Math.round(nA * 110 * 0.27), error_rate: 0.27, error_low: 0.23, error_high: 0.31, mean_ep_loss: 0.071 },
              { pressure: 'forced', label: 'Under 3 s', moves: nA * 40, errors: Math.round(nA * 40 * 0.31), error_rate: 0.31, error_low: 0.24, error_high: 0.39, mean_ep_loss: 0.083 },
            ]
          : [],
      time: {
        games_with_clock: nA,
        median_think_by_phase: nA >= 3 ? [{ phase: 'opening', median_seconds: 3.4, moves: nA * 8 }, { phase: 'middlegame', median_seconds: 7.9, moves: nA * 20 }, { phase: 'endgame', median_seconds: 4.1, moves: nA * 12 }] : [],
        losses: losses,
        losses_on_time: Math.round(losses * 0.28),
        flagged_from_equal: Math.round(losses * 0.14),
        book_time_share: nA >= 3 ? 0.11 : null,
        scramble_games: Math.round(nA * 0.34),
      },
      splits,
      conversion: {
        winning_games: Math.round(nA * 0.55),
        winning_won: Math.round(nA * 0.4),
        winning_drawn: Math.round(nA * 0.05),
        winning_lost: Math.round(nA * 0.1),
        winning_score: Math.round(nA * 0.4) + Math.round(nA * 0.05) / 2,
        winning_expected_points: nA > 0 ? Math.round(nA * 0.55) * 0.86 : null,
        losing_games: Math.round(nA * 0.4),
        losing_saved_points: Math.round(nA * 0.06),
        losing_expected_points: nA > 0 ? Math.round(nA * 0.4) * 0.13 : null,
      },
    },
    games: briefs,
  };
}

export const PREVIEW_DAY = DAY;
