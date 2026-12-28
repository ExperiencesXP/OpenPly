import { pgnTags, normaliseFen, treeFromText, type AnalysisTree } from './analysisTree';
import type { Color } from '../data/types';

/** Whose game a pasted PGN is. A name, rating or result that the text does not give is null. */
export interface PastedGame {
  /** The game exactly as it was pasted, for saving it later. */
  pgn: string;
  white: string | null;
  black: string | null;
  whiteElo: number | null;
  blackElo: number | null;
  result: string | null;
}

export interface PastedText {
  tree: AnalysisTree;
  /** The part of the text that is on the board. */
  text: string;
  /** Null for a position: no moves and no players. */
  game: PastedGame | null;
  /** More games follow the first one, which is the one that was read. */
  more: boolean;
}

/** The first game of a PGN text: it ends where tags follow moves. Tags inside comments do not count. */
export function firstGame(text: string): string {
  let inMoves = false;
  for (const part of text.matchAll(/^[ \t]*\[[^\r\n]*|^%[^\r\n]*|\{[^}]*\}|;[^\r\n]*|[^\s{;]+/gm)) {
    if (/^\s*\[\s*\w+\s*"/.test(part[0])) {
      if (inMoves) return text.slice(0, part.index);
    } else if (!part[0].startsWith('%')) {
      inMoves = true;
    }
  }
  return text;
}

/** A FEN, or the first game of a PGN, opened at its first position. Null when it is neither. */
export function readPastedText(pasted: string): PastedText | null {
  // Text copied out of a saved file can start with a byte order mark.
  const source = pasted.replace(/^\uFEFF/, '');
  const text = firstGame(source);
  const tree = treeFromText(text);
  if (!tree) return null;
  tree.first();
  const more = text !== source;
  const { tags } = pgnTags(text);
  const name = (tag: string) => {
    const value = tags.get(tag)?.trim();
    return value && value !== '?' ? value : null;
  };
  const white = name('WHITE');
  const black = name('BLACK');
  // A game can end before the first move, so players alone make it a game.
  if (!tree.root.children.length && !white && !black) return { tree, text, game: null, more };
  const rating = (tag: string) => Number.parseInt(tags.get(tag) ?? '', 10) || null;
  const result = (tags.get('RESULT') ?? /\S*$/.exec(text.trimEnd())?.[0] ?? '').trim();
  return {
    tree,
    text,
    game: {
      pgn: text,
      white,
      black,
      whiteElo: rating('WHITEELO'),
      blackElo: rating('BLACKELO'),
      result: result === '1/2-1/2' ? '½–½' : /^(?:1-0|0-1)$/.test(result) ? result : null,
    },
    more,
  };
}

/** Text that begins with PGN tags was meant as a game, even when it cannot be read. */
export function hasPgnTags(text: string): boolean {
  return pgnTags(text).tags.size > 0;
}

/**
 * Whether text pasted on the board, outside any field, is meant for it. A lone word that happens
 * to be a move or a result ("a4", "1-0") is not: a game has tags or numbered moves.
 */
export function isForTheBoard(text: string): boolean {
  return hasPgnTags(text) || /^\s*(?:\{[^}]*\}\s*)*\d+\s*\./.test(text) || normaliseFen(text) !== null;
}

/** The side of the only player whose name is in `names` (lower case). Null for none or both. */
export function ownSide(game: PastedGame, names: ReadonlySet<string>): Color | null {
  const white = names.has(game.white?.toLowerCase() ?? '');
  const black = names.has(game.black?.toLowerCase() ?? '');
  return white === black ? null : white ? 'w' : 'b';
}
