import { describe, expect, it, vi } from 'vitest';
import type { AppSource, GameQuery, LibraryRow } from '../../../data/appTypes';
import type { Game, MoveRecord } from '../../../data/types';
import { t as tr } from '../../../i18n';
import { formatPlayed } from '../../../logic/library';
import {
  defaultPickerColor,
  GAME_PICKER_PAGE_SIZE,
  gameOriginFor,
  pickerBoardState,
  pickerRowHtml,
  positionIsOver,
  practiceChoice,
  RecentGamesModel,
  replayGame,
} from './gamePicker';

function move(uci: string, san: string, ply = 1): MoveRecord {
  return { ply, san, uci, fen_after: '', clock_ms: null, think_ms: null };
}

function game(overrides: Partial<Game> = {}): Game {
  return {
    id: 'game-1',
    white: { name: 'Alice', rating: 1800, title: null },
    black: { name: 'Bob', rating: 1500, title: null },
    user_color: 'w',
    initial_fen: '',
    moves: [],
    ...overrides,
  } as unknown as Game;
}

function row(overrides: Partial<LibraryRow> = {}): LibraryRow {
  return {
    id: 'game-1',
    title: 'Alice vs Bob',
    subtitle: 'Sicilian Defense · 1-0',
    platform: 'lichess',
    result: '1-0',
    speed: 'blitz',
    started_at: Date.UTC(2024, 10, 21, 12),
    accuracy: null,
    analysed: false,
    white: { name: 'Alice', rating: 1800, title: null },
    black: { name: 'Bob', rating: 1500, title: null },
    user_color: 'w',
    opening: { eco: 'B20', name: 'Sicilian Defense' },
    ...overrides,
  };
}

