import type { LibraryRow, OwnerResult, OwnerSide, Platform } from './appTypes';
import { accuracyReports } from './derive';
import type { Game, GameAnalysis, GameResult, MoveClass, PlyAnalysis, ReviewBundle } from './types';

export const TEMPLATES = ['game-1', 'game-2', 'game-3'] as const;
/** Positions (from the start) the preview's stand-in for the Lichess cloud answers. */
export const PREVIEW_CLOUD_PLIES = 14;
export const USER = 'thibault';
export const PASS_DEPTHS = [12, 18, 24];
/** Most threads the preview's Threads setting accepts (a pretend 8-core machine). */
export const PREVIEW_MAX_THREADS = 7;

export const OPPONENTS = [
  'brile50', 'alainping', 'Revontuli82', 'subziiro98', 'knightfall77', 'e4e5fan', 'QueenGambitX', 'pawnstorm',
  'rookendgame', 'blitzbaron', 'zugzwang_zed', 'FianchettoFox', 'lazy_bishop', 'mate_in_three', 'tempo_tim', 'IsolatedPawn',
  'castle_kate', 'sicilian_sam', 'dragon_dan', 'london_larry',
];

export const OPENINGS: { eco: string; name: string }[] = [
  { eco: 'B01', name: 'Scandinavian Defense: Mieses-Kotroc Variation' },
  { eco: 'B23', name: 'Sicilian Defense: Grand Prix Attack' },
  { eco: 'B90', name: 'Sicilian Defense: Najdorf Variation' },
  { eco: 'C50', name: 'Italian Game: Giuoco Piano' },
  { eco: 'D02', name: 'Queen\u2019s Pawn Game: London System' },
  { eco: 'C00', name: 'French Defense: Exchange Variation' },
  { eco: 'E60', name: 'King\u2019s Indian Defense' },
  { eco: 'A45', name: 'Indian Defense: Normal Variation' },
  { eco: 'B12', name: 'Caro-Kann Defense: Advance Variation' },
  { eco: 'C42', name: 'Russian Game: Classical Attack' },
  { eco: 'A10', name: 'English Opening' },
  { eco: 'D35', name: 'Queen\u2019s Gambit Declined: Exchange Variation' },
];

/** Same generator everywhere so screenshots are reproducible. */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export interface PreviewGame {
  id: string;
  /** Fixture the review is built from; null for games imported in the browser (no engine). */
  template: (typeof TEMPLATES)[number] | null;
  platform: Platform;
  white: { name: string; rating: number | null; title: string | null };
  black: { name: string; rating: number | null; title: string | null };
  result: GameResult;
  startedAt: number;
  opening: { eco: string; name: string } | null;
  analysed: boolean;
  favourite: boolean;
  /** Per-game owner override ("white" | "black" | "neither" | "both"), null = auto. */
  ownerOverride?: OwnerSide | null;
  /** Imported games: the real PGN-derived record. */
  imported?: Game;
  /** Date tag as canonical `YYYY.MM.DD` (empty when unknown), for import dedupe. */
  dateTag?: string;
  /** Screenshot-derived games stay local-only, like in the desktop archive. */
  localOnly?: boolean;
  pgn?: string;
  originalPgn?: string;
}

export function matchesOwnerResult(row: LibraryRow, wanted: OwnerResult): boolean {
  const side = row.owner_side;
  if (wanted === 'both' || wanted === 'neither') return side === wanted;
  if (wanted === 'mine') return side === 'white' || side === 'black' || side === 'both';
  if (side !== 'white' && side !== 'black') return false;
  if (wanted === 'draw') return row.result === '1/2-1/2';
  if (wanted === 'win') return (side === 'white' && row.result === '1-0') || (side === 'black' && row.result === '0-1');
  return (side === 'white' && row.result === '0-1') || (side === 'black' && row.result === '1-0');
}

export type Level = 0 | 1 | 2;

const DEGRADE: Record<MoveClass, MoveClass> = {
  brilliant: 'great',
  great: 'best',
  best: 'excellent',
  excellent: 'good',
  good: 'excellent',
  book: 'book',
  inaccuracy: 'good',
  mistake: 'inaccuracy',
  miss: 'good',
  blunder: 'mistake',
  forced: 'forced',
};

