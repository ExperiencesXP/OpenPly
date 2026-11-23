import { describe, expect, it } from 'vitest';
import { countGames, formatBytes, mergePgnSources } from './pgn';

const game = (n: number) => `[Event "g${n}"]\n[White "a"]\n[Black "b"]\n[Result "1-0"]\n\n1. e4 e5 2. Nf3 1-0`;

describe('PGN helpers', () => {
  it('counts tagged games', () => {
    expect(countGames('')).toBe(0);
    expect(countGames('   \n ')).toBe(0);
    expect(countGames(game(1))).toBe(1);
    expect(countGames(`${game(1)}\n\n${game(2)}\n\n${game(3)}`)).toBe(3);
  });

  it('counts bare movetext and headerless tag sets as one game', () => {
    expect(countGames('1. e4 e5 2. Nf3 Nc6')).toBe(1);
    expect(countGames('[White "a"]\n[Black "b"]\n')).toBe(1);
    expect(countGames('hello world')).toBe(0);
  });

  it('merges pasted text and files with blank lines between games', () => {
    const merged = mergePgnSources(game(1), [{ name: 'a.pgn', size: 1, text: `${game(2)}\n` }]);
    expect(countGames(merged)).toBe(2);
    expect(merged).toContain('\n\n[Event "g2"]');
    expect(mergePgnSources('  ', [])).toBe('');
  });

  it('formats sizes', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(2048)).toBe('2.0 KB');
    expect(formatBytes(150 * 1024)).toBe('150 KB');
    expect(formatBytes(3.5 * 1024 * 1024)).toBe('3.5 MB');
  });
});