describe('recent game replay', () => {
  it('keeps a position for every ply and highlights the move played', () => {
    const replayed = replayGame(game({ moves: [move('e2e4', 'e4'), move('e7e5', 'e5', 2), move('g1f3', 'Nf3', 3)] }));
    expect(replayed.error).toBeNull();
    expect(replayed.fens).toHaveLength(4);
    expect(replayed.moves.map((item) => item.san)).toEqual(['e4', 'e5', 'Nf3']);
    expect(replayed.fens[1]).toContain('4P3');
    expect(replayed.fens[2]).toContain('4p3');
    const state = pickerBoardState(replayed, 2, 'w');
    expect(state).toMatchObject({
      ply: 2,
      totalPlies: 3,
      lastMove: 'e7e5',
      label: tr('training.practice.pickerPlyOf', { value: 2, value2: 3 }),
      atStart: false,
      atEnd: false,
      canPractise: true,
      notice: null,
    });
  });

  it('starts from a set-up position instead of the standard start', () => {
    const initial = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    const replayed = replayGame(game({ initial_fen: initial, user_color: 'b', moves: [move('e7e5', 'e5')] }));
    expect(replayed.error).toBeNull();
    expect(replayed.fens).toHaveLength(2);
    expect(replayed.fens[0]).toContain('4P3');
    expect(replayed.fens[0]).toContain(' b ');
    const choice = practiceChoice(game({ initial_fen: initial, user_color: 'b', moves: [move('e7e5', 'e5')] }), replayed, 0, 'b');
    expect(choice).toMatchObject({ fen: replayed.fens[0], ply: 0, userColor: 'b' });
    expect(choice?.origin).toMatchObject({ game_id: 'game-1', ply: 0, label: 'Alice vs Bob', short_label: 'Alice' });
  });

  it('handles a game without moves from its starting position', () => {
    const empty = game();
    const replayed = replayGame(empty);
    expect(replayed).toEqual({ fens: [expect.stringContaining('rnbqkbnr')], moves: [], error: null });
    const state = pickerBoardState(replayed, 0, 'w');
    expect(state).toMatchObject({
      totalPlies: 0,
      label: tr('training.practice.pickerStartPosition'),
      canPractise: true,
      notice: tr('training.practice.pickerNoMoves'),
      lastMove: null,
      atStart: true,
      atEnd: true,
    });
    expect(practiceChoice(empty, replayed, 0, 'w')).toMatchObject({ ply: 0, fen: replayed.fens[0] });
  });

  it('refuses to start from a final position that is already over', () => {
    const mate = game({
      moves: [move('f2f3', 'f3'), move('e7e5', 'e5', 2), move('g2g4', 'g4', 3), move('d8h4', 'Qh4#', 4)],
    });
    const replayed = replayGame(mate);
    expect(replayed.error).toBeNull();
    expect(positionIsOver(replayed.fens[4]!)).toBe(true);
    const final = pickerBoardState(replayed, 4, 'w');
    expect(final).toMatchObject({
      canPractise: false,
      notice: tr('training.practice.pickerAlreadyOver'),
      label: tr('training.practice.pickerPlyOf', { value: 4, value2: 4 }),
      atEnd: true,
    });
    expect(practiceChoice(mate, replayed, 4, 'w')).toBeNull();
    // One move earlier the same game is still playable.
    const earlier = pickerBoardState(replayed, 3, 'w');
    expect(earlier).toMatchObject({ canPractise: true, notice: null, atEnd: false });
    expect(practiceChoice(mate, replayed, 3, 'w')).not.toBeNull();
  });

  it('also recognises a stalemate as over', () => {
    expect(positionIsOver('k7/8/1Q6/8/8/8/8/7K b - - 0 1')).toBe(true);
    expect(positionIsOver('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1')).toBe(false);
  });

  it('presets the side and board to the owner colour and carries the origin', () => {
    const black = game({ id: 'game-b', user_color: 'b', moves: [move('e2e4', 'e4')] });
    const replayed = replayGame(black);
    expect(defaultPickerColor(black, row({ user_color: 'w' }), replayed.fens[0]!)).toBe('b');
    const state = pickerBoardState(replayed, 1, 'b');
    expect(state.orientation).toBe('black');
    expect(state.userColor).toBe('b');
    const choice = practiceChoice(black, replayed, 1, 'b');
    expect(choice).toMatchObject({
      gameId: 'game-b',
      ply: 1,
      userColor: 'b',
      rating: 1800,
      origin: { game_id: 'game-b', ply: 1, label: 'Alice vs Bob', short_label: 'Alice' },
    });
  });

  it('falls back to the row colour and then the side to move', () => {
    const unknown = game({ user_color: null });
    const blackToMove = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    expect(defaultPickerColor(unknown, row({ user_color: 'w' }), blackToMove)).toBe('w');
    expect(defaultPickerColor(unknown, row({ user_color: null }), blackToMove)).toBe('b');
    expect(gameOriginFor(unknown, 2).short_label).toBeNull();
  });

  it('rejects a game whose archived moves cannot be replayed', () => {
    const replayed = replayGame(game({ moves: [move('e2e4', 'e4'), move('e2e4', 'e4', 2)] }));
    expect(replayed.error).toBe('move');
    expect(pickerBoardState(replayed, replayed.moves.length, 'w')).toMatchObject({
      canPractise: false,
      notice: tr('training.practice.pickerUnreadable'),
    });
    expect(practiceChoice(game({ moves: [move('e2e4', 'e4')] }), replayed, 0, 'w')).toBeNull();
  });
});

