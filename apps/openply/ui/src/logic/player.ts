import { Chess } from 'chess.js';
import type { AppSource, LibraryRow } from '../data/appTypes';
import type { Color, Game, GameResult, Player } from '../data/types';
import { repertoireKey } from './practiceRepertoire';

export type PlayerPlatform = 'chesscom' | 'lichess' | 'otb' | 'unknown';

export interface PlayerIdentity {
  platform: PlayerPlatform;
  username: string;
}

export const PLAYER_SAMPLE_SIZE = 100;
export const PLAYER_OPENING_PLIES = 12;

type Outcome = 'win' | 'draw' | 'loss' | 'unfinished';

interface RecordCounts {
  win: number;
  draw: number;
  loss: number;
  unfinished: number;
}

interface PlayerGame {
  row: LibraryRow;
  player: Player;
  color: Color;
  outcome: Outcome;
}

interface PlayerOpening {
  color: Color;
  name: string;
  games: number;
  exampleId: string;
}

interface RecurringPosition {
  id: string;
  ply: number;
  fen: string;
  games: number;
  color: Color;
  replies: { san: string; games: number }[];
}

export function isPlayerPlatform(platform: string): platform is PlayerPlatform {
  return platform === 'chesscom' || platform === 'lichess' || platform === 'otb' || platform === 'unknown';
}

function nameKey(name: string | undefined): string | undefined {
  return name?.trim().toLowerCase();
}

/** Exact player identity. A library search also returns names containing the search string. */
function playerColor(game: Pick<Game, 'platform'> & { white?: Player; black?: Player }, who: PlayerIdentity): Color | null {
  if (game.platform !== who.platform) return null;
  const white = nameKey(game.white?.name) === nameKey(who.username);
  const black = nameKey(game.black?.name) === nameKey(who.username);
  return white === black ? null : white ? 'w' : 'b';
}

function outcome(result: GameResult | string, color: Color): Outcome {
  if (result === '1/2-1/2') return 'draw';
  if (result !== '1-0' && result !== '0-1') return 'unfinished';
  return (result === '1-0') === (color === 'w') ? 'win' : 'loss';
}

function emptyRecord(): RecordCounts {
  return { win: 0, draw: 0, loss: 0, unfinished: 0 };
}

export function playerReport(rows: readonly LibraryRow[], who: PlayerIdentity) {
  const games: PlayerGame[] = [];
  const headToHead = emptyRecord();
  const colors = { w: emptyRecord(), b: emptyRecord() };
  const speeds = new Map<string, RecordCounts>();
  const openings = new Map<string, PlayerOpening>();

  for (const row of rows) {
    const color = playerColor(row, who);
    if (!color) continue;
    const player = color === 'w' ? row.white : row.black;
    if (!player) continue;
    const result = outcome(row.result, color);
    games.push({ row, player, color, outcome: result });
    colors[color][result]++;

    const speed = row.speed ?? 'unknown';
    const split = speeds.get(speed) ?? emptyRecord();
    split[result]++;
    speeds.set(speed, split);

    const opposing = color === 'w' ? 'black' : 'white';
    const ownerSide = row.owner_side ?? (row.user_color === 'w' ? 'white' : row.user_color === 'b' ? 'black' : 'neither');
    if (ownerSide === opposing) headToHead[outcome(row.result, color === 'w' ? 'b' : 'w')]++;

    if (row.opening?.name) {
      const key = `${color}|${row.opening.name}`;
      const line = openings.get(key) ?? { color, name: row.opening.name, games: 0, exampleId: row.id };
      line.games++;
      openings.set(key, line);
    }
  }

  return {
    games,
    headToHead,
    colors,
    speeds: [...speeds].sort(([a], [b]) => a.localeCompare(b)),
    player: games[0]?.player,
    recent: games.filter(({ row, outcome }) => row.started_at != null && outcome !== 'unfinished').slice(0, 10),
    openings: [...openings.values()].sort((a, b) => b.games - a.games || a.name.localeCompare(b.name)),
  };
}

