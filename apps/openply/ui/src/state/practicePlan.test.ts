import { describe, expect, it, vi } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import type { AppSource } from '../data/appTypes';
import { practicePlan, retryFeedback } from '../logic/practicePlan';
import { renderCoach } from '../ui/coach';
import { LiveModel } from './live';
import { Controller } from './actions';
import { Store, initialState } from './store';

describe('practice from the summary', () => {
  it('uses the marked side, removes solved moves and sorts largest losses first', async () => {
    const b = await new FixtureSource().getBundle('game-1');
    b.game.user_color = null;
    const all = practicePlan(b, []);
    expect(new Set(all.remaining.map(p => p.color)).size).toBe(2);
    b.game.user_color = 'b';
    const black = practicePlan(b, []);
    expect(black.remaining.every(p => p.color === 'b')).toBe(true);
    const losses = black.remaining.map(p => p.ep_loss);
    expect(losses).toEqual([...losses].sort((a, b) => b - a));
    const first = black.remaining[0].ply;
    const plan = practicePlan(b, [first, first, -1]);
    expect(plan.solved).toBe(1);
    expect(plan.remaining).toEqual(black.remaining.slice(1));
    b.coach[first - 1].retry_available = false;
    expect(practicePlan(b, [first]).solved).toBe(0);
  });

  it('offers hints before a failed attempt and counts solutions only once', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const store = new Store({ ...initialState(1440, 900), bundle, screen: 'summary', coachCollapsed: true });
    const source = { onAnalysisProgress: vi.fn(async () => () => undefined) } as unknown as AppSource;
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);
    const speak = vi.spyOn(ctl, 'speakCard');
    const [first, second] = practicePlan(bundle, []).remaining;
    const coach = () => renderCoach(store.state).html;
    try {
      ctl.practiceMove(-1);
      expect(store.state.screen).toBe('summary');
      ctl.practiceMove(first.ply);
      expect(speak).not.toHaveBeenCalled();
      expect(coach()).toContain('retryHint');
      expect(coach()).not.toContain('studyLines');
      ctl.retryHint();
      expect(coach()).toContain('retryReveal');
      ctl.retryReveal();
      expect(coach()).toContain('studyLines');
      expect(store.state.retried).toEqual([]);
      ctl.practiceMove(first.ply);
      ctl.retryMove(first.best_uci!);
      expect(coach()).toContain('Next retry');
      expect(store.state.retried).toEqual([first.ply]);
      ctl.practiceMove(second.ply);
      expect(store.state.retry).toMatchObject({ status: 'try', attempts: 0, hintShown: false, ply: second.ply });
    } finally {
      ctl.dispose();
      live.dispose();
    }
  });

  it('distinguishes a stored reply from an unevaluated attempt', async () => {
    const b = await new FixtureSource().getBundle('game-1');
    const pos = b.positions[0];
    const line = { ...pos.lines[0], uci: 'e2e4', pv: ['e2e4', 'c7c5'] };
    expect(retryFeedback({ ...pos, lines: [line] }, 'e2e4')).toContain('c5');
    expect(retryFeedback({ ...pos, lines: [line] }, 'd2d4')).toContain('outside');
    expect(retryFeedback({ ...pos, lines: [{ ...line, pv: ['d2d4', 'c7c5'] }] }, 'e2e4')).not.toContain('c5');
  });
});
