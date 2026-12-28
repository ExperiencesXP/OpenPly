import { describe, expect, it } from 'vitest';
import { START_FEN } from './analysisTree';
import { firstGame, isForTheBoard, ownSide, readPastedText } from './pastedGame';

const GAME = `[Event "Live Chess"]
[Site "Chess.com"]
[White "Quiet_Otter"]
[Black "MapleRook"]
[Result "1/2-1/2"]
[WhiteElo "1204"]
[BlackElo "?"]

1. e4 {[%clk 0:03:00]} 1... e5 {[%clk 0:02:59.1]} (1... c5 {Sharper}) 2. Nf3 1/2-1/2`;

describe('readPastedText', () => {
  it('opens a game at its first position with its line, side lines and comments', () => {
    const read = readPastedText(GAME)!;
    expect(read.tree.current).toBe(read.tree.root);
    expect(read.tree.root.fen).toBe(START_FEN);
    expect(read.tree.line().slice(1).map((n) => n.san)).toEqual(['e4', 'e5', 'Nf3']);
    expect(read.tree.root.children[0]!.children[1]).toMatchObject({ san: 'c5', comment: 'Sharper' });
    expect(read.game).toEqual({
      pgn: GAME, white: 'Quiet_Otter', black: 'MapleRook', whiteElo: 1204, blackElo: null, result: '½–½',
    });
    expect(read.more).toBe(false);
  });

  it('reads moves without tags, Windows line ends and a position', () => {
    expect(readPastedText('1. e4 e5 0-1\n')?.game).toMatchObject({ white: null, whiteElo: null, result: '0-1' });
    expect(readPastedText(GAME.replaceAll('\n', '\r\n'))?.game?.black).toBe('MapleRook');
    expect(readPastedText(START_FEN)).toMatchObject({ game: null, more: false });
    expect(readPastedText('[Event "Broken"]\n\n1. e4 Ke4 *')).toBeNull();
  });

  it('reads a game and a position behind a byte order mark', () => {
    const read = readPastedText(`\uFEFF${GAME}`)!;
    expect(read.tree.line().slice(1).map((n) => n.san)).toEqual(['e4', 'e5', 'Nf3']);
    expect(read).toMatchObject({ more: false, game: { pgn: GAME, white: 'Quiet_Otter' } });
    expect(readPastedText(`\uFEFF${START_FEN}`)).toMatchObject({ game: null, more: false });
  });

  it('takes the first of several games, and its text alone', () => {
    const read = readPastedText(`${GAME}\n\n[Event "Next"]\n[White "Someone"]\n\n1. d4 *`)!;
    expect(read.more).toBe(true);
    expect(read.game?.pgn.trim()).toBe(GAME);
    expect(read.game?.white).toBe('Quiet_Otter');
  });

  it('does not take a tag in a comment for the next game', () => {
    const text = '[Event "x"]\n\n1. e4 {see\n[Event "other"]\n} e5 *';
    expect(firstGame(text)).toBe(text);
  });
});

describe('isForTheBoard', () => {
  it('knows games and positions from other text', () => {
    for (const text of [GAME, '1. e4 e5', '{Start} 1.d4', START_FEN, '[Event "Broken"]\n\n1. Ke4']) {
      expect(isForTheBoard(text), text).toBe(true);
    }
    for (const text of ['', 'e4', '*', '1-0', 'Nf3', 'hello there', 'https://example.org/game/1']) {
      expect(isForTheBoard(text), text).toBe(false);
    }
  });
});

describe('ownSide', () => {
  it('finds the side only when one name matches exactly', () => {
    const { game } = readPastedText(GAME)!;
    expect(ownSide(game!, new Set(['maplerook']))).toBe('b');
    expect(ownSide(game!, new Set(['quiet_otter', 'other']))).toBe('w');
    expect(ownSide(game!, new Set(['maple']))).toBeNull();
    expect(ownSide(game!, new Set(['maplerook', 'quiet_otter']))).toBeNull();
    expect(ownSide(game!, new Set())).toBeNull();
  });
});

describe('a pasted game without moves', () => {
  it('is a game when it names the players, and a position otherwise', () => {
    const forfeit = readPastedText('[White "Quiet_Otter"]\n[Black "MapleRook"]\n[Result "1-0"]\n\n1-0');
    expect(forfeit?.game).toMatchObject({ white: 'Quiet_Otter', result: '1-0' });
    expect(readPastedText('[SetUp "1"]\n[FEN "8/8/8/8/8/8/k7/2K5 w - - 0 1"]\n\n*')?.game).toBeNull();
  });
});