export async function readPlayerArchive(
  source: Pick<AppSource, 'listLibrary' | 'getGame'>,
  who: PlayerIdentity,
  signal: AbortSignal,
) {
  const rows = await source.listLibrary({ platform: who.platform, player: who.username, sort: 'newest_first', exclude_tag: 'practice' });
  const report = playerReport(rows, who);
  const candidates = report.games.slice(0, PLAYER_SAMPLE_SIZE);
  const sample: Game[] = [];
  let readFailures = 0;
  for (let offset = 0; offset < candidates.length; offset += 8) {
    signal.throwIfAborted();
    const results = await Promise.allSettled(candidates.slice(offset, offset + 8).map(({ row }) => source.getGame(row.id)));
    for (const result of results) {
      if (result.status === 'fulfilled') sample.push(result.value);
      else readFailures++;
    }
  }
  signal.throwIfAborted();
  return { ...report, sample, readFailures };
}

const startFen = new Chess().fen();
const startKey = repertoireKey(startFen);

export function recurringPlayerPositions(games: readonly Game[], who: PlayerIdentity): RecurringPosition[] {
  const counts = new Map<string, { position: RecurringPosition; moves: Map<string, number> }>();
  for (const game of games) {
    const color = playerColor(game, who);
    if (!color) continue;
    const seen = new Set<string>();
    for (const [index, move] of game.moves.slice(0, PLAYER_OPENING_PLIES).entries()) {
      const fen = (index === 0 ? game.initial_fen : game.moves[index - 1]?.fen_after) || startFen;
      const key = repertoireKey(fen);
      if (key === startKey || seen.has(key) || key.split(' ')[1] !== color) continue;
      seen.add(key);
      const entry = counts.get(key) ?? { position: { id: game.id, ply: index, fen, games: 0, color, replies: [] }, moves: new Map() };
      entry.position.games++;
      entry.moves.set(move.san, (entry.moves.get(move.san) ?? 0) + 1);
      counts.set(key, entry);
    }
  }
  return [...counts.values()]
    .filter(({ position }) => position.games > 1)
    .map(({ position, moves }) => ({
      ...position,
      replies: [...moves].map(([san, games]) => ({ san, games })).sort((a, b) => b.games - a.games || a.san.localeCompare(b.san)),
    }))
    .sort((a, b) => b.games - a.games || a.ply - b.ply || a.fen.localeCompare(b.fen));
}

export function buildOpponentPrep(games: readonly Game[], who: PlayerIdentity, ourColor: Color) {
  const theirColor = ourColor === 'w' ? 'b' : 'w';
  const pgns: string[] = [];
  const prefixes = new Map<string, number>();
  for (const game of games) {
    if (playerColor(game, who) !== theirColor || game.result === '*' || game.moves.length < 2) continue;
    try {
      const board = new Chess(game.initial_fen || undefined);
      if (repertoireKey(board.fen()) !== startKey) continue;
      for (const move of game.moves.slice(0, PLAYER_OPENING_PLIES)) {
        const { uci } = move;
        board.move({ from: uci.slice(0, 2), to: uci.slice(2, 4), promotion: uci[4] });
      }
      board.setHeader('Event', 'Opponent preparation');
      board.setHeader('Result', game.result);
      pgns.push(board.pgn());
      const prefix = board.history().slice(0, 6).join(' ');
      prefixes.set(prefix, (prefixes.get(prefix) ?? 0) + 1);
    } catch {
      // A damaged or non-standard game cannot supply moves for a standard opening drill.
    }
  }
  return {
    games: pgns.length,
    pgn: pgns.join('\n\n'),
    lines: [...prefixes].map(([moves, games]) => ({ moves, games })).sort((a, b) => b.games - a.games || a.moves.localeCompare(b.moves)),
  };
}
