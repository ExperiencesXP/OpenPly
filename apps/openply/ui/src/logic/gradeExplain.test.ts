import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { explainGrade } from './gradeExplain';

describe('explainGrade', () => {
  it('surfaces evaluation loss, rule, depth, source, and deeper-pass grade changes', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const target = bundle.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake')!;
    bundle.positions[target.ply - 1]!.source = 'lichess';
    bundle.positions[target.ply - 1]!.depth = 28;

    const explained = explainGrade(
      bundle,
      target.ply,
      {
        ply: target.ply,
        fromClass: 'inaccuracy',
        toClass: target.class,
        fromDepth: 12,
        toDepth: 24,
        fromEpLoss: 0.08,
        toEpLoss: target.ep_loss,
      },
      null,
      { engine_depths: { fast: 12, deep: 18, maximum: 24 } },
    )!;

    expect(explained).not.toBeNull();
    expect(explained.sourceLabel).toBe('Lichess cloud');
    expect(explained.positionDepth).toBe(28);
    expect(explained.rulesVersion).toBe(bundle.analysis.grading.rules_version);
    expect(explained.epLossPct).toBeCloseTo(target.ep_loss * 100, 3);
    expect(explained.gradeChange?.fromClass).toBe('inaccuracy');
    expect(explained.gradeChange?.toClass).toBe(target.class);
  });
});
