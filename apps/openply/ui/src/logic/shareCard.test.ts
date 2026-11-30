import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { shareCardModel } from './shareCard';

describe('share card model', () => {
  it('describes one graded move with resolved class words, the better move and a safe file name', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const p = bundle.analysis.plies.find((x) => x.class === 'blunder' && x.best_uci && x.best_uci !== x.uci)!;
    const card = shareCardModel(bundle, p.ply, { class_labels: {} })!;
    expect(card.cls).toBe('blunder');
    expect(card.headline).not.toMatch(/\{.*\}/);
    expect(card.headline).toContain(p.san);
    expect(card.orientation).toBe(p.color);
    expect(card.fen).toBe(bundle.game.moves[p.ply - 1]!.fen_after);
    expect(card.lastMove).toEqual({ from: p.uci.slice(0, 2), to: p.uci.slice(2, 4) });
    expect(card.bestArrow).toEqual({ from: p.best_uci!.slice(0, 2), to: p.best_uci!.slice(2, 4) });
    expect(card.moveLine.startsWith(`${Math.ceil(p.ply / 2)}${p.color === 'w' ? '.' : '…'} ${p.san}`)).toBe(true);
    expect(card.footer.startsWith('OpenPly')).toBe(true);
    expect(card.fileName).toMatch(/^[a-z0-9-]+\.png$/);
  });

  it('uses a custom class label in the headline', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const p = bundle.analysis.plies.find((x) => x.class === 'blunder')!;
    const card = shareCardModel(bundle, p.ply, { class_labels: { blunder: 'Clown' } })!;
    expect(card.headline).toContain('Clown');
  });

  it('has nothing to share before the first move', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    expect(shareCardModel(bundle, 0, { class_labels: {} })).toBeNull();
  });
});
