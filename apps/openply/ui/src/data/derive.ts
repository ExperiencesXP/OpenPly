/**
 * Turns the design fixture (design/fixtures/game-N.json, Lichess game + Stockfish evals) into the
 * wire types of the Rust crates. This is FixtureSource-only code: with the Tauri source the same
 * shapes arrive from the backend and none of this runs.
 */
import {
  aggregateAccuracy,
  chesscomAccuracy,
  lichessMoveAccuracy,
  volatilityWeights,
  type MoveAcc,
} from '../logic/accuracy';
import { Chess } from 'chess.js';
import { scoreToEp, scoreToWinPct, toWhitePov } from '../logic/evalmath';
import { pieceMaterial } from './chessutil';
import type {
  AccuracyReport,
  BlunderCause,
  Color,
  Game,
  GameAnalysis,
  GameResult,
  MoveClass,
  MoveRecord,
  Phase,
  PlyAnalysis,
  PlyPosition,
  Pressure,
  Score,
  SideAccuracy,
  Speed,
} from './types';

export interface FixtureLine {
  uci: string;
  cp: number | null;
  mate: number | null;
  pvSan: string[];
  pvUci?: string[];
}

export interface FixturePly {
  ply: number;
  moveNumber: number;
  color: Color;
  san: string;
  uci: string;
  fenBefore: string;
  fenAfter: string;
  clockMs: number | null;
  thinkMs: number | null;
  evalBefore: { cp: number | null; mate: number | null };
  evalAfter: { cp: number | null; mate: number | null };
  epLoss: number;
  best: { uci: string; pvSan: string[]; pvUci: string[] };
  lines: FixtureLine[];
  class: MoveClass;
  sacrifice: boolean;
  legalMoves: number;
}

export interface Fixture {
  headers: Record<string, string>;
  accuracy: { method: string; white: number; black: number };
  keyPlies: number[];
  plies: FixturePly[];
}

/** Replays a SAN line from `fen` to recover its UCI moves (fixtures only carry SAN for lines). */
export function sanToUci(fen: string, san: string[], fallback: string): string[] {
  const chess = new Chess(fen);
  const out: string[] = [];
  for (const s of san) {
    try {
      const m = chess.move(s);
      out.push(`${m.from}${m.to}${m.promotion ?? ''}`);
    } catch {
      break;
    }
  }
  return out.length > 0 ? out : [fallback];
}

function toScore(e: { cp: number | null; mate: number | null }): Score {
  if (e.mate != null) return { kind: 'mate', value: e.mate };
  return { kind: 'cp', value: e.cp ?? 0 };
}

function parseSpeed(event: string | undefined): Speed | null {
  const e = (event ?? '').toLowerCase();
  for (const s of ['ultrabullet', 'bullet', 'blitz', 'rapid', 'classical', 'correspondence'] as const) {
    if (e.includes(s)) return s;
  }
  return null;
}

function parseResult(r: string | undefined): GameResult {
  return r === '1-0' || r === '0-1' || r === '1/2-1/2' ? r : '*';
}

export function pressureFor(clockMs: number | null, incrementMs: number): Pressure | null {
  if (clockMs == null) return null;
  const scrambleFloor = Math.max(10_000, Math.min(10 * incrementMs, 15_000));
  if (clockMs <= 3_000) return 'forced';
  if (clockMs <= scrambleFloor) return 'scramble';
  if (clockMs <= 60_000) return 'low';
  return clockMs <= 180_000 ? 'moderate' : 'comfortable';
}

