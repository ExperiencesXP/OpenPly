import { describe, expect, it } from 'vitest';
import { Chess } from 'chess.js';
import { AnalysisTree, pgnTags, treeFromText } from './analysisTree';
import { pgnIsLocalOnly } from './pgnExport';
import {
  buildAnalysisGamePgn,
  defaultUserSide,
  detectBoardResult,
  formatPgnDate,
  parseOptionalRating,
  todayDateInput,
} from './analysisGame';

function treeWithMoves(sans: string[], fen?: string): AnalysisTree {
  const tree = new AnalysisTree(fen);
  for (const san of sans) {
    if (!tree.playSan(san)) throw new Error(`illegal move ${san}`);
  }
  return tree;
}

describe('analysisGame helpers', () => {
  it('formats dates and rejects impossible calendar dates', () => {
    expect(formatPgnDate('2026-12-28')).toBe('2026.12.28');
    expect(formatPgnDate('2026.05.03')).toBe('2026.05.03');
    expect(formatPgnDate('2026-02-30')).toBe('????.??.??');
    expect(formatPgnDate('')).toBe('????.??.??');
    expect(todayDateInput(new Date(2026, 0, 9))).toBe('2026-01-09');
  });

  it('parses optional ratings strictly', () => {
    expect(parseOptionalRating('')).toBeNull();
    expect(parseOptionalRating('   ')).toBeNull();
    expect(parseOptionalRating('1520')).toBe(1520);
    expect(parseOptionalRating('0')).toBe('invalid');
    expect(parseOptionalRating('-100')).toBe('invalid');
    expect(parseOptionalRating('1500.5')).toBe('invalid');
    expect(parseOptionalRating('10000')).toBe('invalid');
    expect(parseOptionalRating('abc')).toBe('invalid');
  });

  it('picks default user side from linked account names', () => {
    const own = new Set(['maplerook', 'quiet_otter']);
    expect(defaultUserSide('MapleRook', 'Friend', own)).toBe('white');
    expect(defaultUserSide('Friend', 'maplerook', own)).toBe('black');
    expect(defaultUserSide('MapleRook', 'Quiet_Otter', own)).toBe('both');
    expect(defaultUserSide('Alice', 'Bob', own)).toBe('neither');
  });

  it('detects finished games on the main line even when stepped back', () => {
    const whiteMate = treeWithMoves(['e4', 'e5', 'Qh5', 'Nc6', 'Bc4', 'Nf6', 'Qxf7#']);
    whiteMate.first();
    expect(detectBoardResult(whiteMate)).toBe('1-0');

    const blackMate = treeWithMoves(['f3', 'e5', 'g4', 'Qh4#']);
    blackMate.back();
    expect(detectBoardResult(blackMate)).toBe('0-1');

    const stalemate = treeWithMoves(['Qf7'], '7k/8/6K1/5Q2/8/8/8/8 w - - 0 1');
    expect(detectBoardResult(stalemate)).toBe('1/2-1/2');

    const repetition = treeWithMoves(['Nf3', 'Nf6', 'Ng1', 'Ng8', 'Nf3', 'Nf6', 'Ng1', 'Ng8']);
    expect(detectBoardResult(repetition)).toBe('1/2-1/2');

    const ongoing = treeWithMoves(['e4', 'e5']);
    expect(detectBoardResult(ongoing)).toBe('*');
  });

  it('refuses to build PGN for an empty board', () => {
    const empty = new AnalysisTree();
    expect(() =>
      buildAnalysisGamePgn(empty, { white: 'Alice', black: 'Bob', result: '*', date: '2026-12-28' }),
    ).toThrow(/no moves/);
  });

  it('builds valid PGN with defaults, optional headers, variations and notes', () => {
    const tree = treeWithMoves(['e4', 'e5', 'Nf3']);
    tree.root.comment = 'Opening prep';
    tree.goTo(tree.root.children[0]!.id);
    tree.current.comment = 'King pawn {classic}';
    tree.playSan('c5');
    tree.current.comment = 'Sicilian sideline';

    const pgn = buildAnalysisGamePgn(tree, {
      white: '',
      black: '',
      result: '1-0',
      date: '2026-12-28',
      whiteElo: 1450,
      blackElo: 1380,
      event: 'Friday Club',
      timeControl: '900+10',
    });

    const { tags, rest } = pgnTags(pgn);
    expect(tags.get('EVENT')).toBe('Friday Club');
    expect(tags.get('SITE')).toBe('OpenPly');
    expect(tags.get('DATE')).toBe('2026.12.28');
    expect(tags.get('ROUND')).toBe('-');
    expect(tags.get('WHITE')).toBe('White');
    expect(tags.get('BLACK')).toBe('Black');
    expect(tags.get('RESULT')).toBe('1-0');
    expect(tags.get('WHITEELO')).toBe('1450');
    expect(tags.get('BLACKELO')).toBe('1380');
    expect(tags.get('TIMECONTROL')).toBe('900+10');
    expect(tags.has('FEN')).toBe(false);
    expect(pgnIsLocalOnly(pgn)).toBe(false);

    expect(rest).toContain('{Opening prep}');
    expect(rest).toContain('(1... c5 {Sicilian sideline})');
    expect(rest).toContain('1-0');

    // Main line parses cleanly through chess.js without choking on variations or notes.
    const chess = new Chess();
    chess.loadPgn(rest);
    expect(chess.history()).toEqual(['e4', 'e5', 'Nf3']);

    // The board's own PGN reader gets the variations and notes back.
    const roundTrip = treeFromText(pgn)!;
    expect(roundTrip.root.comment).toBe('Opening prep');
    expect(roundTrip.root.children.map((c) => c.san)).toEqual(['e4']);
    expect(roundTrip.root.children[0]!.comment).toBe('King pawn 〔classic〕');
    expect(roundTrip.root.children[0]!.children.map((c) => c.san)).toEqual(['e5', 'c5']);
    expect(roundTrip.root.children[0]!.children[1]!.comment).toBe('Sicilian sideline');
  });

  it('fills in neutral defaults for empty player and event fields', () => {
    const tree = treeWithMoves(['e4']);
    const pgn = buildAnalysisGamePgn(tree, { white: '  ', black: '', result: '*', date: '' });
    const { tags } = pgnTags(pgn);
    expect(tags.get('WHITE')).toBe('White');
    expect(tags.get('BLACK')).toBe('Black');
    expect(tags.get('EVENT')).toBe('Over the board');
    expect(tags.get('DATE')).toBe('????.??.??');
  });

  it('escapes quotes, backslashes and newlines in headers', () => {
    const tree = treeWithMoves(['e4', 'e5']);
    const pgn = buildAnalysisGamePgn(tree, {
      white: 'Alice "The Ace"\\1',
      black: 'Bob\nSmith\\',
      result: '*',
      date: '2026-12-28',
      event: 'Club "A" \\ B',
    });
    const { tags } = pgnTags(pgn);
    expect(tags.get('WHITE')).toBe('Alice "The Ace"\\1');
    expect(tags.get('BLACK')).toBe('Bob Smith\\');
    expect(tags.get('EVENT')).toBe('Club "A" \\ B');
  });

  it('includes SetUp and FEN for custom start positions with Black to move', () => {
    const fen = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    const tree = treeWithMoves(['e5', 'Nf3'], fen);
    const pgn = buildAnalysisGamePgn(tree, {
      white: 'Alice',
      black: 'Bob',
      result: '*',
      date: '2026-12-28',
    });
    const { tags, rest } = pgnTags(pgn);
    expect(tags.get('SETUP')).toBe('1');
    expect(tags.get('FEN')).toBe(fen);
    expect(rest).toBe('1... e5 2. Nf3 *');
  });

  it('marks screenshot-derived games local-only', () => {
    const tree = treeWithMoves(['d4', 'd5']);
    const pgn = buildAnalysisGamePgn(
      tree,
      { white: 'Alice', black: 'Bob', result: '*', date: '2026-12-28' },
      true,
    );
    expect(pgnIsLocalOnly(pgn)).toBe(true);
    const { tags } = pgnTags(pgn);
    expect(tags.get('OPENPLYLOCALONLY')).toBe('1');
    expect(tags.get('WHITE')).toBe('Alice');
  });
});
