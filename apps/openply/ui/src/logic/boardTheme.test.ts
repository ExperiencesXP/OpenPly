import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { expect, it } from 'vitest';
import { BOARD_THEMES, PIECE_SETS } from '../data/types';
import { boardVars, toBoardTheme, toPieceSet } from './boardTheme';

it('falls back to the first look for a missing or unknown value', () => {
  expect([undefined, null, 'plaid', 3].map(toBoardTheme)).toEqual(Array(4).fill('green'));
  expect([undefined, null, 'plaid', 3].map(toPieceSet)).toEqual(Array(4).fill('cburnett'));
  expect(BOARD_THEMES.map(toBoardTheme)).toEqual(BOARD_THEMES);
  expect(PIECE_SETS.map(toPieceSet)).toEqual(PIECE_SETS);
});

it('draws 32 dark squares, with a1 dark and h1 light', () => {
  for (const theme of BOARD_THEMES) {
    const vars = boardVars(theme);
    const svg = decodeURIComponent(vars['--board-squares']);
    const dark = [...svg.matchAll(/M(\d) (\d)h1v1h-1z/g)].map((m) => `${m[1]}${m[2]}`);
    expect(new Set(dark).size).toBe(32);
    expect(dark).toContain('07');
    expect(dark).not.toContain('77');
    expect(svg).toContain(vars['--board-dark']);
    expect(svg).toContain(vars['--board-light']);
  }
});

it('has twelve pieces, a licence and a notice for every set', () => {
  const css = readFileSync(new URL('../styles/pieces.css', import.meta.url), 'utf8');
  const notices = readFileSync(new URL('../../../../../THIRD_PARTY_NOTICES.md', import.meta.url), 'utf8');
  for (const set of PIECE_SETS) {
    const dir = new URL(`../assets/pieces/${set}/`, import.meta.url);
    expect(readdirSync(dir).filter((f) => f.endsWith('.svg'))).toHaveLength(12);
    expect(existsSync(new URL('LICENSE.md', dir))).toBe(true);
    expect(notices).toContain(`ui/src/assets/pieces/${set}/`);
    expect(css.match(new RegExp(`pieces/${set}/[wb][PNBRQK]\\.svg`, 'g'))).toHaveLength(12);
  }
});
