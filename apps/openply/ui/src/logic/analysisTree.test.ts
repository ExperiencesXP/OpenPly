import { describe, expect, it } from 'vitest';
import { AnalysisTree, START_FEN, normaliseFen, treeFromText } from './analysisTree';

describe('AnalysisTree', () => {
  it('plays moves, reuses existing children and keeps side lines', () => {
    const t = new AnalysisTree();
    t.play('e2e4');
    t.play('e7e5');
    t.back();
    const c5 = t.play('c7c5')!;
    expect(c5.san).toBe('c5');
    t.back();
    expect(t.play('e7e5')!.id).toBe(t.root.children[0]!.children[0]!.id);
    expect(t.root.children[0]!.children.map((n) => n.san)).toEqual(['e5', 'c5']);
    expect(t.play('e1e8')).toBeNull();
  });

  it('writes PGN with numbered side lines', () => {
    const t = new AnalysisTree();
    t.play('e2e4');
    t.play('e7e5');
    t.play('g1f3');
    t.first();
    t.play('d2d4');
    t.play('d7d5');
    t.first();
    t.forward();
    t.play('c7c5');
    expect(t.toPgn()).toBe('1. e4 (1. d4 d5) 1... e5 (1... c5) 2. Nf3');
  });

  it('promotes a side line and removes a branch', () => {
    const t = new AnalysisTree();
    t.play('e2e4');
    t.first();
    const d4 = t.play('d2d4')!;
    t.promote(d4.id);
    expect(t.root.children[0]!.san).toBe('d4');
    t.remove(d4.id);
    expect(t.current).toBe(t.root);
    expect(t.root.children.map((n) => n.san)).toEqual(['e4']);
  });

  it('numbers moves from a black-to-move root', () => {
    const t = new AnalysisTree('rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1');
    const e5 = t.play('e7e5')!;
    const nf3 = t.play('g1f3')!;
    expect(t.moveNumber(e5)).toEqual({ number: 1, white: false });
    expect(t.moveNumber(nf3)).toEqual({ number: 2, white: true });
    expect(t.toPgn()).toContain('1... e5 2. Nf3');
  });

  it('tracks node index and structural revision across edits and subtree removals', () => {
    const t = new AnalysisTree();
    const rev0 = t.revision;
    const e4 = t.playSan('e4')!;
    const e5 = t.playSan('e5')!;
    const nf3 = t.play('g1f3')!;
    const revAfterPlays = t.revision;
    expect(revAfterPlays).toBeGreaterThan(rev0);
    expect(t.find(e4.id)).toBe(e4);
    expect(t.find(e5.id)).toBe(e5);
    expect(t.find(nf3.id)).toBe(nf3);

    // Cursor navigation does not bump structural revision.
    t.back();
    t.first();
    t.goTo(nf3.id);
    expect(t.revision).toBe(revAfterPlays);

    // Removing a parent drops its entire subtree from the lookup map.
    t.remove(e5.id);
    expect(t.revision).toBeGreaterThan(revAfterPlays);
    expect(t.find(e4.id)).toBe(e4);
    expect(t.find(e5.id)).toBeNull();
    expect(t.find(nf3.id)).toBeNull();
    expect(t.current).toBe(e4);
  });
});

describe('treeFromText', () => {
  it('reads a FEN, a bare EPD and a PGN', () => {
    expect(treeFromText(START_FEN)?.root.fen).toBe(START_FEN);
    expect(normaliseFen('8/8/8/8/8/8/k7/K7 w - -')).toBe('8/8/8/8/8/8/k7/K7 w - - 0 1');
    const t = treeFromText('[Event "x"]\n\n1. e4 e5 2. Nf3 Nc6 *')!;
    expect(t.line().map((n) => n.san).slice(1)).toEqual(['e4', 'e5', 'Nf3', 'Nc6']);
    expect(t.current.san).toBe('Nc6');
    expect(treeFromText('not chess')).toBeNull();
  });

  it('round-trips nested variations, move comments and a custom starting position', () => {
    const fen = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    const t = treeFromText(
      `[SetUp "1"]\n[FEN "${fen}"]\n\n`
      + '{Black chooses a defence} 1...e5 {Main} (1... c5 $1 {Sicilian} 2.Nf3 (2. c3 {Alapin})) 2.Nf3 ; Development\n Nc6 *',
    )!;
    expect(t.root.fen).toBe(fen);
    expect(t.root.comment).toBe('Black chooses a defence');
    expect(t.root.children.map((n) => [n.san, n.comment])).toEqual([['e5', 'Main'], ['c5', 'Sicilian']]);
    expect(t.root.children[1]?.children.map((n) => [n.san, n.comment])).toEqual([['Nf3', ''], ['c3', 'Alapin']]);
    expect(t.root.children[0]?.children[0]?.comment).toBe('Development');
    expect(t.current.san).toBe('Nc6');
    expect(treeFromText(t.toPgn('A "named" study'))?.toPgn()).toBe(t.toPgn());

    t.goTo(t.root.children[1]!.children[1]!.id);
    expect(t.linePgn()).toContain('1... c5 2. c3 *');
    expect(t.linePgn()).not.toContain('Nf3');
  });

  it('rejects broken variations without discarding them from an otherwise valid PGN', () => {
    expect(treeFromText('1. e4 (1. e5) e5 *')).toBeNull();
    expect(treeFromText('1. e4 (1. d4 d5 *')).toBeNull();
    expect(treeFromText('1. e4 *\n[Event "another game"]\n1.d4 *')).toBeNull();
  });

  it('reopens an exported study that has only the starting position', () => {
    expect(treeFromText(new AnalysisTree().toPgn('Empty study'))?.root.fen).toBe(START_FEN);
  });
});
