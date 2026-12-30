import { describe, expect, it } from 'vitest';
import { evaluateChecklist, type ChecklistFacts } from './checklist';

const fresh: ChecklistFacts = {
  ready: true,
  hasEngine: false,
  hasAccount: false,
  gameCount: 0,
  hasReview: false,
  tipsEnabled: true,
  dismissed: false,
  auto: true,
};

describe('first-start checklist', () => {
  it('stays hidden until real state has loaded so existing users never see a flash', () => {
    expect(evaluateChecklist({ ...fresh, ready: false }).visible).toBe(false);
  });

  it('stays hidden for existing users who have already completed all three steps', () => {
    const existing = evaluateChecklist({ ...fresh, hasEngine: true, gameCount: 12, hasReview: true });
    expect(existing.allDone).toBe(true);
    expect(existing.doneCount).toBe(3);
    expect(existing.visible).toBe(false);
  });

  it('follows the tips setting, dismissal, and auto flag', () => {
    expect(evaluateChecklist({ ...fresh, tipsEnabled: false }).visible).toBe(false);
    expect(evaluateChecklist({ ...fresh, dismissed: true }).visible).toBe(false);
    expect(evaluateChecklist({ ...fresh, auto: false }).visible).toBe(false);
    expect(evaluateChecklist(fresh).visible).toBe(true);
  });

  it('ticks each step from real state and highlights the next actionable step', () => {
    const start = evaluateChecklist(fresh);
    expect(start.doneCount).toBe(0);
    expect(start.nextStep).toBe('engine');
    expect(start.steps.map((s) => [s.id, s.done, s.actionable])).toEqual([
      ['engine', false, true],
      ['games', false, true],
      ['review', false, false],
    ]);

    const withEngine = evaluateChecklist({ ...fresh, hasEngine: true });
    expect(withEngine.doneCount).toBe(1);
    expect(withEngine.nextStep).toBe('games');

    // Linking an account ticks step 2 even before any games are synced.
    const withAccountOnly = evaluateChecklist({ ...fresh, hasEngine: true, hasAccount: true });
    expect(withAccountOnly.doneCount).toBe(2);
    expect(withAccountOnly.steps[1]?.done).toBe(true);
    expect(withAccountOnly.steps[2]?.actionable).toBe(false);
    expect(withAccountOnly.nextStep).toBeNull();

    // Importing a game without linking an account ticks step 2 and makes step 3 actionable.
    const withGame = evaluateChecklist({ ...fresh, hasEngine: true, gameCount: 1 });
    expect(withGame.doneCount).toBe(2);
    expect(withGame.steps[1]?.done).toBe(true);
    expect(withGame.steps[2]?.actionable).toBe(true);
    expect(withGame.nextStep).toBe('review');

    // Opening a first review completes the checklist and hides it.
    const done = evaluateChecklist({ ...fresh, hasEngine: true, gameCount: 1, hasReview: true });
    expect(done.doneCount).toBe(3);
    expect(done.allDone).toBe(true);
    expect(done.visible).toBe(false);
  });
});
