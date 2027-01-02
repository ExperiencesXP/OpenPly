import { hourKey, inPeriod, isDateOnly } from '../logic/insightsTime';
import type {
  BrilliantMove,
  Claim,
  CoachBrief,
  CohortBenchmark,
  ConversionLadder,
  FocusItem,
  GameBrief,
  GameQualityBand,
  InsightsFilterWire,
  InsightsPlatform,
  InsightsReport,
  MoveClassCounts,
  OpeningRow,
  Outcome,
  PositionChoice,
  RecurringPosition,
  Series,
  SkillProfile,
  SplitRow,
  TacticsMotifRow,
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
    .filter((f) => inPeriod(f.t, filter))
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
          body: `As ${cw} you score ${Math.round(mean * 100)}% in the ${name} (${list.length} games, ${w} ${w === 1 ? 'win' : 'wins'}, ${d} ${d === 1 ? 'draw' : 'draws'}, ${l} ${l === 1 ? 'loss' : 'losses'}) against ${Math.round(restMean * 100)}% in your other ${cw} games, ${Math.round(Math.abs(effect) * 100)} points ${weak ? 'lower' : 'higher'}.`,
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
    add(stand('errors:cause:hung_piece', 'errors', 'weakness', 'Hung pieces are your most common blunder', `42% of your ${Math.max(5, nA * 2)} blunders (${Math.round(Math.max(5, nA * 2) * 0.42)} blunders) fall under "hung a piece". They come from ${nA} games.`, 'Before you release a move, check what the piece you just moved was protecting and what your opponent\'s last move attacks. One extra look per move removes most of these.', Math.max(5, nA * 2), 'blunders', 0.42, 0.06, 'share', 'descriptive', 24, analysedFacts, null, 0.42));
    add(stand('trends:accuracy:blitz', 'trends', 'strength', 'Your blitz accuracy is climbing', `Across ${nA} analysed blitz games your accuracy has risen 6.2 accuracy points (the first ten averaged 76.4%, the latest ten 82.6%).`, '', nA, 'games', 6.2, 2.9, 'accuracy_points', 'tested', null, analysedFacts, null, null));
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
  // Ratings of different platforms do not compare: a speed played on several gets a line for each.
  const ratingSpeeds = [...new Set(facts.filter((f) => f.rating != null).map((f) => f.speed))];
  const rating = ratingSpeeds.flatMap((speed) => {
    const games = facts.filter((f) => f.speed === speed && f.rating != null);
    const platforms = [...new Set(games.map((f) => f.platform))] as InsightsPlatform[];
    return platforms.flatMap((platform) => series((f) => f.rating, games.filter((f) => f.platform === platform))
      .map((line) => (platforms.length > 1 ? { ...line, platform } : line)));
  });

  /* ---- splits (real aggregates) --------------------------------------------------------- */
  const splitRow = (dimension: string, key: string, label: string, list: PreviewFact[]): SplitRow | null => {
    const d = list.filter((f) => f.outcome);
    if (d.length === 0) return null;
    const w = d.filter((f) => f.outcome === 'win').length;
    const dr = d.filter((f) => f.outcome === 'draw').length;
    const pts = w + dr / 2;
    const [lo, hi] = wilson(pts, d.length);
    const accs = list.map((f) => accOf.get(f.id)).filter((x): x is number => x != null);
    const example_ids = [...d]
      .sort((a, b) => score(a.outcome) - score(b.outcome) || b.t - a.t || a.id.localeCompare(b.id))
      .slice(0, 5)
      .map((f) => f.id);
    keep(example_ids);
    return { dimension, key, label, games: d.length, wins: w, draws: dr, losses: d.length - w - dr, score: pts / d.length, score_low: lo, score_high: hi, accuracy: accs.length ? accs.reduce((a, b) => a + b, 0) / accs.length : null, example_ids };
  };
  const splits: SplitRow[] = [];
  const push = (r: SplitRow | null): void => {
    if (r) splits.push(r);
  };
  push(splitRow('color', 'w', 'White', facts.filter((f) => f.color === 'w')));
  push(splitRow('color', 'b', 'Black', facts.filter((f) => f.color === 'b')));
  for (const sp of [...new Set(facts.map((f) => f.speed).filter(Boolean))] as string[]) push(splitRow('speed', sp, sp, facts.filter((f) => f.speed === sp)));
  for (const k of ['night', 'morning', 'afternoon', 'evening']) push(splitRow('hour', k, k, facts.filter((f) => !isDateOnly(f.t) && hourKey(f.t, filter) === k)));
  for (const p of [...new Set(facts.map((f) => f.platform))]) push(splitRow('platform', p, p === 'chesscom' ? 'chess.com' : p === 'lichess' ? 'Lichess' : p, facts.filter((f) => f.platform === p)));

  const meanAcc = nA ? [...accOf.values()].reduce((a, b) => a + b, 0) / nA : null;
  const recent = analysedFacts.slice(0, 20).map((f) => accOf.get(f.id) as number);
  const previous = analysedFacts.slice(20, 40).map((f) => accOf.get(f.id) as number);
  const avg = (v: number[]): number | null => (v.length >= 5 ? v.reduce((a, b) => a + b, 0) / v.length : null);

  /* ---- preview cross-game intelligence (5-axis profile, cohort, motifs, ladders, bands, brief) */
  const ratedPlatform = facts.find((f) => f.rating != null)?.platform;
  const ratedValues = facts
    .filter((f) => f.platform === ratedPlatform)
    .map((f) => f.rating)
    .filter((v): v is number => v != null)
    .slice(0, 20)
    .sort((a, b) => a - b);
  const medianRating = ratedValues.length > 0 ? ratedValues[Math.floor(ratedValues.length / 2)]! : null;
  const cohortBands = [
    { id: 'u800', label: 'Under 800', min: 0, max: 800, mid: 700, acc: 61.0, blunders: 3.4, conv: 64.0, clock: 34.0 },
    { id: '800-1000', label: '800–1000', min: 800, max: 1000, mid: 900, acc: 66.5, blunders: 2.7, conv: 70.0, clock: 31.0 },
    { id: '1000-1200', label: '1000–1200', min: 1000, max: 1200, mid: 1100, acc: 71.5, blunders: 2.1, conv: 75.0, clock: 28.0 },
    { id: '1200-1400', label: '1200–1400', min: 1200, max: 1400, mid: 1300, acc: 75.5, blunders: 1.65, conv: 79.0, clock: 26.0 },
    { id: '1400-1600', label: '1400–1600', min: 1400, max: 1600, mid: 1500, acc: 79.0, blunders: 1.25, conv: 83.0, clock: 24.0 },
    { id: '1600-1800', label: '1600–1800', min: 1600, max: 1800, mid: 1700, acc: 82.0, blunders: 0.95, conv: 87.0, clock: 21.0 },
    { id: '1800-2000', label: '1800–2000', min: 1800, max: 2000, mid: 1900, acc: 85.0, blunders: 0.70, conv: 90.0, clock: 18.0 },
    { id: '2000-2200', label: '2000–2200', min: 2000, max: 2200, mid: 2100, acc: 87.8, blunders: 0.50, conv: 93.0, clock: 15.0 },
    { id: '2200+', label: '2200+', min: 2200, max: 3500, mid: 2350, acc: 90.8, blunders: 0.30, conv: 96.0, clock: 12.0 },
  ];
  const refElo = medianRating ?? (meanAcc != null ? Math.round(600 + ((meanAcc - 61) / 30) * 1750) : 1500);
  const band = cohortBands.find((b) => refElo >= b.min && refElo < b.max) ?? cohortBands[4]!;
  const peerScore = Math.round(((band.mid - 600) / 18) * 10) / 10;

  const sampleAnalysed = (seed: string, count: number): PreviewFact[] => pick(seed, Math.min(nA, count), analysedFacts);
  const winningGames = Math.round(nA * 0.55);
  const winningWon = Math.round(nA * 0.4);
  const winningDrawn = Math.round(nA * 0.05);
  const winningLost = Math.max(0, winningGames - winningWon - winningDrawn);
  const losingGames = Math.round(nA * 0.4);

  const mkLadderRung = (pawns: number, ratio: number): ConversionLadder['ahead'][number] => {
    const ahead = pawns > 0;
    const gCount = nA > 0 ? Math.max(ahead && pawns === 3 ? Math.min(nA, 1) : 0, Math.round(nA * ratio)) : 0;
    const pool = sampleAnalysed(`ladder:${pawns}`, Math.min(gCount, 6));
    keep(pool.map((f) => f.id));
    const winRatio = ahead ? (pawns === 3 ? 0.74 : pawns === 5 ? 0.85 : 0.93) : (pawns === -3 ? 0.08 : pawns === -5 ? 0.04 : 0.02);
    const drawRatio = ahead ? (pawns === 3 ? 0.09 : pawns === 5 ? 0.06 : 0.04) : (pawns === -3 ? 0.12 : pawns === -5 ? 0.07 : 0.03);
    const w = Math.round(gCount * winRatio);
    const d = Math.min(gCount - w, Math.round(gCount * drawRatio));
    const l = Math.max(0, gCount - w - d);
    return {
      pawns,
      label: ahead ? `+${pawns} pawns ahead` : `${pawns} pawns behind`,
      games: gCount,
      wins: w,
      draws: d,
      losses: l,
      win_rate: gCount > 0 ? w / gCount : 0,
      save_rate: gCount > 0 ? (w + d) / gCount : 0,
      score_rate: gCount > 0 ? (w + 0.5 * d) / gCount : 0,
      examples: pool.map((f, idx) => ({
        game_id: f.id,
        ply: 21 + idx * 4,
        san: ahead ? ['Qd4', 'Rxd7', 'Qh5', 'Nxf7', 'Be6', 'Re1'][idx % 6]! : ['Kf1', 'Rg8', 'Qf6', 'Kh7', 'Rd1', 'Bb7'][idx % 6]!,
        outcome: ahead ? (idx === 0 && l > 0 ? 'loss' : 'win') : (idx === 0 && w + d > 0 ? 'draw' : 'loss'),
        eval_pawns: ahead ? pawns + 0.4 : pawns - 0.5,
        fen_after: null,
        color: f.color,
        started_at: f.t,
      })),
    };
  };

  const conversion_ladder: ConversionLadder = nA > 0
    ? {
        ahead: [mkLadderRung(3, 0.52), mkLadderRung(5, 0.34), mkLadderRung(8, 0.19)],
        behind: [mkLadderRung(-3, 0.41), mkLadderRung(-5, 0.27), mkLadderRung(-8, 0.14)],
      }
    : { ahead: [], behind: [] };

  const tactics_motifs: TacticsMotifRow[] = nA >= 3
    ? [
        { id: 'fork', label: 'Fork', found: Math.max(1, Math.round(nA * 0.22)), missed: Math.max(1, Math.round(nA * 0.18)), allowed: Math.max(1, Math.round(nA * 0.14)) },
        { id: 'hanging_piece', label: 'Hanging piece', found: Math.max(1, Math.round(nA * 0.16)), missed: Math.max(1, Math.round(nA * 0.1)), allowed: Math.max(1, Math.round(nA * 0.24)) },
        { id: 'pin_absolute', label: 'Absolute pin', found: Math.max(1, Math.round(nA * 0.18)), missed: Math.max(0, Math.round(nA * 0.09)), allowed: Math.max(0, Math.round(nA * 0.08)) },
        { id: 'back_rank_threat', label: 'Back-rank threat', found: Math.max(0, Math.round(nA * 0.08)), missed: Math.max(0, Math.round(nA * 0.06)), allowed: Math.max(1, Math.round(nA * 0.11)) },
        { id: 'discovered_attack', label: 'Discovered attack', found: Math.max(1, Math.round(nA * 0.09)), missed: Math.max(0, Math.round(nA * 0.07)), allowed: Math.max(0, Math.round(nA * 0.05)) },
      ].map((m, idx) => {
        const exGames = sampleAnalysed(`motif:${m.id}`, 3);
        keep(exGames.map((f) => f.id));
        const opp = m.found + m.missed;
        return {
          ...m,
          total: m.found + m.missed + m.allowed,
          find_rate: opp > 0 ? m.found / opp : null,
          examples: exGames.map((f, j) => ({
            game_id: f.id,
            ply: 15 + idx * 2 + j * 4,
            san: ['Nc7+', 'Bxf7+', 'Qd4', 'Rd8+', 'Ne5'][idx % 5]!,
            outcome: (j === 0 && m.missed > 0 ? 'missed' : j === 1 && m.allowed > 0 ? 'allowed' : 'found') as 'found' | 'missed' | 'allowed',
            ep_loss: j === 2 ? 0.01 : 0.21,
            started_at: f.t,
          })),
        };
      })
    : [];

  const game_bands: GameQualityBand[] = nA > 0
    ? (() => {
        const spotless = Math.round(nA * 0.18);
        const clean = Math.round(nA * 0.24);
        const thrown = Math.round(nA * 0.16);
        const hadBlunder = Math.max(0, nA - spotless - clean - thrown);
        const specs: { id: GameQualityBand['id']; label: string; description: string; count: number; wr: number }[] = [
          { id: 'spotless', label: 'Spotless', description: '0 mistakes, misses or blunders', count: spotless, wr: 0.85 },
          { id: 'clean', label: 'Clean', description: 'No blunders and at most 1 mistake', count: clean, wr: 0.68 },
          { id: 'had_blunder', label: 'Had a blunder', description: 'One or more blunders (or multiple mistakes)', count: hadBlunder, wr: 0.34 },
          { id: 'thrown_by_one_move', label: 'Thrown by one move', description: 'Single decisive blunder turned an equal or winning game', count: thrown, wr: 0.0 },
        ];
        return specs.map((sp) => {
          const ex = sampleAnalysed(`band:${sp.id}`, Math.min(sp.count, 4));
          keep(ex.map((f) => f.id));
          const w = Math.round(sp.count * sp.wr);
          const d = sp.id === 'thrown_by_one_move' ? Math.round(sp.count * 0.2) : Math.round((sp.count - w) * 0.15);
          const l = Math.max(0, sp.count - w - d);
          return {
            id: sp.id,
            label: sp.label,
            description: sp.description,
            games: sp.count,
            share: sp.count / nA,
            wins: w,
            draws: d,
            losses: l,
            example_ids: ex.map((f) => f.id),
          };
        });
      })()
    : [];

  const plus3 = conversion_ladder.ahead[0];
  const cohort: CohortBenchmark | null = nA > 0
    ? {
        version: 'openply-cohort-v1',
        band_id: band.id,
        band_label: band.label,
        player_rating: medianRating,
        rating_estimated: medianRating == null,
        metrics: [
          {
            id: 'accuracy',
            label: 'Accuracy',
            player_value: meanAcc != null ? Math.round(meanAcc * 100) / 100 : null,
            cohort_value: band.acc,
            delta: meanAcc != null ? Math.round((meanAcc - band.acc) * 100) / 100 : null,
            higher_is_better: true,
            unit: 'percent',
            sample_n: nA,
            status: meanAcc == null || nA < 5 ? 'insufficient_data' : meanAcc - band.acc > 1.5 ? 'above' : meanAcc - band.acc < -1.5 ? 'below' : 'on_par',
          },
          {
            id: 'blunder_rate',
            label: 'Blunders / game',
            player_value: 1.45,
            cohort_value: band.blunders,
            delta: Math.round((1.45 - band.blunders) * 100) / 100,
            higher_is_better: false,
            unit: 'per_game',
            sample_n: nA,
            status: nA < 5 ? 'insufficient_data' : 1.45 - band.blunders < -0.2 ? 'above' : 1.45 - band.blunders > 0.2 ? 'below' : 'on_par',
          },
          {
            id: 'conversion',
            label: 'Conversion (+3)',
            player_value: plus3 && plus3.games > 0 ? Math.round(plus3.win_rate * 10000) / 100 : null,
            cohort_value: band.conv,
            delta: plus3 && plus3.games > 0 ? Math.round((plus3.win_rate * 100 - band.conv) * 100) / 100 : null,
            higher_is_better: true,
            unit: 'percent',
            sample_n: plus3?.games ?? 0,
            status: !plus3 || plus3.games < 5 ? 'insufficient_data' : plus3.win_rate * 100 - band.conv > 4 ? 'above' : plus3.win_rate * 100 - band.conv < -4 ? 'below' : 'on_par',
          },
          {
            id: 'clock_trouble',
            label: 'Clock trouble',
            player_value: 34.0,
            cohort_value: band.clock,
            delta: Math.round((34.0 - band.clock) * 100) / 100,
            higher_is_better: false,
            unit: 'percent',
            sample_n: nA,
            status: nA < 5 ? 'insufficient_data' : 34.0 - band.clock < -4 ? 'above' : 34.0 - band.clock > 4 ? 'below' : 'on_par',
          },
        ],
      }
    : null;

  const skill_profile: SkillProfile | null = nA >= 5
    ? (() => {
        const provisional = nA < MIN_N;
        const axis = (id: SkillProfile['axes'][number]['id'], label: string, scoreVal: number, sampleN: number, unitLabel: string, detail: string) => ({
          id,
          label,
          score: scoreVal,
          estimated_elo: Math.round(600 + scoreVal * 18),
          cohort_score: peerScore,
          provisional: provisional || sampleN < MIN_N,
          sample_n: sampleN,
          sample_unit: unitLabel,
          detail,
        });
        const axes = [
          axis('openings', 'Openings', Math.min(95, Math.round((phaseAccuracy(86.4) - 22) * 10) / 10), nA, 'games', `${phaseAccuracy(86.4).toFixed(1)}% mean opening accuracy`),
          axis('tactics', 'Tactics', 54.0, nA, 'games', `55% tactics found · ${phaseAccuracy(78.2).toFixed(1)}% middlegame acc`),
          axis('blunder_control', 'Blunder Control', 46.5, nA, 'games', `1.45 blunders/game`),
          axis('conversion', 'Conversion', 43.0, plus3?.games ?? 0, 'winning games', plus3 ? `${Math.round(plus3.score_rate * 100)}% scored from +3 (${plus3.wins}W-${plus3.draws}D-${plus3.losses}L)` : 'No winning positions yet'),
          axis('clock', 'Clock', 39.5, nA, 'timed games', `34% scramble games · ${Math.round(losses * 0.28)} of ${losses} losses on time`),
        ];
        const overallScore = Math.round((axes.reduce((a, x) => a + (x.score ?? 0), 0) / axes.length) * 10) / 10;
        return {
          provisional,
          games_analysed: nA,
          established_threshold: MIN_N,
          overall_score: overallScore,
          overall_elo: Math.round(600 + overallScore * 18),
          axes,
        };
      })()
    : null;

  const coach_brief: CoachBrief | null = nA > 0
    ? nA < 5
      ? {
          headline: `Provisional coach brief (${nA}/${MIN_N} games)`,
          narrative: `Early snapshot from ${nA} analysed ${nA === 1 ? 'game' : 'games'}${meanAcc != null ? ` averaging ${meanAcc.toFixed(1)}% accuracy` : ''}. Analyse ${5 - nA} more ${5 - nA === 1 ? 'game' : 'games'} to unlock your provisional 5-axis Skill Profile and peer benchmark, and ${MIN_N - nA} more for statistically established findings.`,
          provisional: true,
          top_strength: null,
          top_bottleneck: null,
          next_focus: `Analyse ${5 - nA} more games to unlock your 5-axis profile`,
        }
      : {
          headline: nA < MIN_N ? `Provisional coach brief (${nA}/${MIN_N} games)` : 'Coach brief',
          narrative: `${nA < MIN_N ? `From a provisional sample of ${nA} analysed games` : `Across ${nA} analysed games`} (${meanAcc != null ? `${meanAcc.toFixed(1)}% accuracy, ` : ''}vs typical ${band.label}s), your strongest axis is Openings (${Math.round(skill_profile!.axes[0]!.score ?? 64)}/100, ~${skill_profile!.axes[0]!.estimated_elo} est.). ${focus[0] ? `Your top bottleneck is "${focus[0].headline}"${focus[0].rating_points ? ` (about +${Math.round(focus[0].rating_points)} rating upside)` : ''}, with Clock trailing at 40/100.` : 'Your main room to grow is Clock (40/100).'} Next focus: ${focus[0]?.action.split('. ')[0] ?? 'Tighten pre-move blunder checks and clock pacing'}.`,
          provisional: nA < MIN_N,
          top_strength: `Openings (${Math.round(skill_profile!.axes[0]!.score ?? 64)}/100)`,
          top_bottleneck: focus[0] ? `${focus[0].headline}${focus[0].rating_points ? ` (~+${Math.round(focus[0].rating_points)} rating)` : ''}` : 'Clock (40/100)',
          next_focus: focus[0]?.action.split('. ')[0] ?? 'Tighten pre-move blunder checks and clock pacing',
        }
    : null;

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
      previous_accuracy: previous.length === 20 ? avg(previous) : null,
      first_game_at: dates.length ? Math.min(...dates) : null,
      last_game_at: dates.length ? Math.max(...dates) : null,
    },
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
              { cause: 'mate', label: 'Allowed a forced mate', count: Math.round(nA * 0.32), share: 0.16 },
              { cause: 'miscounted_exchange', label: 'Miscounted an exchange', count: Math.round(nA * 0.26), share: 0.13 },
              { cause: 'allowed_fork', label: 'Allowed a fork', count: Math.round(nA * 0.2), share: 0.1 },
              { cause: 'combination', label: 'Missed a tactical sequence', count: Math.round(nA * 0.16), share: 0.08 },
              { cause: 'endgame_technique', label: 'Endgame technique', count: Math.round(nA * 0.12), share: 0.06 },
              { cause: 'pin_or_skewer', label: 'Fell for a pin or skewer', count: Math.round(nA * 0.08), share: 0.04 },
              { cause: 'other', label: 'Other', count: Math.round(nA * 0.02), share: 0.01 },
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
        winning_games: winningGames,
        winning_won: winningWon,
        winning_drawn: winningDrawn,
        winning_lost: winningLost,
        winning_score: winningWon + winningDrawn / 2,
        winning_expected_points: nA > 0 ? winningGames * 0.86 : null,
        losing_games: losingGames,
        losing_saved_points: Math.round(nA * 0.06),
        losing_expected_points: nA > 0 ? losingGames * 0.13 : null,
      },
    },
    games: briefs,
  };
}
