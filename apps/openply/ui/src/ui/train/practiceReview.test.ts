import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PracticeMiniReview } from '../../data/appTypes';
import { miniReviewHtml, PracticeView } from './practice/view';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const MOVES = ['e2e4', 'e7e5', 'a2a3'].map((uci) => ({ uci }));

function session(review: PracticeMiniReview | null) {
  return { initialFen: START_FEN, moves: MOVES as never, review };
}

function review(gameId: string): PracticeMiniReview {
  return {
    game_id: gameId,
    accuracy: 91.2,
    mistakes: [{ ply: 3, san: 'a3', class: 'mistake', best_uci: 'g1f3' }],
    analysis: null as never,
  };
}

function viewWith(sessionValue: unknown, overrides: Record<string, unknown> = {}) {
  return Object.assign(Object.create(PracticeView.prototype), {
    session: sessionValue,
    disposed: false,
    listeners: new AbortController(),
    board: null,
    unsubscribeMaia: null,
    stopClockLoop: vi.fn(),
    dispose: vi.fn(),
    deps: { source: {}, go: vi.fn(), toast: vi.fn(), stopSpeech: vi.fn(), coach: { hide: vi.fn() } },
    ...overrides,
  });
}

function click(dataset: Record<string, string>): Event {
  return { target: { closest: () => ({ dataset }) } } as unknown as Event;
}

describe('Practice mini review links to Review', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('shows Open in Review and makes each mistake open that move when the game was saved', () => {
    const html = miniReviewHtml(session(review('practice:1')), (cls) => `<${cls}>`);
    expect(html).toContain('data-action="open-review"');
    expect(html).toContain('Open in Review');
    expect(html).toContain('data-action="open-mistake"');
    expect(html).toContain('data-ply="3"');
    expect(html).toContain('<b>&lt;mistake&gt;</b>');
    expect(html).toContain('Nf3');
  });

  it.each(['', '   '])('hides the Review links when the saved game has no id (%j)', (gameId) => {
    const html = miniReviewHtml(session(review(gameId)), String);
    expect(html).not.toContain('data-action="open-review"');
    expect(html).not.toContain('data-action="open-mistake"');
    expect(html).toContain('class="practice-mistake"');
  });

  it('shows no mini review links when saving the game failed', () => {
    expect(miniReviewHtml(session(null), String)).toBe('');
  });

  it('opens the saved game in Review after stopping the practice timers and speech', async () => {
    const pause = vi.fn();
    const view = viewWith({ review: review('practice:1'), clock: { pause } });
    await view.click(click({ action: 'open-review' }));
    expect(view.stopClockLoop).toHaveBeenCalled();
    expect(pause).toHaveBeenCalled();
    expect(view.deps.stopSpeech).toHaveBeenCalled();
    expect(view.deps.coach.hide).toHaveBeenCalled();
    expect(view.dispose).toHaveBeenCalled();
    expect(view.deps.go).toHaveBeenCalledWith({ name: 'review', gameId: 'practice:1' });
  });

  it('opens Review at the mistake ply from a mistake row', async () => {
    const view = viewWith({ review: review('practice:1') });
    await view.click(click({ action: 'open-mistake', ply: '3' }));
    expect(view.deps.go).toHaveBeenCalledWith({ name: 'review', gameId: 'practice:1', ply: 3 });
  });

  it('ignores Review links without a saved game id or a valid ply', async () => {
    const missing = viewWith({ review: review('') });
    await missing.click(click({ action: 'open-review' }));
    await missing.click(click({ action: 'open-mistake', ply: '3' }));
    expect(missing.deps.go).not.toHaveBeenCalled();
    const badPly = viewWith({ review: review('practice:1') });
    await badPly.click(click({ action: 'open-mistake', ply: '0' }));
    expect(badPly.deps.go).not.toHaveBeenCalled();
  });

  it('pauses the clock and drops practice work when the view is disposed', () => {
    vi.stubGlobal('window', {});
    const pause = vi.fn();
    const stopSpeech = vi.fn();
    const hide = vi.fn();
    const boardDispose = vi.fn();
    const unsubscribe = vi.fn();
    const view = viewWith(
      { clock: { pause } },
      {
        clockTimer: 1,
        deps: { stopSpeech, coach: { hide } },
        board: { dispose: boardDispose },
        unsubscribeMaia: unsubscribe,
      },
    );
    view.dispose = Object.getOwnPropertyDescriptor(PracticeView.prototype, 'dispose')!.value;
    view.stopClockLoop = Object.getOwnPropertyDescriptor(PracticeView.prototype, 'stopClockLoop')!.value;
    view.dispose();
    expect(view.disposed).toBe(true);
    expect(view.clockTimer).toBeNull();
    expect(pause).toHaveBeenCalledTimes(1);
    expect(stopSpeech).toHaveBeenCalledTimes(1);
    expect(hide).toHaveBeenCalledTimes(1);
    expect(boardDispose).toHaveBeenCalledTimes(1);
    expect(unsubscribe).toHaveBeenCalledTimes(1);
  });
});
