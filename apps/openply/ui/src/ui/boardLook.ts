import type { PieceSet, ReviewSettings } from '../data/types';
import { BOARD_COLORS, boardVars, toBoardTheme, toPieceSet } from '../logic/boardTheme';
import { setSounds } from '../logic/sounds';
import { setArrowStyle } from './boardOverlay';

/** The same files the boards use (pieces.css), for canvases: FEN letter to image address. */
const files: Record<string, string> = {
  ...import.meta.glob<string>('../assets/pieces/cburnett/*.svg', { eager: true, query: '?url', import: 'default' }),
  ...import.meta.glob<string>(['../assets/pieces/merida/*.svg', '../assets/pieces/chessnut/*.svg', '../assets/pieces/celtic/*.svg'], {
    eager: true, query: '?url&no-inline', import: 'default',
  }),
};

export function pieceImages(set: PieceSet): Record<string, string> {
  return Object.fromEntries([...'PNBRQKpnbrqk'].map((letter) => {
    const name = (letter === letter.toUpperCase() ? 'w' : 'b') + letter.toUpperCase();
    return [letter, files[`../assets/pieces/${set}/${name}.svg`]!];
  }));
}

let theme = toBoardTheme(null);
let pieces = toPieceSet(null);

/** Square colours and pieces for the next image drawn. */
export function boardLook(): { light: string; dark: string; pieces: Record<string, string> } {
  return { ...BOARD_COLORS[theme], pieces: pieceImages(pieces) };
}

/** Apply the board settings to all boards, open ones included. */
export function applyBoardSettings(settings: ReviewSettings): void {
  setArrowStyle(settings.arrow_style);
  setSounds(settings.move_sounds, settings.sound_volume);
  const root = document.documentElement;
  const nextTheme = toBoardTheme(settings.board_theme);
  if (nextTheme !== theme) {
    theme = nextTheme;
    for (const [name, value] of Object.entries(boardVars(theme))) root.style.setProperty(name, value);
  }
  pieces = toPieceSet(settings.piece_set);
  if (root.dataset['pieces'] !== pieces) root.dataset['pieces'] = pieces;
}
