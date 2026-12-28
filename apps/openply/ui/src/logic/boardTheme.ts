import { BOARD_THEMES, PIECE_SETS, type BoardTheme, type PieceSet } from '../data/types';

/**
 * The square colours. Every board also carries the yellow last-move highlight, five arrow colours
 * and coordinates in the opposite square colour; contrast.test.ts holds each theme to them.
 */
export const BOARD_COLORS: Record<BoardTheme, { light: string; dark: string }> = {
  green: { light: '#eeeed2', dark: '#769656' },
  brown: { light: '#eee4d8', dark: '#8a624e' },
  blue: { light: '#e2e9ef', dark: '#50718f' },
  grey: { light: '#e4e4e2', dark: '#787b80' },
  purple: { light: '#ebe5f2', dark: '#8470a6' },
};

/** A stored value, or the default when it is missing or unknown. */
export function toBoardTheme(value: unknown): BoardTheme {
  return BOARD_THEMES.find((theme) => theme === value) ?? 'green';
}

export function toPieceSet(value: unknown): PieceSet {
  return PIECE_SETS.find((set) => set === value) ?? 'cburnett';
}

/** The CSS variables of a theme (tokens.css has the default ones). One image for all squares keeps their edges sharp. */
export function boardVars(theme: BoardTheme): Record<'--board-light' | '--board-dark' | '--board-squares', string> {
  const { light, dark } = BOARD_COLORS[theme];
  const rows = Array.from({ length: 8 }, (_, y) => [0, 2, 4, 6].map((x) => `M${x + 1 - (y % 2)} ${y}h1v1h-1z`).join('')).join('');
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8' shape-rendering='crispEdges'><rect width='8' height='8' fill='${light}'/><path fill='${dark}' d='${rows}'/></svg>`;
  return { '--board-light': light, '--board-dark': dark, '--board-squares': `url("data:image/svg+xml,${encodeURIComponent(svg).replace(/'/g, '%27')}")` };
}