describe('recent games list', () => {
  const rowWithId = (id: string) => row({ id, title: `Alice vs ${id}` });

  it('asks the Library for newest games first and pages with load more', async () => {
    const listLibrary = vi.fn(async (query: GameQuery) => {
      const offset = query.offset ?? 0;
      const limit = query.limit ?? GAME_PICKER_PAGE_SIZE;
      return Array.from({ length: limit }, (_, index) =>
        rowWithId(`g${offset + index + 1}`)).slice(0, Math.max(0, 25 - offset));
    });
    const model = new RecentGamesModel({ listLibrary } as unknown as Pick<AppSource, 'listLibrary'>, 2);
    await model.search('  ');
    expect(listLibrary).toHaveBeenLastCalledWith({
      sort: 'newest_first',
      player: null,
      exclude_tag: 'practice',
      limit: 2,
      offset: 0,
    });
    expect(model.rows.map((item) => item.id)).toEqual(['g1', 'g2']);
    expect(model.done).toBe(false);

    await model.loadMore();
    expect(listLibrary).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 2, limit: 2 }));
    expect(model.rows.map((item) => item.id)).toEqual(['g1', 'g2', 'g3', 'g4']);
  });

  it('stops paging when a page is shorter than requested', async () => {
    const listLibrary = vi.fn(async () => [rowWithId('only')]);
    const model = new RecentGamesModel({ listLibrary } as unknown as Pick<AppSource, 'listLibrary'>, 2);
    await model.search('');
    expect(model.rows.map((item) => item.id)).toEqual(['only']);
    expect(model.done).toBe(true);
    await model.loadMore();
    expect(listLibrary).toHaveBeenCalledTimes(1);
  });

  it('filters by player name from the start and resets the rows', async () => {
    const listLibrary = vi.fn(async (query: GameQuery) =>
      query.player === 'zed' ? [rowWithId('zed-game')] : [rowWithId('all-game')]);
    const model = new RecentGamesModel({ listLibrary } as unknown as Pick<AppSource, 'listLibrary'>, 5);
    await model.search('');
    await model.search('  zed  ');
    expect(listLibrary).toHaveBeenLastCalledWith({
      sort: 'newest_first',
      player: 'zed',
      exclude_tag: 'practice',
      limit: 5,
      offset: 0,
    });
    expect(model.rows.map((item) => item.id)).toEqual(['zed-game']);
    expect(model.player).toBe('zed');
  });

  it('keeps the newest search when two responses arrive out of order', async () => {
    let resolveOld: (rows: LibraryRow[]) => void = () => {};
    let resolveNew: (rows: LibraryRow[]) => void = () => {};
    const listLibrary = vi.fn((query: GameQuery) => new Promise<LibraryRow[]>((resolve) => {
      if (query.player === 'old') resolveOld = resolve;
      else resolveNew = resolve;
    }));
    const model = new RecentGamesModel({ listLibrary } as unknown as Pick<AppSource, 'listLibrary'>, 2);
    const oldSearch = model.search('old');
    const newSearch = model.search('new');
    resolveNew([rowWithId('new-game')]);
    await newSearch;
    resolveOld([rowWithId('old-game')]);
    await oldSearch;
    expect(model.rows.map((item) => item.id)).toEqual(['new-game']);
  });

  it('records a failure and clears it on retry', async () => {
    const listLibrary = vi.fn()
      .mockRejectedValueOnce(new Error('archive busy'))
      .mockResolvedValueOnce([rowWithId('retry-game')]);
    const model = new RecentGamesModel({ listLibrary } as unknown as Pick<AppSource, 'listLibrary'>, 2);
    await model.search('');
    expect(model.error).toBeInstanceOf(Error);
    expect(model.rows).toEqual([]);
    await model.search('');
    expect(model.error).toBeNull();
    expect(model.rows.map((item) => item.id)).toEqual(['retry-game']);
  });

  it('renders players, result, date and opening for a row', () => {
    const item = row({
      white: { name: 'A<b>', rating: 1800, title: null },
      black: { name: 'Bob', rating: 1500, title: null },
    });
    const html = pickerRowHtml(item);
    expect(html).toContain('A&lt;b&gt;');
    expect(html).toContain('Bob');
    expect(html).toContain('1-0');
    expect(html).toContain('Sicilian Defense');
    expect(html).toContain(formatPlayed(item.started_at));
    expect(html).toContain('data-picker-game="game-1"');
    expect(pickerRowHtml(row({ result: '*', opening: null, subtitle: 'Game · *' })))
      .toContain(tr('training.practice.pickerUnfinished'));
  });
});
