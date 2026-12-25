import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { explainGrade } from './gradeExplain';
import { hasEngineAnalysis, unanalysedBundle } from './unanalysed';
import { initialState } from '../state/store';
import { renderGradeExplainCard } from '../ui/reviewPanels';

describe('explainGrade', () => {
  it('describes a conditional offer without inventing a material floor for older reviews', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const move = bundle.analysis.plies[0]!;
    move.class = 'brilliant';
    move.sacrificed_material = 1;
    const detail = () => explainGrade(bundle, move.ply, null, null, { engine_depths: { fast: 12, deep: 18, maximum: 24 } })!.ruleDetail;
    expect(detail()).toContain('The opponent could accept the offer and gain 1 pawn in material');
    move.sacrificed_material = 3;
    expect(detail()).toContain('3 pawns in material');
    delete move.sacrificed_material;
    expect(detail()).toContain('The move offers material.');
    expect(detail()).not.toMatch(/\d/);
  });

  it('names the material and mate rules when they decided the grade', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const move = bundle.analysis.plies[0]!;
    const title = (changes: Partial<typeof move>) => {
      Object.assign(move, { overridden_band: null, score_before: { kind: 'cp', value: 0 }, score_after: { kind: 'cp', value: 0 } }, changes);
      return explainGrade(bundle, move.ply, null, null, { engine_depths: { fast: 12, deep: 18, maximum: 24 } })!.ruleTitle;
    };
    expect(title({ class: 'mistake', overridden_band: 'blunder' })).toBe('A big loss without losing material');
    expect(title({ class: 'mistake', overridden_band: 'excellent' })).toBe('Material lost in a lost position');
    expect(title({ class: 'mistake' })).toContain('Loss band: Mistake');
    expect(title({ class: 'blunder' })).toContain('Loss band: Blunder');
    expect(title({ class: 'mistake', score_after: { kind: 'mate', value: -2 } })).toBe('Allows a forced mate');
    expect(title({ class: 'miss', score_before: { kind: 'mate', value: 2 }, score_after: { kind: 'cp', value: 900 } })).toBe('A forced mate given up');
    expect(title({ class: 'good', score_before: { kind: 'mate', value: 2 }, score_after: { kind: 'mate', value: 3 } })).toBe('A slower mate');
    expect(title({ class: 'miss' })).toBe('Missed opportunity');
  });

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

  it('notes a cloud evaluation deeper than the analysis, and a move on a grade boundary', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    bundle.analysis.depth = 18;
    const settings = { engine_depths: { fast: 12, deep: 18, maximum: 24 }, analysis_depth: 'deep' as const };
    const ply = 3;
    for (const pos of bundle.positions) pos.depth = 18;
    bundle.positions[ply - 1]!.source = 'lichess';
    bundle.positions[ply - 1]!.depth = 27;
    bundle.analysis.plies[ply - 1]!.boundary = { loss: 0.046, cutoff: 0.05, below: 'good', above: 'inaccuracy' };

    const plain = explainGrade(bundle, ply, null, null, settings)!;
    expect(plain.cloudNote).toBe('Lichess cloud evaluation, deeper than the rest of the analysis');
    expect(plain.boundary).toEqual({ lossPct: 4.6, cutoffPct: 5, below: 'good', above: 'inaccuracy', checkedDepth: null });

    // After the re-check both evaluations behind the grade are past the analysis depth.
    bundle.positions[ply]!.depth = 24;
    expect(explainGrade(bundle, ply, null, null, settings)!.boundary?.checkedDepth).toBe(24);

    bundle.positions[ply - 1]!.depth = 12;
    expect(explainGrade(bundle, ply, null, null, settings)!.cloudNote).toBeNull();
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

  it('explains cloud-graded moves without local engine analysis and never mutates bundle.analysis.plies', async () => {
    const analysed = await new FixtureSource().getBundle('game-1');
    const target = analysed.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake')!;
    const beforePos = analysed.positions[target.ply - 1]!;
    const afterPos = analysed.positions[target.ply]!;
    const unanalysed = unanalysedBundle(analysed.game);
    expect(hasEngineAnalysis(unanalysed)).toBe(false);
    expect(unanalysed.analysis.plies).toHaveLength(0);

    const explained = explainGrade(
      unanalysed,
      target.ply,
      null,
      null,
      { engine_depths: { fast: 12, deep: 18, maximum: 24 } },
      {
        analysis: target,
        before: { ...beforePos, source: 'lichess', depth: 26 },
        after: { ...afterPos, source: 'lichess', depth: 26 },
      },
    );

    expect(explained).not.toBeNull();
    expect(explained!.sourceLabel).toBe('Lichess cloud');
    expect(explained!.sourceDetail).toContain('Lichess cloud');
    expect(explained!.positionDepth).toBe(26);
    expect(explained!.epLossPct).toBeCloseTo(target.ep_loss * 100, 3);
    expect(unanalysed.analysis.plies).toHaveLength(0);

    const state = {
      ...initialState(1280, 800),
      bundle: unanalysed,
      gameId: unanalysed.game.id,
      screen: 'review' as const,
      ply: target.ply,
      gradeExplainOpen: true,
      settings: { ...initialState(1280, 800).settings, cloud_evals: true },
      cloudGrades: {
        [target.ply]: { analysis: target, note: analysed.coach[target.ply - 1] ?? null, confirmed: true },
      },
      cloudPreview: {
        [target.ply - 1]: {
          fen: beforePos.fen_before,
          depth: 26,
          lines: beforePos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 26, nodes: null })),
        },
        [target.ply]: {
          fen: afterPos.fen_before,
          depth: 26,
          lines: afterPos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 26, nodes: null })),
        },
      },
    };
    const html = renderGradeExplainCard(state);
    expect(html).toContain('ge-card');
    expect(html).toContain('Lichess cloud');
    expect(html).toContain('Evaluation loss');
    expect(unanalysed.analysis.plies).toHaveLength(0);
  });
});
