import { Chess } from 'chess.js';
import { describe, expect, it, vi } from 'vitest';
import type { LibraryRow } from '../data/appTypes';
import type { Game, Player } from '../data/types';
import { buildOpponentPrep, playerReport, readPlayerArchive, recurringPlayerPositions, type PlayerIdentity } from './player';
import { PracticePreviewStore } from './practicePreview';

const opponent: PlayerIdentity = { platform: 'lichess', username: 'RIVal' };
const player = (name: string): Player => ({ name, rating: null, title: null });

function game(id: string, white: string, black: string, sans: string[], result: Game['result'] = '1-0'): Game {
  const chess = new Chess();
  const initial_fen = chess.fen();
  const moves = sans.map((san, index) => {
    const move = chess.move(san);
    return { san: move.san, uci: move.lan, ply: index + 1, fen_after: move.after, clock_ms: null, think_ms: null };
  });
  return {
    id, platform: 'lichess', white: player(white), black: player(black), result, initial_fen, moves,
    external_id: null, url: null, user_color: null, termination: null, opening: null,
    time_control: {
      raw: '300+0', initial_ms: 300_000, increment_ms: 0, delay_ms: 0, delay_kind: 'none',
      periods: [], speed_origin: 'platform', speed: 'blitz', daily_seconds_per_move: null,
    },
    rated: true, started_at: 3000,
  };
}

function row(g: Game, overrides: Partial<LibraryRow> = {}): LibraryRow {
  return {
    id: g.id, title: `${g.white.name} vs ${g.black.name}`, subtitle: '', platform: g.platform,
    white: g.white, black: g.black, result: g.result, started_at: g.started_at, speed: g.time_control.speed,
    accuracy: null, analysed: false, ...overrides,
  };
}

describe('player reports', () => {
  it('uses exact platform/name and keeps owner and player records in their own perspectives', () => {
    const rows = [
      row(game('vs-me', 'Me', 'Rival', [], '1-0'), { owner_side: 'white', opening: { eco: 'B20', name: 'Sicilian' } }),
      row(game('public', 'rival', 'Somebody', [], '1/2-1/2')),
      row(game('unfinished', 'RIVAL', 'Somebody', [], '*')),
      row(game('same-name-other-platform', 'Rival', 'Somebody', []), { platform: 'chesscom' }),
      row(game('substring', 'RivalTwo', 'Somebody', [])),
      row(game('mirror', 'Rival', 'Rival', []), { owner_side: 'both' }),
    ];
    const report = playerReport(rows, opponent);
    expect(report.games.map(({ row }) => row.id)).toEqual(['vs-me', 'public', 'unfinished']);
    expect(report.headToHead).toEqual({ win: 1, draw: 0, loss: 0, unfinished: 0 });
    expect(report.colors.b.loss).toBe(1);
    expect(report.colors.w).toEqual({ win: 0, draw: 1, loss: 0, unfinished: 1 });
    expect(report.speeds).toEqual([['blitz', { win: 0, draw: 1, loss: 1, unfinished: 1 }]]);
    expect(report.recent.map(({ row }) => row.id)).toEqual(['vs-me', 'public']);
    expect(report.openings).toEqual([{ name: 'Sicilian', color: 'b', games: 1, exampleId: 'vs-me' }]);
  });

  it('keeps archive totals when a sample game cannot be opened', async () => {
    const available = game('available', 'Rival', 'Other', ['e4', 'e5']);
    const missing = row(game('missing', 'Other', 'Rival', []));
    const getGame = vi.fn(async (id: string) => {
      if (id === available.id) return available;
      throw new Error('Removed during read');
    });
    const listLibrary = vi.fn(async () => [row(available), missing]);
    const report = await readPlayerArchive({ listLibrary, getGame }, opponent, new AbortController().signal);
    expect(listLibrary).toHaveBeenCalledWith({ player: 'RIVal', platform: 'lichess', sort: 'newest_first', exclude_tag: 'practice' });
    expect(report.games).toHaveLength(2);
    expect(report.sample).toEqual([available]);
    expect(report.readFailures).toBe(1);
  });

  it('groups repeat positions by position and counts a game only once', () => {
    const a = game('a', 'Rival', 'One', ['e4', 'e5', 'Nf3', 'Nf6', 'Ng1', 'Ng8', 'Nc3']);
    const b = game('b', 'Rival', 'Two', ['e4', 'e5', 'Bc4']);
    const positions = recurringPlayerPositions([a, b], opponent);
    expect(positions).toHaveLength(1);
    expect(positions[0]).toMatchObject({
      id: 'a', ply: 2, color: 'w', games: 2,
      replies: [{ san: 'Bc4', games: 1 }, { san: 'Nf3', games: 1 }],
    });
  });
});

describe('opponent preparation', () => {
  it('uses completed games of the requested side and imports games with their original frequencies', async () => {
    const prep = buildOpponentPrep([
      game('a', 'One', 'Rival', ['e4', 'c5', 'Nf3']),
      game('b', 'Two', 'Rival', ['e4', 'c5', 'Nf3'], '0-1'),
      game('c', 'Three', 'Rival', ['e4', 'e5'], '1/2-1/2'),
      game('wrong-side', 'Rival', 'Four', ['e4', 'e5']),
      game('unfinished', 'Five', 'Rival', ['e4', 'e5'], '*'),
    ], opponent, 'w');
    expect(prep.games).toBe(3);
    expect(prep.lines).toEqual([{ moves: 'e4 c5 Nf3', games: 2 }, { moves: 'e4 e5', games: 1 }]);

    const preview = new PracticePreviewStore(async () => []);
    const repertoire = await preview.practiceImportRepertoire('Opponent prep', 'w', prep.pgn, 12);
    const replies = repertoire.positions.find((position) => position.fen.includes(' b '))?.moves;
    expect(replies?.map(({ san, games }) => [san, games])).toEqual([['c5', 2], ['e5', 1]]);
    expect((await preview.practiceRepertoires()).map(({ id }) => id)).toEqual([repertoire.id]);
  });
});
