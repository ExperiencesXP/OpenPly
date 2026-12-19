import { Chess } from 'chess.js';
import type { AppSource, LibraryRow } from '../data/appTypes';
import type { Color, Game } from '../data/types';
import { ownerSideFor, openingFromSubtitle } from './library';
import { isPlayerPlatform, type PlayerPlatform } from './player';
import { repertoireKey } from './practiceRepertoire';

/** Owned games read in full for the move statistics; the record uses every archived game. */
export const OPENING_SAMPLE_SIZE = 60;
/** Plies of each sampled game that count towards the recurring positions. */
export const OPENING_PROFILE_PLIES = 16;

type Outcome = 'win' | 'draw' | 'loss' | 'unfinished';

export interface OpeningRecord {
  win: number;
  draw: number;
  loss: number;
  unfinished: number;
}

export interface OpeningGame {
  row: LibraryRow;
  name: string;
  color: Color;
  outcome: Outcome;
  opponent: string;
}

export interface OpeningVariation {
  name: string;
  eco: string | null;
  record: OpeningRecord;
  games: number;
}

export interface OpeningOpponent {
  name: string;
  platform: PlayerPlatform;
  record: OpeningRecord;
  games: number;
}

export interface OpeningPosition {
  id: string;
  ply: number;
  fen: string;
  color: Color;
  games: number;
  replies: { san: string; games: number; score: number }[];
}

/** `"Sicilian Defense: Najdorf Variation"` -> `"Sicilian Defense"`. */
export function openingFamily(name: string): string {
  const at = name.indexOf(':');
  return (at < 0 ? name : name.slice(0, at)).trim();
}

/** The named opening of a library row (the list command may only carry it in the subtitle). */
export function rowOpeningName(row: Pick<LibraryRow, 'opening' | 'subtitle'>): string | null {
  return row.opening?.name?.trim() || openingFromSubtitle(row.subtitle ?? '');
}

/** Whether `name` is the opening `key` or one of its variations (a family covers its lines). */
export function inOpening(name: string | null | undefined, key: string): boolean {
  if (!name) return false;
  const a = name.trim().toLowerCase();
  const b = key.trim().toLowerCase();
  return a === b || a.startsWith(`${b}:`) || a.startsWith(`${b},`);
}

function outcome(result: string, color: Color): Outcome {
  if (result === '1/2-1/2') return 'draw';
  if (result !== '1-0' && result !== '0-1') return 'unfinished';
  return (result === '1-0') === (color === 'w') ? 'win' : 'loss';
}

function emptyRecord(): OpeningRecord {
  return { win: 0, draw: 0, loss: 0, unfinished: 0 };
}

/** Points per finished game, 0..1; null when nothing finished. */
export function recordScore(record: OpeningRecord): number | null {
  const finished = record.win + record.draw + record.loss;
  return finished ? (record.win + record.draw / 2) / finished : null;
}

export function recordGames(record: OpeningRecord): number {
  return record.win + record.draw + record.loss + record.unfinished;
}

function average(values: readonly number[]): number | null {
  return values.length ? values.reduce((a, b) => a + b, 0) / values.length : null;
}

/**
 * The archive owner's record in one opening. Only games with exactly one owner side count: a
 * game between two of your accounts, or one you only imported, has no "you" to score.
 */
export function openingReport(rows: readonly LibraryRow[], key: string, accountNames: ReadonlySet<string>) {
  const games: OpeningGame[] = [];
  const colors = { w: emptyRecord(), b: emptyRecord() };
  const total = emptyRecord();
  const speeds = new Map<string, OpeningRecord>();
  const variations = new Map<string, OpeningVariation>();
  const opponents = new Map<string, OpeningOpponent>();
  const accuracy: Record<Color, number[]> = { w: [], b: [] };
  const ecos = new Set<string>();
  let notYours = 0;
  let canonical: string | null = null;

  for (const row of rows) {
    const name = rowOpeningName(row);
    if (!name || !inOpening(name, key)) continue;
    if (row.origin) continue;
    if (name.trim().toLowerCase() === key.trim().toLowerCase()) canonical ??= name.trim();
    const side = ownerSideFor(row, accountNames);
    if (side !== 'white' && side !== 'black') {
      notYours++;
      continue;
    }
    const color: Color = side === 'white' ? 'w' : 'b';
    const result = outcome(row.result, color);
    const opp = color === 'w' ? row.black : row.white;
    const opponent = opp?.name?.trim() ?? '';
    games.push({ row, name: name.trim(), color, outcome: result, opponent });
    colors[color][result]++;
    total[result]++;

    const speed = row.speed ?? 'unknown';
    const split = speeds.get(speed) ?? emptyRecord();
    split[result]++;
    speeds.set(speed, split);

    const eco = row.opening?.eco ?? null;
    if (eco) ecos.add(eco);
    const variationKey = name.trim().toLowerCase();
    const variation = variations.get(variationKey) ?? { name: name.trim(), eco, record: emptyRecord(), games: 0 };
    variation.record[result]++;
    variation.games++;
    variation.eco ??= eco;
    variations.set(variationKey, variation);

    if (opponent && isPlayerPlatform(row.platform)) {
      const opponentKey = `${row.platform}|${opponent.toLowerCase()}`;
      const entry = opponents.get(opponentKey) ?? { name: opponent, platform: row.platform, record: emptyRecord(), games: 0 };
      entry.record[result]++;
      entry.games++;
      opponents.set(opponentKey, entry);
    }

    if (row.accuracy != null && Number.isFinite(row.accuracy)) accuracy[color].push(row.accuracy);
  }

  const byGames = <T extends { games: number; name: string }>(a: T, b: T) => b.games - a.games || a.name.localeCompare(b.name);
  return {
    /** The name as the archive spells it, when a game carries exactly this opening. */
    name: canonical ?? key.trim(),
    family: openingFamily(canonical ?? key),
    ecos: [...ecos].sort(),
    games,
    total,
    colors,
    notYours,
    speeds: [...speeds].sort(([a], [b]) => a.localeCompare(b)),
    accuracy: { w: average(accuracy.w), b: average(accuracy.b), analysed: accuracy.w.length + accuracy.b.length },
    variations: [...variations.values()].sort(byGames),
    opponents: [...opponents.values()].filter((o) => o.games > 1).sort(byGames).slice(0, 5),
    recent: games.filter(({ row, outcome }) => row.started_at != null && outcome !== 'unfinished').slice(0, 10),
  };
}