export function hash(n: number): number {
  let h = (n * 2654435761) >>> 0;
  h ^= h >>> 13;
  h = Math.imul(h, 0x5bd1e995) >>> 0;
  return (h ^ (h >>> 15)) >>> 0;
}

/** A shallower pass of the same game: a share of the plies grade one step off, then converge. */
export function shallower(analysis: GameAnalysis, level: Level, salt: number): GameAnalysis {
  if (level === 0) return analysis;
  const share = level === 2 ? 26 : 10;
  const plies: PlyAnalysis[] = analysis.plies.map((p) => {
    if (hash(p.ply * 31 + salt) % 100 >= share) return p;
    const cls = DEGRADE[p.class];
    if (cls === p.class) return p;
    return { ...p, class: cls, ep_loss: p.ep_loss * 0.55, move_accuracy: Math.min(100, p.move_accuracy + 9) };
  });
  const reports = accuracyReports(plies);
  const method = analysis.accuracy.method;
  return {
    ...analysis,
    // Like the real grader: shallower than depth 18 is partial, depth 18 and up is complete.
    status: level === 2 ? 'partial' : 'complete',
    depth: PASS_DEPTHS[2 - level] ?? 12,
    plies,
    accuracy: method === 'lichess' ? reports.lichess : reports.ep,
    alt_accuracy: method === 'lichess' ? reports.ep : reports.lichess,
  };
}

export function seedPreviewGames(
  templates: readonly ReviewBundle[],
  total: number,
  favs: ReadonlySet<string>,
  now: number,
): { games: PreviewGame[]; passesDone: [string, number][] } {
  const rand = mulberry32(20261123);
  const games: PreviewGame[] = [];
  const count = total === 0 ? 0 : Math.max(3, total);
  for (let i = 0; i < count; i++) {
    const t = i % 3;
    const tpl = templates[t] as ReviewBundle;
    const userWhite = tpl.game.user_color === 'w';
    const real = i < 3;
    const opp = real
      ? (userWhite ? tpl.game.black : tpl.game.white)
      : { name: OPPONENTS[Math.floor(rand() * OPPONENTS.length)] as string, rating: null as number | null, title: null as string | null };
    const base = real ? (userWhite ? tpl.game.white.rating : tpl.game.black.rating) ?? 1750 : 1650 + Math.floor(rand() * 260);
    const oppRating = real ? opp.rating : base + Math.floor(rand() * 220) - 120;
    const me = { name: USER, rating: base, title: null };
    const them = { name: opp.name, rating: oppRating, title: i % 17 === 5 ? 'FM' : null };
    const platform: Platform = i === 3 ? 'lichess' : i === 4 ? 'chesscom' : real ? 'lichess' : rand() < 0.62 ? 'lichess' : 'chesscom';
    const opening = real ? null : (OPENINGS[Math.floor(rand() * OPENINGS.length)] as { eco: string; name: string });
    const id = real ? TEMPLATES[t] as string : `${platform}:${(0x4a00000 + i * 7919).toString(16)}${i}`;
    games.push({
      id,
      template: TEMPLATES[t] as (typeof TEMPLATES)[number],
      platform,
      white: i === 3 ? me : userWhite ? me : them,
      black: i === 3 ? me : userWhite ? them : me,
      result: tpl.game.result,
      startedAt: real ? (tpl.game.started_at ?? now - (i + 1) * 3 * 86400_000) : now - Math.round((i * 0.7 + rand() * 0.6) * 86400_000) - 3_600_000,
      opening,
      analysed: real || rand() < 0.72,
      favourite: favs.has(id),
    });
  }
  const passesDone: [string, number][] = [];
  // Real archives hold analyses of every depth: most at the maximum, some stopped at deep or fast.
  games.forEach((g, i) => {
    if (i < 3 || !g.analysed) return;
    const h = hash(i * 7 + 3) % 100;
    if (h >= 55) passesDone.push([g.id, h < 85 ? 2 : 1]);
  });
  return { games, passesDone };
}

export function readStorageJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (raw) return JSON.parse(raw) as T;
  } catch {
    /* unavailable storage: keep the in-memory value */
  }
  return fallback;
}

export function writeStorageJson(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* storage unavailable (private mode): the value lives for this session only */
  }
}

export function previewParam(name: string): string {
  return typeof location === 'undefined' ? '' : new URLSearchParams(location.search).get(name) ?? '';
}
