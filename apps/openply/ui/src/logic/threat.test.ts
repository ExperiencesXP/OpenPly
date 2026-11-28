import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { applyThreatTab, defaultThreatTab, fallbackThreatReport, jumpThreatState, stepThreatState, type ThreatViewState } from './threat';

describe('opponent threat view', () => {
  it('builds punishment and defence lines offline and steps through them independently', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const error = bundle.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake');
    expect(error).toBeDefined();

    const report = fallbackThreatReport(bundle, error!.ply)!;
    expect(report).not.toBeNull();
    expect(report.punishment).not.toBeNull();
    expect(report.defence_supported).toBe(true);
    expect(report.defence).not.toBeNull();

    const base: ThreatViewState = {
      ply: error!.ply,
      loading: false,
      error: null,
      report,
      tab: defaultThreatTab(report),
      idx: 0,
      fens: [],
      ucis: [],
      sans: [],
      arrows: [],
    };
    const pun = applyThreatTab(base, 'punishment');
    expect(pun.idx).toBe(1);
    expect(pun.fens.length).toBeGreaterThanOrEqual(2);
    expect(pun.arrows[0]?.color).toBe('blue');

    const stepped = stepThreatState(pun, 1);
    expect(stepped.idx).toBe(Math.min(2, pun.ucis.length));
    expect(jumpThreatState(stepped, 0).idx).toBe(0);

    const def = applyThreatTab(stepped, 'defence');
    expect(def.tab).toBe('defence');
    expect(def.arrows[0]?.color).toBe('green');
  });
});