function buildGame(fx: Fixture, id: string, user: string | null): Game {
  const h = fx.headers;
  const [baseStr, incStr] = (h['TimeControl'] ?? '0+0').split('+');
  const initial = Number(baseStr) * 1000 || 0;
  const inc = Number(incStr) * 1000 || 0;
  const moves: MoveRecord[] = fx.plies.map((p) => ({
    ply: p.ply,
    san: p.san,
    uci: p.uci,
    fen_after: p.fenAfter,
    clock_ms: p.clockMs,
    think_ms: p.thinkMs,
  }));
  const lastBook = [...fx.plies].reverse().find((p) => p.class === 'book');
  return {
    id,
    platform: (h['Site'] ?? '').includes('lichess') ? 'lichess' : 'chesscom',
    external_id: h['GameId'] ?? null,
    url: h['Site'] ?? null,
    white: { name: h['White'] ?? 'White', rating: Number(h['WhiteElo']) || null, title: null },
    black: { name: h['Black'] ?? 'Black', rating: Number(h['BlackElo']) || null, title: null },
    user_color: user ? (h['White'] === user ? 'w' : h['Black'] === user ? 'b' : null) : null,
    result: parseResult(h['Result']),
    termination: h['Termination'] ?? null,
    time_control: {
      raw: h['TimeControl'] ?? '',
      initial_ms: initial,
      increment_ms: inc,
      delay_ms: 0,
      delay_kind: inc > 0 ? 'fischer' : 'none',
      periods: [],
      daily_seconds_per_move: null,
      speed: parseSpeed(h['Event']),
      speed_origin: 'platform',
    },
    rated: (h['Event'] ?? '').toLowerCase().includes('rated') ? true : null,
    started_at: null,
    initial_fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
    moves,
    opening: h['Opening']
      ? { eco: h['ECO'] ?? null, name: h['Opening'], book_plies: lastBook?.ply ?? null }
      : null,
  };
}

function causeFor(p: FixturePly, next: FixturePly | undefined, cls: MoveClass): BlunderCause | null {
  if (cls !== 'blunder' && cls !== 'mistake' && cls !== 'miss') return null;
  const after = toScore(p.evalAfter);
  if (after.kind === 'mate') return 'mate';
  if (next && /x/.test(next.san)) {
    const toSq = p.uci.slice(2, 4);
    if (next.uci.slice(2, 4) === toSq) return 'hung_piece';
    return 'one_move_tactic';
  }
  if (pieceMaterial(p.fenAfter) <= 13) return 'endgame_technique';
  return 'other';
}

function phaseStarts(fx: Fixture): [number | null, number | null] {
  const lastBook = [...fx.plies].reverse().find((p) => p.class === 'book')?.ply ?? 0;
  const mid = Math.min(fx.plies.length, Math.max(lastBook + 1, 11));
  let end: number | null = null;
  for (const p of fx.plies) {
    if (p.ply > mid && pieceMaterial(p.fenAfter) <= 13) {
      end = p.ply;
      break;
    }
  }
  return [mid <= fx.plies.length ? mid : null, end];
}

function phaseOf(ply: number, starts: [number | null, number | null]): Phase {
  if (starts[1] != null && ply >= starts[1]) return 'endgame';
  if (starts[0] != null && ply >= starts[0]) return 'middlegame';
  return 'opening';
}

/**
 * Lichess accuracy of one side. The volatility windows are computed inside each phase, like
 * `range_samples` in openply-analysis/accuracy.rs.
 */
function lichessSide(plies: PlyAnalysis[], wins: number[], color: Color): SideAccuracy {
  const range = (lo: number, hi: number): number | null => {
    const weights = volatilityWeights(wins.slice(lo, hi + 1));
    const moves = plies.slice(lo, hi).map((p, i): MoveAcc => ({
      color: p.color,
      acc: p.move_accuracy,
      excluded: p.class === 'forced',
      weight: weights[i] ?? 0,
    }));
    return aggregateAccuracy(moves.filter((m) => m.color === color));
  };
  const by = (ph: Phase) => {
    const lo = plies.findIndex((p) => p.phase === ph);
    return lo < 0 ? null : range(lo, plies.findLastIndex((p) => p.phase === ph) + 1);
  };
  return {
    overall: range(0, plies.length),
    opening: by('opening'),
    middlegame: by('middlegame'),
    endgame: by('endgame'),
  };
}