export type OpeningReport = ReturnType<typeof openingReport>;

/** Reads the library for one opening and the newest owned games in full for move statistics. */
export async function readOpeningArchive(
  source: Pick<AppSource, 'listLibrary' | 'getGame'>,
  key: string,
  accountNames: ReadonlySet<string>,
  signal: AbortSignal,
) {
  const rows = await source.listLibrary({ sort: 'newest_first', exclude_tag: 'practice' });
  signal.throwIfAborted();
  const report = openingReport(rows, key, accountNames);
  const candidates = report.games.slice(0, OPENING_SAMPLE_SIZE);
  const sample: { game: Game; color: Color }[] = [];
  let readFailures = 0;
  for (let offset = 0; offset < candidates.length; offset += 8) {
    signal.throwIfAborted();
    const batch = candidates.slice(offset, offset + 8);
    const results = await Promise.allSettled(batch.map(({ row }) => source.getGame(row.id)));
    results.forEach((result, index) => {
      const color = batch[index]?.color;
      if (result.status === 'fulfilled' && color) sample.push({ game: result.value, color });
      else readFailures++;
    });
  }
  signal.throwIfAborted();
  return { ...report, sample, readFailures };
}

const startFen = new Chess().fen();
const startKey = repertoireKey(startFen);

/**
 * Positions in this opening where it was your move more than once, with what you played and how
 * those games went. Transpositions meet in one position because the key ignores move counters.
 */
export function recurringOpeningPositions(sample: readonly { game: Game; color: Color }[]): OpeningPosition[] {
  const counts = new Map<string, { position: OpeningPosition; moves: Map<string, { games: number; points: number; finished: number }> }>();
  for (const { game, color } of sample) {
    const seen = new Set<string>();
    const result = outcome(game.result, color);
    for (const [index, move] of game.moves.slice(0, OPENING_PROFILE_PLIES).entries()) {
      const fen = (index === 0 ? game.initial_fen : game.moves[index - 1]?.fen_after) || startFen;
      const key = repertoireKey(fen);
      if (key === startKey || seen.has(key) || key.split(' ')[1] !== color) continue;
      seen.add(key);
      const entry = counts.get(key) ?? { position: { id: game.id, ply: index, fen, color, games: 0, replies: [] }, moves: new Map() };
      entry.position.games++;
      const stat = entry.moves.get(move.san) ?? { games: 0, points: 0, finished: 0 };
      stat.games++;
      if (result !== 'unfinished') {
        stat.finished++;
        stat.points += result === 'win' ? 1 : result === 'draw' ? 0.5 : 0;
      }
      entry.moves.set(move.san, stat);
      counts.set(key, entry);
    }
  }
  return [...counts.values()]
    .filter(({ position, moves }) => position.games > 1 && moves.size > 0)
    .map(({ position, moves }) => ({
      ...position,
      replies: [...moves]
        .map(([san, stat]) => ({ san, games: stat.games, score: stat.finished ? stat.points / stat.finished : NaN }))
        .sort((a, b) => b.games - a.games || a.san.localeCompare(b.san)),
    }))
    // Positions where you have varied your move first: those are the open questions in the line.
    .sort((a, b) => Number(b.replies.length > 1) - Number(a.replies.length > 1) || b.games - a.games || a.ply - b.ply);
}

/** Where the book names this opening: the earliest named position among the sampled games. */
export function openingBookPosition(sample: readonly { game: Game }[], key: string): { fen: string; gameId: string; ply: number } | null {
  let best: { fen: string; gameId: string; ply: number } | null = null;
  for (const { game } of sample) {
    const plies = game.opening?.book_plies;
    if (!plies || plies > game.moves.length || !inOpening(game.opening?.name, key)) continue;
    const fen = game.moves[plies - 1]?.fen_after;
    if (fen && (!best || plies < best.ply)) best = { fen, gameId: game.id, ply: plies };
  }
  return best;
}
