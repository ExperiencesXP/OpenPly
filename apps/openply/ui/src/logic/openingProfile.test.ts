import { Chess } from 'chess.js';
import { describe, expect, it, vi } from 'vitest';
import type { LibraryRow } from '../data/appTypes';
import type { Game, Player } from '../data/types';
import {
  inOpening, openingBookPosition, openingFamily, openingReport, readOpeningArchive, recordScore, recurringOpeningPositions,
} from './openingProfile';

const player = (name: string): Player => ({ name, rating: null, title: null });
const me = new Set(['me']);

function game(id: string, white: string, black: string, sans: string[], result: Game['result'] = '1-0', opening: Game['opening'] = null): Game {
  const chess = new Chess();
  const initial_fen = chess.fen();
  const moves = sans.map((san, index) => {
    const move = chess.move(san);
    return { san: move.san, uci: move.lan, ply: index + 1, fen_after: move.after, clock_ms: null, think_ms: null };
  });
  return {
    id, platform: 'lichess', white: player(white), black: player(black), result, initial_fen, moves,
    external_id: null, url: null, user_color: null, termination: null, opening,
    time_control: {
      raw: '300+0', initial_ms: 300_000, increment_ms: 0, delay_ms: 0, delay_kind: 'none',
      periods: [], speed_origin: 'platform', speed: 'blitz', daily_seconds_per_move: null,
    },
    rated: true, started_at: 3000,
  };
}

function row(id: string, white: string, black: string, result: string, opening: string | null, overrides: Partial<LibraryRow> = {}): LibraryRow {
  return {
    id, title: `${white} vs ${black}`, subtitle: `${opening ?? 'Game'} · ${result}`, platform: 'lichess',
    white: player(white), black: player(black), result, started_at: 1000, speed: 'blitz', accuracy: null, analysed: false,
    opening: opening ? { eco: 'B90', name: opening } : null, ...overrides,
  };
}

describe('opening names', () => {
  it('matches a family to its variations but not to a different opening sharing a prefix', () => {
    expect(openingFamily('Sicilian Defense: Najdorf Variation, English Attack')).toBe('Sicilian Defense');
    expect(inOpening('Sicilian Defense: Najdorf Variation', 'sicilian defense')).toBe(true);
    expect(inOpening('Sicilian Defense: Najdorf Variation, English Attack', 'Sicilian Defense: Najdorf Variation')).toBe(true);
    expect(inOpening("Queen's Gambit Declined", "Queen's Gambit")).toBe(false);
    expect(inOpening(null, 'Sicilian Defense')).toBe(false);
  });
});

describe('opening reports', () => {
  it('scores only games with one owner side, from the owner side, and groups the lines', () => {
    const rows = [
      row('w-win', 'Me', 'Rival', '1-0', 'Sicilian Defense: Najdorf Variation', { accuracy: 80 }),
      row('b-loss', 'Rival', 'Me', '1-0', 'Sicilian Defense: Dragon Variation', { accuracy: 60 }),
      row('b-draw', 'Rival', 'me', '1/2-1/2', 'Sicilian Defense: Najdorf Variation'),
      row('both', 'Me', 'Me', '1-0', 'Sicilian Defense', { owner_side: 'both' }),
      row('imported', 'Carlsen', 'Caruana', '0-1', 'Sicilian Defense'),
      row('other', 'Me', 'Rival', '1-0', 'French Defense'),
      row('origin', 'Me', 'Rival', '1-0', 'Sicilian Defense', { origin: { game_id: 'x', ply: 4, label: 'x' } as LibraryRow['origin'] }),
      row('subtitle-only', 'Me', 'Other', '0-1', null, { subtitle: 'Sicilian Defense · 0-1' }),
    ];
    const report = openingReport(rows, 'Sicilian Defense', me);
    expect(report.games.map((g) => g.row.id)).toEqual(['w-win', 'b-loss', 'b-draw', 'subtitle-only']);
    expect(report.name).toBe('Sicilian Defense');
    expect(report.notYours).toBe(2);
    expect(report.colors.w).toEqual({ win: 1, draw: 0, loss: 1, unfinished: 0 });
    expect(report.colors.b).toEqual({ win: 0, draw: 1, loss: 1, unfinished: 0 });
    expect(recordScore(report.total)).toBeCloseTo(1.5 / 4);
    expect(report.accuracy).toEqual({ w: 80, b: 60, analysed: 2 });
    expect(report.variations.map((v) => [v.name, v.games])).toEqual([
      ['Sicilian Defense: Najdorf Variation', 2],
      ['Sicilian Defense', 1],
      ['Sicilian Defense: Dragon Variation', 1],
    ]);
    expect(report.opponents).toEqual([{ name: 'Rival', platform: 'lichess', games: 3, record: { win: 1, draw: 1, loss: 1, unfinished: 0 } }]);
  });

  it('reads the owned games in full and finds the positions you keep reaching', async () => {
    const najdorf = { eco: 'B90', name: 'Sicilian Defense: Najdorf Variation', book_plies: 10 };
    const line = ['e4', 'c5', 'Nf3', 'd6', 'd4', 'cxd4', 'Nxd4', 'Nf6', 'Nc3', 'a6'];
    const games = [
      game('g1', 'Me', 'A', [...line, 'Be3'], '1-0', najdorf),
      game('g2', 'Me', 'B', [...line, 'Bg5'], '0-1', najdorf),
      game('g3', 'Me', 'C', [...line, 'Be3'], '1/2-1/2', najdorf),
    ];
    const rows = games.map((g) => row(g.id, g.white.name, g.black.name, g.result, najdorf.name));
    const source = { listLibrary: vi.fn(async () => rows), getGame: vi.fn(async (id: string) => games.find((g) => g.id === id)!) };
    const report = await readOpeningArchive(source, 'Sicilian Defense', me, new AbortController().signal);
    expect(source.listLibrary).toHaveBeenCalledWith({ sort: 'newest_first', exclude_tag: 'practice' });
    expect(report.sample).toHaveLength(3);
    const positions = recurringOpeningPositions(report.sample);
    // The position after 5...a6 is the only one where you chose differently, so it leads.
    expect(positions[0]?.ply).toBe(10);
    expect(positions[0]?.replies).toEqual([{ san: 'Be3', games: 2, score: 0.75 }, { san: 'Bg5', games: 1, score: 0 }]);
    expect(positions.every((p) => p.color === 'w' && p.games === 3)).toBe(true);
    expect(openingBookPosition(report.sample, 'Sicilian Defense')).toEqual({ fen: games[0]!.moves[9]!.fen_after, gameId: 'g1', ply: 10 });
  });
});
