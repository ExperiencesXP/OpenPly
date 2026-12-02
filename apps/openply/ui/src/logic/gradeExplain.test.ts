import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { describeGradeChange, explainGrade } from './gradeExplain';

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

  it('says which side of the move moved when a cloud eval sits on the other side', () => {
    // The Rd3 case: the position before the move came from the Lichess cloud at depth 27 and was
    // never searched again; the reply was not in the cloud, so the local passes deepened it.
    const why = describeGradeChange(
      {
        ply: 15,
        fromClass: 'inaccuracy',
        toClass: 'good',
        fromDepth: 12,
        toDepth: 18,
        fromEpLoss: 0.06,
        toEpLoss: 0.03,
        beforeFrom: { depth: 27, source: 'lichess' },
        beforeTo: { depth: 27, source: 'lichess' },
        afterFrom: { depth: 12, source: null },
        afterTo: { depth: 18, source: null },
      },
      'Rd3',
    )!;
    expect(why).toContain('before Rd3 kept its depth 27 (Lichess cloud) evaluation; it was not searched again');
    expect(why).toContain('after Rd3 was re-evaluated: depth 12 (Local engine) → depth 18 (Local engine)');
  });

  it('is not "refining" once the analysis has stopped, even below the configured maximum', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    bundle.analysis.depth = 18;
    const settings = { engine_depths: { fast: 12, deep: 18, maximum: 24 }, analysis_depth: 'deep' as const };
    const ply = 3;
    for (const pos of bundle.positions) pos.depth = 18;

    expect(explainGrade(bundle, ply, null, null, settings)!.provisional).toBe(false);
    const done = { status: 'complete' as const, pass: 1, index: null, total: 10, depth: 18 };
    expect(explainGrade(bundle, ply, null, done, settings)!.provisional).toBe(false);

    // Deepening to 24: both evaluations behind the grade are shallower, so it can still change.
    const running = { status: 'running' as const, pass: 2, index: 3, total: 10, depth: 24, target: 'maximum' as const };
    expect(explainGrade(bundle, ply, null, running, settings)!.provisional).toBe(true);

    // Both sides already deeper than the running pass (cloud evals): nothing left to refine here.
    bundle.positions[ply - 1]!.depth = 30;
    bundle.positions[ply]!.depth = 27;
    expect(explainGrade(bundle, ply, null, running, settings)!.provisional).toBe(false);
  });
});