export function accuracyReports(plies: PlyAnalysis[]): { lichess: AccuracyReport; ep: AccuracyReport } {
  // White-POV win percent sequence: start + after each ply.
  const wins: number[] = [];
  const first = plies[0];
  if (first) wins.push(scoreToWinPct(toWhitePov(first.score_before, first.color)));
  for (const p of plies) wins.push(scoreToWinPct(toWhitePov(p.score_after, p.color)));
  const chesscom = (color: Color): SideAccuracy => {
    const mine = plies.filter((p) => p.color === color);
    const by = (ph: Phase) => chesscomAccuracy(mine.filter((p) => p.phase === ph));
    return { overall: chesscomAccuracy(mine), opening: by('opening'), middlegame: by('middlegame'), endgame: by('endgame') };
  };
  return {
    lichess: { method: 'lichess', white: lichessSide(plies, wins, 'w'), black: lichessSide(plies, wins, 'b') },
    ep: { method: 'chess_com_style', white: chesscom('w'), black: chesscom('b') },
  };
}

/** Documented estimate: anchor on the player's rating, move by accuracy against a 62 baseline. */
export function estimateRating(rating: number | null, accuracy: number | null): number | null {
  if (rating == null || accuracy == null) return null;
  const est = rating + (accuracy - 62) * 14;
  return Math.max(400, Math.min(3200, Math.round(est / 10) * 10));
}

export function buildFromFixture(
  fx: Fixture,
  id: string,
  user: string | null = null,
): { game: Game; analysis: GameAnalysis; positions: PlyPosition[] } {
  const game = buildGame(fx, id, user);
  const starts = phaseStarts(fx);
  const inc = game.time_control.increment_ms;
  const plies: PlyAnalysis[] = fx.plies.map((p, i) => {
    const before = toScore(p.evalBefore);
    const after = toScore(p.evalAfter);
    const wb = scoreToWinPct(before);
    const wa = scoreToWinPct(after);
    const bestLine = p.lines[0];
    const ifBest = bestLine ? scoreToEp(toScore(bestLine)) : null;
    const next = fx.plies[i + 1];
    return {
      ply: p.ply,
      color: p.color,
      san: p.san,
      uci: p.uci,
      phase: phaseOf(p.ply, starts),
      score_before: before,
      score_after: after,
      ep_before: wb / 100,
      ep_after: wa / 100,
      ep_loss: p.epLoss,
      class: p.class,
      overridden_band: null,
      turning_point: p.epLoss >= 0.2 && wb >= 40,
      best_uci: p.best.uci,
      best_pv: p.best.pvUci,
      ep_if_best: ifBest,
      think_ms: p.thinkMs,
      pressure: pressureFor(p.clockMs, inc),
      motifs: [],
      blunder_cause: p.class === 'blunder' ? causeFor(p, next, p.class) : null,
      error_cause: causeFor(p, next, p.class),
      move_accuracy: lichessMoveAccuracy(wb, wa),
    };
  });
  const reports = accuracyReports(plies);
  const ratings = {
    white: estimateRating(game.white.rating, reports.lichess.white.overall),
    black: estimateRating(game.black.rating, reports.lichess.black.overall),
    method: 'acc-anchored-v0 (design fixture estimate)',
  };
  const analysis: GameAnalysis = {
    game_id: id,
    grading: {
      white_rating: game.white.rating,
      black_rating: game.black.rating,
      rules_version: 'fixture-approx',
    },
    status: 'complete',
    depth: 0,
    plies,
    accuracy: reports.lichess,
    alt_accuracy: reports.ep,
    ratings,
    phase_starts: starts,
    created_at: 0,
  };
  const positions: PlyPosition[] = fx.plies.map((p) => ({
    ply: p.ply,
    fen_before: p.fenBefore,
    fen_after: p.fenAfter,
    lines: p.lines.map((l) => ({
      uci: l.uci,
      score: toScore(l),
      pv_san: l.pvSan,
      pv: l.pvUci ?? sanToUci(p.fenBefore, l.pvSan, l.uci),
    })),
    depth: 0,
    legal_moves: p.legalMoves,
    sacrifice: p.sacrifice,
  }));
  return { game, analysis, positions };
}
