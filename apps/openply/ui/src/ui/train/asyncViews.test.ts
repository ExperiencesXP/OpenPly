import { expect, it, vi } from 'vitest';
import * as calculation from '../../logic/calculationDrills';
import * as clock from '../../logic/clockTrainer';
import { CalculationView } from './calculation/view';
import { ClockTrainerView } from './clock/view';
import { betterSan, PracticeView } from './practice/view';

it('names the better move of a practice mistake in SAN, from the position it was played in', () => {
  const session = {
    initialFen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
    moves: ['e2e4', 'e7e5', 'a2a3'].map((uci) => ({ uci })),
  } as Parameters<typeof betterSan>[0];
  const mistake = { ply: 3, san: 'a3', class: 'mistake' as const, best_uci: 'g1f3' };
  expect(betterSan(session, mistake)).toBe('Nf3');
  expect(betterSan(session, { ...mistake, best_uci: null })).toBeNull();
});

// Exercise the async view handlers without mounting a chessboard or starting IPC.
it.each(['replacement', 'disposal'])('ignores a pending practice move after %s', async (reason) => {
  const session = { play: vi.fn(async () => {}), awaitingOpponent: true, respond: vi.fn(), finish: vi.fn() };
  const view = Object.assign(Object.create(PracticeView.prototype), {
    session, busy: false, paintSession: vi.fn(), stopClockLoop: vi.fn(),
  });
  const pending = view.playSession('e2e4');
  const finish = view.finishSession();
  expect(session.finish).not.toHaveBeenCalled();
  if (reason === 'replacement') view.session = {};
  else view.disposed = true;
  await Promise.all([pending, finish]);
  expect(session.respond).not.toHaveBeenCalled();
  expect(view.paintSession).toHaveBeenCalledTimes(1);
  expect(view.busy).toBe(true);
});

it.each(['clock', 'calculation'])('drops late %s scores even after returning to the same drill', async (kind) => {
  const isClock = kind === 'clock';
  const score = isClock
    ? vi.spyOn(clock, 'scoreClockDecision').mockResolvedValue({} as clock.ClockAttemptReport)
    : vi.spyOn(calculation, 'scoreCalculationVariation').mockResolvedValue({} as calculation.CalculationScoreReport);
  try {
    const view = Object.assign(Object.create(isClock ? ClockTrainerView.prototype : CalculationView.prototype), {
      drills: ['a', 'b'].map((id) => ({ id, userClockBeforeMs: 30000, evenPaceBudgetMs: 5000 })),
      categoryFilter: 'all', sourceFilter: 'all', activeDrillId: 'a', scoreVersion: 0,
      rawInput: 'e4', selectedMoveUci: 'e2e4', render: vi.fn(), stopAutoplay: vi.fn(),
      deps: { source: {}, toast: vi.fn() },
    });
    const pending = isClock ? view.submitDecision() : view.submitVariation();
    expect(score).toHaveBeenCalledOnce();
    view.selectDrill('b');
    expect(view.scoring).toBe(false);
    view.selectDrill('a');
    view.scoring = true;
    await pending;
    expect(view.report).toBeNull();
    expect(view.scoring).toBe(true);
    expect(view.deps.toast).not.toHaveBeenCalled();
  } finally {
    score.mockRestore();
  }
});
