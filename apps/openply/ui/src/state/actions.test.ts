import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Chess } from 'chess.js';
import type { AnalysisPartialEvent, AppSource, ReviewSeed } from '../data/appTypes';
import { unanalysedBundle } from '../logic/unanalysed';
import { playUci } from '../data/chessutil';
import { FixtureSource } from '../data/fixtureSource';
import { DEFAULT_SETTINGS, type PositionEvaluation, type ReviewBundle } from '../data/types';
import { boardModel } from './boardModel';
import { Controller } from './actions';
import { LiveModel } from './live';
import {
  cloudGradeAt,
  cloudPlyPosition,
  displayPlies,
  displayedScore,
  effectivePlyAnalysis,
  effectivePlyNote,
  fenAtPly,
  isGraded,
  previewAt,
  totalPlies,
} from './selectors';
import { Store, initialState } from './store';
import { renderCoach } from '../ui/coach';
import { boardBadge } from '../ui/boardBadge';
import { spansToPlain } from '../ui/format';

describe('Controller navigation scheduling', () => {
  let bundle: ReviewBundle;
  let store: Store;
  let ctl: Controller;
  let live: LiveModel;
  let source: AppSource;

  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(16), 16));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
    bundle = await new FixtureSource().getBundle('game-1');
    store = new Store({ ...initialState(1440, 900), bundle, screen: 'review', ply: 20 });
    source = {
      requestAnalysis: vi.fn(),
      onAnalysisProgress: vi.fn(async () => () => undefined),
    } as unknown as AppSource;
    live = new LiveModel(source);
    ctl = new Controller(store, source, live);
  });

  it('unsubscribes a queue listener that resolves after disposal', async () => {
    const off = vi.fn();
    const transient = new Controller(store, { ...source, onAnalysisQueue: async () => off }, live);
    transient.dispose();
    await Promise.resolve();
    expect(off).toHaveBeenCalledOnce();
  });

  it('says when the queue cannot be read', async () => {
    const broken = new Controller(store, { ...source, analysisQueue: vi.fn().mockRejectedValue(new Error('archive locked')) }, live);
    await vi.advanceTimersByTimeAsync(0);
    expect(store.state.toast).toContain('Could not read the analysis queue: archive locked');
    broken.dispose();
  });

  it('says when an opened game could not be moved to the front of the queue', async () => {
    store.set({ gameId: 'game-1' });
    const prioritiseAnalysis = vi.fn().mockRejectedValue(new Error('archive locked'));
    const opened = new Controller(store, { ...source, prioritiseAnalysis }, live);
    await opened['prioritiseOpen']('another-game');
    expect(store.state.toast).toBeNull();
    await opened['prioritiseOpen']('game-1');
    expect(store.state.toast).toContain('Could not prioritise the analysis: archive locked');
    opened.dispose();
  });

  afterEach(() => {
    ctl.dispose();
    live.dispose();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('coalesces 100 held-arrow requests to one frame of work and the final ply', async () => {
    const set = vi.spyOn(store, 'set');
    const render = vi.fn();
    store.subscribe(render);
    const speak = vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);

    for (let i = 0; i < 100; i++) {
      ctl.next();
      // Browser key events are separate tasks: the old microtask batching rendered every one.
      await Promise.resolve();
    }

    expect(store.state.ply).toBe(20);
    expect(set).not.toHaveBeenCalled();
    expect(render).not.toHaveBeenCalled();
    expect(speak).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(16);

    expect(store.state.ply).toBe(totalPlies(store.state));
    expect(set).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenCalledTimes(1);
    expect(speak).toHaveBeenCalledTimes(1);
    expect(boardModel(store.state).fen).toBe(fenAtPly(store.state, totalPlies(store.state)));
    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('keeps only the latest graph scrub target but renders the first frame promptly', async () => {
    const set = vi.spyOn(store, 'set');
    for (let i = 0; i < 100; i++) {
      ctl.goto(i % 37);
      await Promise.resolve();
    }
    expect(set).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(25);
    expect(set).toHaveBeenCalledTimes(1);

    ctl.prev();
    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(24);
    expect(set).toHaveBeenCalledTimes(2);
  });

  it('starts the review from the start position, not the first key move', () => {
    store.set({ screen: 'summary', ply: totalPlies(store.state) });
    vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);
    ctl.startReview();
    expect(store.state.screen).toBe('review');
    expect(store.state.ply).toBe(0);
    expect(store.state.filter).toBeNull();
  });

  it('uses the same custom stops for Tour, keyboard stepping and autoplay', async () => {
    vi.stubGlobal('window', globalThis);
    store.set({ screen: 'summary', settings: { ...store.state.settings, pause_on_move_types: ['tricky'] } });
    ctl.startTour();
    expect(store.state.ply).toBe(25);
    ctl.handleKey('nextKey');
    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(28);
    ctl.handleKey('prevKey');
    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(25);
    ctl.toggleAutoplay();
    await vi.advanceTimersByTimeAsync(5000);
    expect(store.state).toMatchObject({ ply: 28, autoplay: false });
    ctl.toggleAutoplay();
    await vi.advanceTimersByTimeAsync(1300);
    expect(store.state).toMatchObject({ ply: 29, autoplay: true });
    ctl.stopAutoplay();
  });

  it('pauses narrated autoplay on a selected move without cutting off its card', async () => {
    vi.stubGlobal('window', globalThis);
    store.set({ ply: 6, settings: { ...store.state.settings, voice: true, pause_on_move_types: ['book_end'] } });
    Object.defineProperty(ctl.voice, 'supported', { get: () => true });
    vi.spyOn(ctl.voice, 'onIdle').mockImplementation((cb) => cb());
    const speak = vi.spyOn(ctl.voice, 'speakNote').mockImplementation(() => undefined);
    const cancel = vi.spyOn(ctl.voice, 'cancel').mockImplementation(() => undefined);
    ctl.toggleAutoplay();
    await vi.advanceTimersByTimeAsync(1000);
    expect(store.state).toMatchObject({ ply: 7, autoplay: false });
    expect(speak.mock.calls[0]?.[0].ply).toBe(7);
    expect(cancel).not.toHaveBeenCalled();
  });

  it('shows the Tricky badge and local evidence only when enabled, without a remote lookup', async () => {
    const archive = vi.fn(async () => ({
      fen: bundle.positions[24]!.fen_after, opening: null, own_games: [],
      moves: [{ uci: 'e7e6', san: 'e6', games: 1, game_ids: ['other'], wins: 1, losses: 0, draws: 0, score: 1, last_played: null }],
    }));
    source.archiveOpeningExplorer = archive;
    source.openingExplorer = vi.fn();
    ctl.startReview(null, 25);
    await Promise.resolve();
    expect(archive).not.toHaveBeenCalled();
    expect(boardModel(store.state).badge?.tricky).toBeUndefined();
    store.set({ settings: { ...store.state.settings, risky_layer: true } });
    await vi.advanceTimersByTimeAsync(0);
    expect(archive).toHaveBeenCalledExactlyOnceWith(bundle.positions[24]!.fen_after);
    expect(source.openingExplorer).not.toHaveBeenCalled();
    const board = boardModel(store.state);
    expect(board.badge).toMatchObject({ cls: 'inaccuracy', tricky: true });
    expect(boardBadge(board.badge, board.orientation)).toContain('badge-tricky');
    const { html } = renderCoach(store.state, false, false);
    expect(html).toContain('Tricky');
    expect(html).toContain('…e6');
    expect(html).toContain('Black missed it');
    expect(html).toContain('0% of the time (0/1)');

    // A user-initiated Explorer lookup can supply more evidence for the open card.
    const data = await archive();
    await ctl.loadTrickySamples({ fen: data.fen, data: { ...data, cached_lichess: {
      database: 'lichess', fen: data.fen, cached: true, requires_token: false, opening: null,
      white: 2, draws: 1, black: 1,
      moves: [{ uci: 'e7e6', san: 'e6', average_rating: null, opening: null, white: 1, draws: 0, black: 0 }],
    } } });
    expect(renderCoach(store.state).html).toContain('Lichess players missed it 75% of the time (3/4)');
  });

  it('keeps the engine explanation if optional reply history fails', async () => {
    source.archiveOpeningExplorer = vi.fn().mockRejectedValue(new Error('unavailable'));
    store.set({ ply: 28, settings: { ...store.state.settings, risky_layer: true } });
    await vi.advanceTimersByTimeAsync(0);
    const { html } = renderCoach(store.state, false, false);
    expect(html).toContain('White missed it');
    expect(html).not.toContain('Archive players');
    expect(source.archiveOpeningExplorer).toHaveBeenCalledTimes(1);
  });

  it('a filtered tour still opens on the first matching move', () => {
    vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);
    const target = bundle.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake');
    expect(target).toBeDefined();
    ctl.startReview({ cls: target!.class, color: null });
    expect(store.state.ply).toBeGreaterThan(0);
    expect(bundle.analysis.plies[store.state.ply - 1]?.class).toBe(target!.class);
  });

  it('drops repeated requests at a boundary instead of rendering forever while held', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    const set = vi.spyOn(store, 'set');
    const speak = vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);

    for (let i = 0; i < 100; i++) {
      ctl.prev();
      await Promise.resolve();
    }
    await vi.advanceTimersByTimeAsync(100);

    expect(store.state.ply).toBe(0);
    expect(set).not.toHaveBeenCalled();
    expect(speak).not.toHaveBeenCalled();
  });

  it('cancels a stale navigation frame when another mode takes over', async () => {
    const originalPly = store.state.ply;
    ctl.goto(3);
    ctl.startExplore();
    await vi.advanceTimersByTimeAsync(50);

    expect(store.state.ply).toBe(originalPly);
    expect(store.state.explore?.from).toBe(originalPly);
  });

  it('opens on the start position for a plain open and on the linked ply when one is given', async () => {
    const complete = { ...bundle, analysis: { ...bundle.analysis, status: 'complete' as const, depth: 24 } };
    source.getBundle = vi.fn(async () => complete);

    await ctl.loadGame('game-1');
    expect(store.state.screen).toBe('summary');
    ctl.startReview();
    expect(store.state.ply).toBe(0);

    await ctl.loadGame('game-1', 16);
    expect(store.state.screen).toBe('review');
    expect(store.state.ply).toBe(16);

    // A link past the end of the game is clamped, not an error.
    await ctl.loadGame('game-1', 9999);
    expect(store.state.ply).toBe(totalPlies(store.state));
  });

  it('applies a linked ply to a game that is already open, and remembers it while the game loads', async () => {
    store.set({ gameId: 'game-1', screen: 'summary', ply: totalPlies(store.state) });
    ctl.openAt(12);
    expect(store.state.screen).toBe('review');
    expect(store.state.ply).toBe(12);

    store.set({ bundle: null, screen: 'summary' });
    ctl.openAt(7);
    expect(store.state.screen).toBe('summary');
    const complete = { ...bundle, analysis: { ...bundle.analysis, status: 'complete' as const, depth: 24 } };
    source.getBundle = vi.fn(async () => complete);
    await ctl.loadGame('game-1', 7);
    expect(store.state.ply).toBe(7);
  });

  it('does not request analysis when a maximum-depth review is opened', async () => {
    const complete = { ...bundle, analysis: { ...bundle.analysis, status: 'complete' as const, depth: 24 } };
    source.getBundle = vi.fn(async () => complete);

    await ctl.loadGame('game-1');

    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('leaves a finished analysis below the maximum alone: Deepen is the way to go further', async () => {
    const deep = { ...bundle, analysis: { ...bundle.analysis, status: 'complete' as const, depth: 18 } };
    source.getBundle = vi.fn(async () => deep);

    await ctl.loadGame('game-1');

    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('carries an unfinished analysis on to the depth the user chose, and no further', async () => {
    const fast = { ...bundle, analysis: { ...bundle.analysis, status: 'partial' as const, depth: 12 } };
    source.getBundle = vi.fn(async () => fast);

    await ctl.loadGame('game-1');

    // A plain request: the backend stops at the user's setting (Deep by default), not at 24.
    expect(source.requestAnalysis).toHaveBeenCalledTimes(1);
    expect(source.requestAnalysis).toHaveBeenCalledWith('game-1');
  });

  it.each(['resolve', 'reject'])('replays the new game’s first pass when an old refresh ends (%s)', async (result) => {
    const next = { ...bundle, game: { ...bundle.game, id: 'next' } };
    let finish!: () => void;
    const stale = new Promise<ReviewBundle>((resolve, reject) => {
      finish = () => result === 'resolve' ? resolve(bundle) : reject(new Error('stale'));
    });
    source.getBundle = vi.fn()
      .mockReturnValueOnce(stale)
      .mockRejectedValueOnce(new Error('game next has not been analysed yet'))
      .mockResolvedValue(next);
    source.getGame = vi.fn(async () => next.game);
    source.engineStatus = vi.fn(async () => ({ path: null, name: null, running: false, candidates: [], threads: 2, hash_mb: 32, queued: 0, active: null }));

    const refreshing = ctl.refresh();
    await ctl.loadGame('next');
    expect(store.state.bundle?.analysis.plies).toEqual([]);
    live.push({ gameId: 'next', pass: 0, total: 10, depth: 12, status: 'partial', passes: 2 });
    await ctl.refresh(); // Coalesce another notification for the same game.
    finish();
    await refreshing;

    expect(source.getBundle).toHaveBeenCalledTimes(3);
    expect(source.getBundle).toHaveBeenLastCalledWith('next', undefined);
    expect(store.state.bundle).toBe(next);
    expect(store.state.pending).toBeNull();
  });

  it('opens an unanalysed game immediately, prioritises it and fills grades without moving the ply', async () => {
    const game = bundle.game;
    source.getBundle = vi.fn()
      .mockRejectedValueOnce(new Error(`game ${game.id} has not been analysed yet`))
      .mockResolvedValue(bundle);
    source.getGame = vi.fn(async () => game);
    source.engineStatus = vi.fn(async () => ({ path: 'stockfish', name: 'Stockfish', running: false, candidates: [], threads: 2, hash_mb: 32, queued: 0, active: null }));
    source.prioritiseAnalysis = vi.fn(async () => true);
    source.analysisQueue = vi.fn(async () => ({
      paused: false,
      active: { id: 'other', target: 'deep' as const, positions: 80, firstRung: 0 },
      queued: [{ id: game.id, target: 'deep' as const, positions: game.moves.length + 1, firstRung: 0 }],
      queuedCount: 1,
      msPerPosition: [20, null, null],
    }));
    (source.requestAnalysis as ReturnType<typeof vi.fn>).mockResolvedValue('queued');

    await ctl.loadGame(game.id);

    expect(store.state.bundle?.analysis.plies).toEqual([]);
    expect(store.state.screen).toBe('review');
    expect(totalPlies(store.state)).toBe(game.moves.length);
    expect(source.requestAnalysis).toHaveBeenCalledWith(game.id);
    expect(source.prioritiseAnalysis).toHaveBeenCalledWith(game.id);

    ctl.next();
    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(1);
    live.push({ gameId: game.id, pass: 0, index: 11, total: game.moves.length + 1, depth: 12, status: 'running', passes: 2 });
    expect(store.state.pending?.progress?.index).toBe(11);

    live.push({ gameId: game.id, pass: 0, total: game.moves.length + 1, depth: 12, status: 'partial', passes: 2 });
    await vi.waitFor(() => expect(store.state.bundle?.analysis.plies.length).toBeGreaterThan(0));
    expect(store.state.ply).toBe(1);
    expect(store.state.screen).toBe('review');
    expect(store.state.pending).toBeNull();
  });

  it('previews only the visible cloud score while the first local pass is pending', async () => {
    const game = bundle.game;
    source.getBundle = vi.fn().mockRejectedValueOnce(new Error(`game ${game.id} has not been analysed yet`))
      .mockResolvedValue(bundle);
    source.getGame = vi.fn(async () => game);
    source.engineStatus = vi.fn(async () => ({ path: null, name: null, running: false, candidates: [], threads: 1, hash_mb: 32, queued: 0, active: null }));
    const replies: ((value: PositionEvaluation | null) => void)[] = [];
    source.reviewCloudEval = vi.fn(() => new Promise<PositionEvaluation | null>((resolve) => replies.push(resolve)));
    await ctl.loadGame(game.id);
    expect(source.reviewCloudEval).not.toHaveBeenCalled();
    store.set({ settings: { ...store.state.settings, cloud_evals: true } });
    await vi.waitFor(() => expect(source.reviewCloudEval).toHaveBeenCalledWith(game.id, 0));
    ctl.next();
    await vi.advanceTimersByTimeAsync(16);
    const line = { uci: 'e7e5', pv: ['e7e5'], depth: 30, nodes: null, score: { kind: 'cp' as const, value: 42 } };
    replies.shift()!({ fen: fenAtPly(store.state, 0), depth: 30, lines: [line] });
    await vi.waitFor(() => expect(source.reviewCloudEval).toHaveBeenCalledWith(game.id, 1));
    expect(displayedScore(store.state)).toBeNull();
    replies.shift()!({ fen: fenAtPly(store.state, 1), depth: 30, lines: [line] });
    await vi.waitFor(() => expect(displayedScore(store.state)).toEqual({ kind: 'cp', value: -42 }));
    expect(store.state.pending?.phase).toBe('noengine');
    expect(store.state.bundle?.analysis.plies).toEqual([]);
    live.push({ gameId: game.id, pass: 0, total: 20, depth: 12, status: 'partial', passes: 2 });
    await vi.waitFor(() => expect(store.state.bundle).toBe(bundle));
    expect(store.state.ply).toBe(1);
    expect(displayedScore(store.state)).toEqual(bundle.analysis.plies[0].score_after);
  });

  function enterUngradedReview(): PositionEvaluation {
    const fen = bundle.game.initial_fen;
    const evaluation: PositionEvaluation = { fen, depth: 24, lines: [
      { uci: 'e2e4', pv: ['e2e4', 'e7e5'], score: { kind: 'cp', value: 26 }, depth: 24, nodes: null },
    ] };
    store.set({ gameId: bundle.game.id, bundle: unanalysedBundle(bundle.game), ply: 0, screen: 'review',
      settings: { ...store.state.settings, cloud_evals: true }, cloudPreview: { 0: evaluation } });
    return evaluation;
  }

  it('steps through the cloud continuation and returns to the exact review ply', () => {
    const evaluation = enterUngradedReview();
    ctl.showPreviewLine();
    ctl.next();
    expect(boardModel(store.state).fen).toBe(playUci(evaluation.fen, 'e2e4')!.chess.fen());
    ctl.prev();
    expect(boardModel(store.state).fen).toBe(evaluation.fen);
    ctl.next();
    ctl.closePreviewLine();
    expect(store.state.variation).toBeNull();
    expect(store.state.ply).toBe(0);
    expect(displayedScore(store.state)).toEqual(evaluation.lines[0].score);
  });

  it('checks the opening in order and jumps to the first position without a score', async () => {
    const evaluation = enterUngradedReview();
    source.reviewCloudEval = vi.fn(async (_id, ply) =>
      ply === 1 ? { ...evaluation, fen: fenAtPly(store.state, ply) } : null);
    await ctl.firstUncoveredPosition();
    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(2);
    expect(Object.keys(store.state.cloudPreview)).toEqual(['0', '1', '2']);
    expect(source.reviewCloudEval).toHaveBeenCalledTimes(2);
  });

  it('grades the opening moves the cloud covers before the first local pass', async () => {
    const game = bundle.game;
    const ungraded = unanalysedBundle(game);
    // The cloud knows the first three positions (start, after ply 1, after ply 2) and nothing after.
    source.reviewCloudEval = vi.fn(async (_id: string, ply: number) => {
      if (ply > 2) return null;
      const fen = ply === 0 ? ungraded.positions[0].fen_before : ungraded.positions[ply - 1].fen_after;
      const best = ungraded.positions[ply]!.fen_before === fen ? game.moves[ply]!.uci : '';
      return { fen, depth: 40, lines: [{ uci: best, pv: [best], depth: 40, nodes: null, score: { kind: 'cp' as const, value: ply % 2 === 0 ? 30 : -30 } }] };
    });
    source.gradeBranchMove = undefined;
    store.set({ gameId: game.id, bundle: ungraded, ply: 0, screen: 'review',
      settings: { ...store.state.settings, cloud_evals: true } });
    await vi.waitFor(() => expect(Object.keys(store.state.cloudGrades)).toEqual(['1', '2']));
    expect(source.reviewCloudEval).toHaveBeenCalledTimes(4);
    expect(store.state.cloudGrades[1]!.analysis.class).toBe('best');
    expect(store.state.cloudGrades[1]!.analysis.san).toBe(game.moves[0]!.san);
    expect(isGraded(store.state, 1)).toBe(true);
    expect(isGraded(store.state, 3)).toBe(false);
    expect(displayPlies(store.state)[1]!.class).toBe('best');
    // The coach shows the full explanation for a cloud grade, not a placeholder.
    const note = store.state.cloudGrades[1]!.note!;
    const withNote = { ...note, why: [{ kind: 'text' as const, text: 'Cloud why.' }], deeper: [[{ kind: 'text' as const, text: 'Cloud deeper.' }]] };
    store.set({ ply: 1, deeperOpen: true, cloudGrades: { ...store.state.cloudGrades, 1: { ...store.state.cloudGrades[1]!, note: withNote } } });
    // Classic layout: the details fold. The wide one always shows them (coachVoice.test.ts).
    const coach = renderCoach({ ...store.state, layout: { ...store.state.layout, moves: 0 } }).html;
    expect(coach).toContain('Lichess cloud · local analysis pending');
    expect(coach).toContain('class="why"');
    expect(coach).toContain('Cloud why.');
    expect(coach).toContain('data-action="deeper"');
    expect(coach).toContain('Cloud deeper.');
    expect(coach).toContain('data-action="startExplore"');
    expect(coach).not.toContain('data-action="retry"');
    expect(coach).not.toContain('No engine analysis yet');
    // The first local pass replaces the provisional cloud grades.
    store.set({ bundle });
    expect(cloudGradeAt(store.state, 1)).toBeNull();
  });

  it('shows the local position search result without completing the game review', async () => {
    const cloud = enterUngradedReview();
    const evaluation = { ...cloud, depth: 10, lines: [
      { ...cloud.lines[0], score: { kind: 'cp' as const, value: 58 }, depth: 10 },
    ] };
    source.analysePosition = vi.fn(async () => evaluation);
    await ctl.analyseReviewPosition();
    expect(source.analysePosition).toHaveBeenCalledWith(cloud.fen, 10);
    expect(displayedScore(store.state)).toEqual(evaluation.lines[0].score);
    expect(store.state.bundle?.analysis.plies).toEqual([]);
    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('hides the score until a guess and can analyse a move outside the available lines', async () => {
    const evaluation = enterUngradedReview();
    ctl.startGuess();
    expect(displayedScore(store.state)).toBeNull();
    expect(boardModel(store.state).shapes).toEqual([]);
    expect(boardModel(store.state).mode).toBe('guess');
    ctl.guessMove('e2e4');
    expect(displayedScore(store.state)).toEqual(evaluation.lines[0].score);
    ctl.endGuess();
    ctl.startGuess();
    ctl.guessMove('d2d4');
    const after = playUci(evaluation.fen, 'd2d4')!.chess.fen();
    expect(boardModel(store.state).fen).toBe(after);
    expect(displayedScore(store.state)).toBeNull();
    source.analysePosition = vi.fn(async (): Promise<PositionEvaluation> => ({ fen: after, depth: 10, lines: [
      { uci: 'd7d5', pv: ['d7d5'], depth: 10, nodes: null, score: { kind: 'cp', value: 31 } },
    ] }));
    await ctl.analyseReviewPosition(true);
    expect(source.analysePosition).toHaveBeenCalledWith(after, 10);
    expect(displayedScore(store.state)).toEqual({ kind: 'cp', value: -31 });
    ctl.endGuess();
    expect(boardModel(store.state).fen).toBe(evaluation.fen);
  });

  it('does not go on with an unfinished analysis when the user only asked for fast', async () => {
    const fast = { ...bundle, analysis: { ...bundle.analysis, status: 'partial' as const, depth: 12 } };
    source.getBundle = vi.fn(async () => fast);
    store.set({ settings: { ...store.state.settings, analysis_depth: 'fast' } });

    await ctl.loadGame('game-1');

    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('deepens the open game to the depth the user picked', async () => {
    vi.stubGlobal('window', globalThis);
    store.set({ gameId: 'game-1', settings: { ...store.state.settings, engine_depths: { fast: 12, deep: 18, maximum: 30 } } });
    (source.requestAnalysis as ReturnType<typeof vi.fn>).mockResolvedValue('queued');

    await ctl.deepen('maximum');

    expect(source.requestAnalysis).toHaveBeenCalledWith('game-1', 'maximum');
    expect(store.state.toast).toBe('Deepening to depth 30');

    await ctl.deepen('deep');

    expect(source.requestAnalysis).toHaveBeenLastCalledWith('game-1', 'deep');
    expect(store.state.toast).toBe('Deepening to depth 18');
  });

  it('says so when a deepen request is already in the queue and when it fails', async () => {
    vi.stubGlobal('window', globalThis);
    store.set({ gameId: 'game-1' });
    (source.requestAnalysis as ReturnType<typeof vi.fn>).mockResolvedValueOnce('already_queued').mockRejectedValueOnce(new Error('no engine'));

    await ctl.deepen('maximum');
    expect(store.state.toast).toBe('Already in the queue');
    await ctl.deepen('maximum');
    expect(store.state.toast).toBe('Could not deepen the analysis: no engine');
  });

  it('enters a branch directly from review with immediate feedback and no mainline mutation', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    const mainline = store.state.bundle;
    const position = bundle.positions[0]!;
    const line = position.lines[0]!;
    const played = playUci(position.fen_before, line.uci)!;
    source.analysePosition = vi.fn();

    ctl.exploreMove(line.uci);

    const state = store.state;
    expect(state.ply).toBe(0);
    expect(state.bundle).toBe(mainline);
    expect(state.bundle?.game.moves[0]?.uci).toBe('e2e4');
    expect(state.explore?.history).toHaveLength(2);
    expect(state.explore?.fen).toBe(played.chess.fen());
    expect(state.explore?.feedback?.status).toBe('ready');
    expect(state.explore?.feedback?.analysis?.class).toBe('best');
    expect(state.explore?.feedback?.analysis?.san).toBe(played.move.san);
    expect(state.explore?.feedback?.note?.why.length).toBeGreaterThan(0);
    expect(boardModel(state).fen).toBe(played.chess.fen());
    expect(renderCoach(state).html).toContain('Branch');
    expect(renderCoach(state).html).toContain('mainline unchanged');
    expect(source.analysePosition).not.toHaveBeenCalled();

    ctl.exploreUndo();
    ctl.exploreMove(line.uci);
    expect(source.analysePosition).not.toHaveBeenCalled();
  });

  it('replaces provisional branch feedback with the backend mainline grade', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    const analysis = { ...bundle.analysis.plies[0]!, class: 'brilliant' as const };
    const note = bundle.coach[0]!;
    source.gradeBranchMove = vi.fn(async () => ({ analysis, note }));

    // d4 is legal from the start position but is not the fixture's mainline move.
    ctl.exploreMove('d2d4');

    await vi.waitFor(() => {
      expect(store.state.explore?.feedback?.analysis?.class).toBe('brilliant');
    });
    expect(source.gradeBranchMove).toHaveBeenCalledWith(
      expect.objectContaining({ uci: 'd2d4', san: 'd4' }),
    );
  });

  it('shows no grade of its own while the backend has not answered, nor when it cannot', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    let refuse!: (error: Error) => void;
    source.gradeBranchMove = vi.fn(() => new Promise((_resolve, reject) => { refuse = reject; })) as never;
    ctl.exploreMove('d2d4');
    expect(store.state.explore?.feedback).toMatchObject({ status: 'analysing', analysis: null, note: null });
    expect(displayedScore(store.state)).not.toBeNull();
    refuse(new Error('no engine'));
    await vi.waitFor(() => expect(store.state.explore?.feedback?.status).toBe('unavailable'));
    expect(store.state.explore?.feedback?.analysis).toBeNull();
    expect(displayedScore(store.state)).not.toBeNull();
  });

  it('leaves an opening move from the cloud ungraded until the backend grades it', async () => {
    const game = bundle.game;
    const ungraded = unanalysedBundle(game);
    source.reviewCloudEval = vi.fn(async (_id: string, ply: number) => {
      if (ply > 1) return null;
      const uci = game.moves[ply]!.uci;
      return { fen: ungraded.positions[ply]!.fen_before, depth: 40, lines: [{ uci, pv: [uci], depth: 40, nodes: null, score: { kind: 'cp' as const, value: 20 } }] };
    });
    let answer!: (grade: unknown) => void;
    source.gradeBranchMove = vi.fn(() => new Promise((resolve) => { answer = resolve; })) as never;
    store.set({ gameId: game.id, bundle: ungraded, ply: 0, screen: 'review', settings: { ...store.state.settings, cloud_evals: true } });
    await vi.waitFor(() => expect(source.gradeBranchMove).toHaveBeenCalledTimes(1));
    expect(store.state.cloudGrades).toEqual({});
    answer({ analysis: { ...bundle.analysis.plies[0]!, class: 'book' }, note: bundle.coach[0]! });
    await vi.waitFor(() => expect(store.state.cloudGrades[1]).toMatchObject({ confirmed: true, analysis: { class: 'book' } }));
  });

  it('uses the exact mainline grade and coach when the tried move matches it', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    source.analysePosition = vi.fn();

    ctl.exploreMove('e2e4');

    expect(store.state.explore?.feedback?.analysis?.class).toBe('book');
    expect(store.state.explore?.feedback?.analysis?.think_ms).toBeNull();
    expect(store.state.explore?.feedback?.note?.time).toEqual([]);
    expect(store.state.explore?.feedback?.note?.why).toEqual(bundle.coach[0]?.why);
    expect(source.analysePosition).not.toHaveBeenCalled();
  });

  it('bounds uncached branch analysis, ignores stale responses and reuses cached results', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    const pending: ((evaluation: PositionEvaluation) => void)[] = [];
    source.analysePosition = vi.fn((_fen: string, _depth: number) => new Promise<PositionEvaluation>((resolve) => pending.push(resolve)));
    const evaluation = (fen: string): PositionEvaluation => ({
      fen,
      depth: 10,
      lines: [{ uci: '', score: { kind: 'cp', value: 15 }, pv: [], depth: 10, nodes: null }],
    });
    const legalMove = (fen: string): string => {
      const move = new Chess(fen).moves({ verbose: true })[0]!;
      return `${move.from}${move.to}${move.promotion ?? ''}`;
    };

    ctl.exploreMove(bundle.positions[0]!.lines[0]!.uci);
    const firstBranchFen = store.state.explore!.fen;
    ctl.exploreMove(legalMove(firstBranchFen));
    const secondBranchFen = store.state.explore!.fen;
    expect(source.analysePosition).toHaveBeenCalledTimes(1);
    expect(source.analysePosition).toHaveBeenLastCalledWith(secondBranchFen, 10);
    expect(store.state.explore?.feedback?.status).toBe('analysing');

    ctl.exploreMove(legalMove(secondBranchFen));
    const thirdBranchFen = store.state.explore!.fen;
    expect(source.analysePosition).toHaveBeenCalledTimes(1);

    pending.shift()!(evaluation(secondBranchFen));
    for (let i = 0; i < 6; i++) await Promise.resolve();
    expect(source.analysePosition).toHaveBeenCalledTimes(2);
    expect(source.analysePosition).toHaveBeenLastCalledWith(thirdBranchFen, 10);
    expect(store.state.explore?.feedback?.status).toBe('analysing');

    pending.shift()!(evaluation(thirdBranchFen));
    for (let i = 0; i < 6; i++) await Promise.resolve();
    expect(store.state.explore?.feedback?.status).toBe('ready');
    expect(store.state.explore?.evaluation?.fen).toBe(thirdBranchFen);

    ctl.exploreUndo();
    ctl.exploreUndo();
    ctl.exploreMove(legalMove(firstBranchFen));
    ctl.exploreMove(legalMove(secondBranchFen));
    expect(source.analysePosition).toHaveBeenCalledTimes(2);
    expect(store.state.explore?.feedback?.status).toBe('ready');

    ctl.exitExplore();
    expect(store.state.explore).toBeNull();
    expect(store.state.ply).toBe(0);
  });

  it('narrated autoplay reads every ply (both White and Black) without skipping odd moves', async () => {
    vi.stubGlobal('window', globalThis);
    // Regression: goto() defers store.set + speakCard to requestAnimationFrame; previously
    // scheduleAutoplay called voice.onIdle synchronously before the frame ran, so odd (White)
    // plies were interrupted after 350ms while even (Black) plies played to completion.
    store.set({
      ply: 0,
      screen: 'review',
      settings: { ...store.state.settings, voice: true },
    });
    await Promise.resolve();

    const spoken: number[] = [];
    let speaking = false;
    let idleCb: (() => void) | null = null;
    let speechTimer: ReturnType<typeof setTimeout> | null = null;

    Object.defineProperty(ctl.voice, 'supported', { get: () => true });
    vi.spyOn(ctl.voice, 'speakNote').mockImplementation((note) => {
      if (speechTimer) clearTimeout(speechTimer);
      spoken.push(note.ply);
      speaking = true;
      speechTimer = setTimeout(() => {
        speaking = false;
        speechTimer = null;
        const cb = idleCb;
        idleCb = null;
        cb?.();
      }, 1000);
    });
    vi.spyOn(ctl.voice, 'onIdle').mockImplementation((cb) => {
      if (!speaking) cb();
      else idleCb = cb;
    });
    vi.spyOn(ctl.voice, 'cancel').mockImplementation(() => {
      if (speechTimer) clearTimeout(speechTimer);
      speechTimer = null;
      speaking = false;
      idleCb = null;
    });

    ctl.toggleAutoplay();
    expect(store.state.autoplay).toBe(true);

    // 350ms pause + 16ms frame -> ply 1 (White) starts speaking.
    await vi.advanceTimersByTimeAsync(400);
    expect(store.state.ply).toBe(1);
    expect(spoken).toEqual([1]);

    // Still mid-sentence for ply 1 (only 500ms of 1000ms elapsed): must NOT have skipped to ply 2!
    await vi.advanceTimersByTimeAsync(500);
    expect(store.state.ply).toBe(1);
    expect(spoken).toEqual([1]);

    // Let plies 1, 2, 3, 4 each finish their 1000ms narration + 350ms pause + 16ms frame.
    await vi.advanceTimersByTimeAsync(4500);
    expect(spoken.slice(0, 4)).toEqual([1, 2, 3, 4]);
    expect(store.state.ply).toBeGreaterThanOrEqual(4);

    ctl.stopAutoplay();
  });

  it('drops a branch grade that arrives in another game', async () => {
    const answers: ((grade: unknown) => void)[] = [];
    source.gradeBranchMove = vi.fn(() => new Promise((resolve) => answers.push(resolve))) as never;
    source.getBundle = vi.fn(async (id: string) => ({ ...bundle, game: { ...bundle.game, id } }));
    const uci = bundle.positions[0]!.lines.find((line) => line.uci !== bundle.game.moves[0]!.uci)!.uci;
    const explore = () => {
      store.set({ ply: 0, screen: 'review' });
      ctl.startExplore();
      ctl.exploreMove(uci);
    };
    explore();
    expect(answers).toHaveLength(1);
    await ctl.loadGame('game-2');
    explore();
    const shown = store.state.explore!.feedback;
    answers[0]!({ analysis: { ...shown!.analysis!, class: 'blunder' }, note: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(store.state.explore!.feedback).toEqual(shown);
    answers[1]!({ analysis: { ...shown!.analysis!, class: 'brilliant' }, note: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(store.state.explore!.feedback!.analysis!.class).toBe('brilliant');
  });

  it('loads the habits again for a side marked in this session and drops a report asked for before', async () => {
    const reports: ((report: unknown) => void)[] = [];
    source.getInsights = vi.fn(() => new Promise((resolve) => reports.push(resolve))) as never;
    source.setGameOwnerOverride = vi.fn(async () => 'black') as never;
    let owner: 'w' | 'b' | null = 'w';
    source.getBundle = vi.fn(async (_id: string, opts?: { ownerOverride?: string | null }) => ({
      ...bundle,
      game: { ...bundle.game, user_color: opts?.ownerOverride ? (({ white: 'w', black: 'b' } as const)[opts.ownerOverride as 'white'] ?? null) : owner },
    }));
    await ctl.loadGame('game-1');
    expect(reports).toHaveLength(1);
    // Marked in the archive: the history is another one now, and the first report comes last.
    owner = 'b';
    await ctl.toggleSelfColor('b');
    expect(reports).toHaveLength(2);
    reports[1]!({ name: 'new' });
    await vi.advanceTimersByTimeAsync(0);
    reports[0]!({ name: 'old' });
    await vi.advanceTimersByTimeAsync(0);
    expect(store.state.personal?.report).toEqual({ name: 'new' });

    store.set({ settings: { ...store.state.settings, game_owner_scope: 'session' } });
    await ctl.toggleSelfColor('b');
    expect(store.state.bundle?.game.user_color).toBeNull();
    expect(store.state.personal).toBeNull();
    await ctl.toggleSelfColor('w');
    await vi.advanceTimersByTimeAsync(0);
    expect(store.state.personal?.report).toEqual({ name: 'new' });
  });

  it('leaves the side of another game alone when a slow archive save ends', async () => {
    let saved!: () => void;
    source.setGameOwnerOverride = vi.fn(() => new Promise((resolve) => { saved = () => resolve('black'); })) as never;
    source.getBundle = vi.fn(async () => bundle);
    await ctl.loadGame('game-1');
    const marking = ctl.toggleSelfColor(bundle.game.user_color === 'b' ? 'w' : 'b');
    await ctl.loadGame('game-2');
    store.set({ sessionOwnerOverride: 'white', flipped: true });
    saved();
    await marking;
    expect(store.state.sessionOwnerOverride).toBe('white');
    expect(store.state.flipped).toBe(true);
  });

  it('stops its toast timer when it is disposed', () => {
    ctl.toast('Saved');
    const set = vi.spyOn(store, 'set');
    ctl.dispose();
    set.mockClear();
    vi.runAllTimers();
    expect(set).not.toHaveBeenCalled();
  });

  it('toggleSelfColor persists in archive scope, stays local in session scope, and coach_addressing refreshes', async () => {
    vi.stubGlobal('window', globalThis);
    const onOwnershipChanged = vi.fn();
    const setGameOwnerOverride = vi.fn(async (_id: string, side: 'white' | 'black' | 'both' | 'neither' | null) => side ?? 'neither');
    let currentOwner: 'w' | 'b' | null = 'w';
    const getBundle = vi.fn(async (_id: string, opts?: { ownerOverride?: 'white' | 'black' | 'both' | 'neither' | null }) => {
      const effective = opts?.ownerOverride
        ? (opts.ownerOverride === 'white' ? 'w' : opts.ownerOverride === 'black' ? 'b' : null)
        : currentOwner;
      return { ...bundle, game: { ...bundle.game, user_color: effective } };
    });
    const setSettings = vi.fn(async (s) => s);
    source.setGameOwnerOverride = setGameOwnerOverride;
    source.getBundle = getBundle;
    source.setSettings = setSettings;

    ctl.dispose();
    store.set({ gameId: 'game-1', bundle: { ...bundle, game: { ...bundle.game, user_color: 'w' } }, flipped: true });
    ctl = new Controller(store, source, live, onOwnershipChanged);

    // Archive scope (default): marking Black persists and resets flip.
    currentOwner = 'b';
    await ctl.toggleSelfColor('b');
    expect(setGameOwnerOverride).toHaveBeenCalledWith('game-1', 'black');
    expect(onOwnershipChanged).toHaveBeenCalledTimes(1);
    expect(store.state.flipped).toBe(false);
    expect(store.state.bundle?.game.user_color).toBe('b');

    // Clicking the already-marked side clears it to 'neither'.
    currentOwner = null;
    await ctl.toggleSelfColor('b');
    expect(setGameOwnerOverride).toHaveBeenLastCalledWith('game-1', 'neither');
    expect(store.state.bundle?.game.user_color).toBeNull();

    // Session scope: does not call setGameOwnerOverride, passes ownerOverride to getBundle.
    store.set({ settings: { ...store.state.settings, game_owner_scope: 'session' } });
    await ctl.toggleSelfColor('w');
    expect(setGameOwnerOverride).toHaveBeenCalledTimes(2);
    expect(store.state.sessionOwnerOverride).toBe('white');
    expect(getBundle).toHaveBeenLastCalledWith('game-1', { ownerOverride: 'white' });
    expect(store.state.bundle?.game.user_color).toBe('w');

    // Changing coach_addressing refreshes the open bundle.
    const callsBefore = getBundle.mock.calls.length;
    await ctl.updateSettings({ coach_addressing: 'colors' });
    expect(getBundle.mock.calls.length).toBeGreaterThan(callsBefore);

    // So does a different coach, but saving the same one again does not.
    for (const patch of [{ coach_persona: 'mentor' }, { coach_detail: 'brief' }] as const) {
      getBundle.mockClear();
      await ctl.updateSettings(patch);
      expect(getBundle).toHaveBeenCalledTimes(1);
      await ctl.updateSettings(patch);
      expect(getBundle).toHaveBeenCalledTimes(1);
    }
  });
});


describe('Controller settings writes (audit 05, finding 3)', () => {
  let store: Store;
  let ctl: Controller;
  let live: LiveModel;
  let calls: { settings: Record<string, unknown>; resolve: (v: unknown) => void; reject: (e: unknown) => void }[];

  beforeEach(() => {
    calls = [];
    const source = {
      onAnalysisProgress: vi.fn(async () => () => undefined),
      setSettings: vi.fn((settings: Record<string, unknown>) => new Promise((resolve, reject) => {
        calls.push({ settings, resolve, reject });
      })),
    } as unknown as AppSource;
    store = new Store(initialState(1440, 900));
    store.set({ settings: { ...store.state.settings, show_time_per_move: false, turning_point_layer: false } });
    live = new LiveModel(source);
    ctl = new Controller(store, source, live);
  });

  afterEach(() => {
    ctl.dispose();
    live.dispose();
  });

  const settle = async () => {
    for (let i = 0; i < 10; i++) await Promise.resolve();
  };

  it('sends one write at a time, in order, each with every change made so far', async () => {
    const a = ctl.updateSettings({ show_time_per_move: true });
    const b = ctl.updateSettings({ turning_point_layer: true });
    await settle();
    expect(calls).toHaveLength(1);
    calls[0]!.resolve(calls[0]!.settings);
    await settle();
    expect(calls).toHaveLength(2);
    expect(calls[1]!.settings).toMatchObject({ show_time_per_move: true, turning_point_layer: true });
    calls[1]!.resolve(calls[1]!.settings);
    expect(await a).toBe(true);
    expect(await b).toBe(true);
    expect(store.state.settings).toMatchObject({ show_time_per_move: true, turning_point_layer: true });
  });

  it('a refused write undoes only its own change, not a newer one that was saved', async () => {
    vi.spyOn(ctl, 'toast').mockImplementation(() => undefined);
    const a = ctl.updateSettings({ show_time_per_move: true });
    const b = ctl.updateSettings({ turning_point_layer: true });
    await settle();
    calls[0]!.reject(new Error('refused'));
    expect(await a).toBe(false);
    expect(ctl.lastSettingsError).toBe('refused');
    expect(store.state.settings).toMatchObject({ show_time_per_move: false, turning_point_layer: true });
    await settle();
    // The next write goes out without the refused change.
    expect(calls[1]!.settings).toMatchObject({ show_time_per_move: false, turning_point_layer: true });
    calls[1]!.resolve(calls[1]!.settings);
    expect(await b).toBe(true);
    expect(store.state.settings).toMatchObject({ show_time_per_move: false, turning_point_layer: true });
  });

  it('an older answer does not overwrite a newer change still on its way', async () => {
    const a = ctl.updateSettings({ show_time_per_move: true });
    const b = ctl.updateSettings({ turning_point_layer: true });
    await settle();
    // The backend normalises the first write's answer: it must not roll back the second change.
    calls[0]!.resolve({ ...calls[0]!.settings, turning_point_layer: false });
    expect(await a).toBe(true);
    expect(store.state.settings.turning_point_layer).toBe(true);
    await settle();
    calls[1]!.resolve(calls[1]!.settings);
    await b;
    expect(store.state.settings).toMatchObject({ show_time_per_move: true, turning_point_layer: true });
  });
});

describe('PR 2 instant game review hydration, streaming, and prioritization', () => {
  let bundle: ReviewBundle;

  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(16), 16));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
    bundle = await new FixtureSource().getBundle('game-1');
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  function makeEval(fen: string, bestUci: string, cp: number, depth = 16): PositionEvaluation {
    return {
      fen,
      depth,
      lines: [{ uci: bestUci, score: { kind: 'cp', value: cp }, pv: [bestUci], depth, nodes: null }],
    };
  }

  function makeDeferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    return { promise, resolve, reject };
  }

  it('hydrates bundle.openings immutably, cloudPreview, cloudPreviewSources, and confirmed Book cloudGrades via getReviewSeed before Pass 0 completes', async () => {
    const game = bundle.game;
    const eval0 = makeEval(game.initial_fen, game.moves[0]!.uci, 24, 14);
    const eval1 = makeEval(game.moves[0]!.fen_after, game.moves[1]!.uci, -20, 14);
    const seed: ReviewSeed = {
      openings: [null, { eco: 'B00', name: "King's Pawn Game", book_plies: 1 }, null],
      positions: { 0: eval0, 1: eval1 },
      sources: { 0: 'desktop', 1: 'desktop' },
      grades: {
        1: {
          analysis: { ...bundle.analysis.plies[0]!, class: 'book', ep_loss: 0 },
          note: {
            ply: 1,
            class: 'book',
            headline: [{ kind: 'move', san: game.moves[0]!.san, uci: game.moves[0]!.uci }, { kind: 'text', text: ' is ' }],
            why: [{ kind: 'text', text: 'Still in main opening theory.' }],
            better: [],
            time: [],
            deeper: [],
            arrows: [],
            buttons: [],
            retry_available: false,
          },
          opening: { eco: 'B00', name: "King's Pawn Game", book_plies: 1 },
          is_last_book: true,
        },
      },
      live_count: 2,
      total_positions: game.moves.length + 1,
    };

    const seedDeferred = makeDeferred<ReviewSeed>();
    const getReviewSeed = vi.fn()
      .mockReturnValueOnce(seedDeferred.promise)
      .mockResolvedValue(seed);
    const reviewCloudEval = vi.fn();
    const gradeBranchMove = vi.fn();
    const source = {
      kind: 'tauri',
      getBundle: vi.fn().mockRejectedValue(new Error(`game ${game.id} has not been analysed yet`)),
      getGame: vi.fn(async () => game),
      engineStatus: vi.fn(async () => ({ path: 'sf', name: 'SF', running: true, candidates: [], threads: 2, hash_mb: 64, queued: 1, active: game.id })),
      requestAnalysis: vi.fn(async () => 'queued'),
      prioritiseAnalysis: vi.fn(async () => true),
      analysisQueue: vi.fn(async () => ({ paused: false, active: { id: game.id, target: 'deep', positions: game.moves.length + 1, firstRung: 0 }, queued: [], queuedCount: 0, msPerPosition: [null, null, null] })),
      getReviewSeed,
      reviewCloudEval,
      gradeBranchMove,
      onAnalysisProgress: vi.fn(async () => () => undefined),
    } as unknown as AppSource;

    const store = new Store(initialState(1440, 900));
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    await ctl.loadGame(game.id);
    const prevBundle = store.state.bundle!;
    expect(prevBundle.analysis.plies).toEqual([]);
    expect(prevBundle.openings).toBeUndefined();
    expect(store.state.screen).toBe('review');

    seedDeferred.resolve(seed);
    await vi.waitFor(() => expect(store.state.cloudGrades[1]).toBeDefined());

    const nextBundle = store.state.bundle!;
    expect(nextBundle).not.toBe(prevBundle);
    expect(nextBundle.openings).toEqual(seed.openings);
    expect(store.state.cloudPreview[0]).toEqual(eval0);
    expect(store.state.cloudPreview[1]).toEqual(eval1);
    expect(store.state.cloudPreviewSources).toEqual({ 0: 'desktop', 1: 'desktop' });
    expect(store.state.cloudGrades[1]!.confirmed).toBe(true);
    expect(store.state.cloudGrades[1]!.source).toBe('desktop');
    expect(spansToPlain(store.state.cloudGrades[1]!.note!.headline, 'book', store.state.settings)).toBe(`${game.moves[0]!.san} is book`);
    expect(spansToPlain(store.state.cloudGrades[1]!.note!.why, 'book', store.state.settings)).toContain("King's Pawn Game (B00)");
    expect(reviewCloudEval).not.toHaveBeenCalled();
    expect(gradeBranchMove).not.toHaveBeenCalled();

    ctl.dispose();
    live.dispose();
  });

  it.each(['hit', 'miss'])('keeps a local seed that arrives while a cloud lookup is running (%s)', async (outcome) => {
    const game = bundle.game;
    const local = makeEval(game.initial_fen, game.moves[0]!.uci, 24, 14);
    const cloud = makeDeferred<PositionEvaluation | null>();
    const source = {
      kind: 'tauri',
      reviewCloudEval: vi.fn(() => cloud.promise),
      onAnalysisProgress: vi.fn(async () => () => undefined),
    } as unknown as AppSource;
    const store = new Store({
      ...initialState(1440, 900),
      gameId: game.id,
      bundle: unanalysedBundle(game),
      screen: 'review',
      ply: 0,
      settings: { ...DEFAULT_SETTINGS, cloud_evals: true },
      pending: { id: game.id, game, phase: 'running', message: null, progress: null },
    });
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);
    store.set({ ply: 0 });
    await vi.waitFor(() => expect(source.reviewCloudEval).toHaveBeenCalled());

    store.set({ cloudPreview: { 0: local }, cloudPreviewSources: { 0: 'desktop' } });
    cloud.resolve(outcome === 'hit' ? makeEval(game.initial_fen, game.moves[0]!.uci, 99, 40) : null);
    await vi.advanceTimersByTimeAsync(0);
    expect(store.state.cloudPreview[0]).toEqual(local);
    expect(store.state.cloudPreviewSources).toEqual({ 0: 'desktop' });

    ctl.dispose();
    live.dispose();
  });

  it('surfaces desktop and cloud seed entries when cloud_evals is false while hiding lichess and cdb entries', () => {
    const game = bundle.game;
    const unanalysed = unanalysedBundle(game);
    const makeState = (sourceKind: 'desktop' | 'cloud' | 'lichess' | 'cdb') => {
      const ev0 = makeEval(game.initial_fen, game.moves[0]!.uci, 25, 18);
      const ev1 = makeEval(game.moves[0]!.fen_after, game.moves[1]!.uci, -18, 18);
      return {
        ...initialState(1440, 900),
        gameId: game.id,
        bundle: unanalysed,
        screen: 'review' as const,
        ply: 1,
        gradeExplainOpen: true,
        settings: { ...DEFAULT_SETTINGS, cloud_evals: false },
        cloudPreview: { 0: ev0, 1: ev1 },
        cloudPreviewSources: { 0: sourceKind, 1: sourceKind },
        cloudGrades: {
          1: {
            analysis: { ...bundle.analysis.plies[0]!, class: 'best' as const },
            note: { ...bundle.coach[0]!, why: [{ kind: 'text' as const, text: `Seed why (${sourceKind}).` }] },
            confirmed: true,
            source: sourceKind,
          },
        },
      };
    };

    const cdb = makeState('cdb');
    cdb.settings = { ...cdb.settings, cloud_cdb_evals: true };
    expect(cloudGradeAt(cdb, 1)?.source).toBe('cdb');
    expect(previewAt(cdb, 0)?.label).toBe('chessdb.cn');
    expect(cloudPlyPosition(cdb, 1)?.source).toBe('cdb');
    expect(renderCoach(cdb, true, true, false).html).not.toContain('Lichess cloud');
    cdb.settings = { ...cdb.settings, cloud_evals: true, cloud_cdb_evals: false };
    expect(previewAt(cdb, 0)).toBeNull();

    for (const visibleSource of ['desktop', 'cloud'] as const) {
      const s = makeState(visibleSource);
      expect(cloudGradeAt(s, 1)).not.toBeNull();
      expect(cloudPlyPosition(s, 1)?.source).toBe(visibleSource);
      expect(previewAt(s, 0)?.label).toBe(visibleSource === 'desktop' ? 'Local engine' : 'Lichess cloud');
      expect(effectivePlyAnalysis(s, 1)?.san).toBe(game.moves[0]!.san);
      expect(effectivePlyNote(s, 1)?.why).toHaveLength(1);
      const coachHtml = renderCoach(s, true, true, false).html;
      expect(coachHtml).toContain(`Seed why (${visibleSource}).`);
      if (visibleSource === 'desktop') expect(coachHtml).toContain('Local engine');
    }

    for (const hiddenSource of ['lichess', 'cdb'] as const) {
      const s = makeState(hiddenSource);
      expect(cloudGradeAt(s, 1)).toBeNull();
      expect(cloudPlyPosition(s, 1)).toBeNull();
      expect(previewAt(s, 0)).toBeNull();
      expect(effectivePlyAnalysis(s, 1)).toBeNull();
      expect(effectivePlyNote(s, 1)).toBeNull();
      const coachHtml = renderCoach(s, true, true, false).html;
      expect(coachHtml).toContain('No engine analysis yet');
      expect(coachHtml).not.toContain(`Seed why (${hiddenSource}).`);
    }
  });

  it('discards late getReviewSeed responses after game switch or full engine analysis arrival', async () => {
    const game1 = bundle.game;
    const game2Bundle = await new FixtureSource().getBundle('game-2');
    const game2 = game2Bundle.game;

    const lateSeedForGame1 = makeDeferred<ReviewSeed>();
    const source = {
      kind: 'tauri',
      getBundle: vi.fn(async (id: string) => {
        if (id === game1.id) throw new Error(`game ${id} has not been analysed yet`);
        return game2Bundle;
      }),
      getGame: vi.fn(async () => game1),
      engineStatus: vi.fn(async () => ({ path: null, name: null, running: false, candidates: [], threads: 1, hash_mb: 32, queued: 0, active: null })),
      getReviewSeed: vi.fn((id: string) => {
        if (id === game1.id) return lateSeedForGame1.promise;
        return Promise.resolve({ openings: [], positions: {}, grades: {}, sources: {}, live_count: 0, total_positions: 1 });
      }),
      onAnalysisProgress: vi.fn(async () => () => undefined),
    } as unknown as AppSource;

    const store = new Store(initialState(1440, 900));
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    // 1) Switch games while game-1's seed is still in flight.
    const load1 = ctl.loadGame(game1.id);
    await ctl.loadGame(game2.id);
    await load1;
    lateSeedForGame1.resolve({
      openings: [null, { eco: 'C50', name: 'Stale Opening', book_plies: 1 }],
      positions: { 0: makeEval(game1.initial_fen, 'e2e4', 30) },
      grades: { 1: { analysis: bundle.analysis.plies[0]!, note: bundle.coach[0]! } },
      sources: { 0: 'desktop' },
      live_count: 1,
      total_positions: 2,
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(store.state.gameId).toBe(game2.id);
    expect(store.state.bundle).toBe(game2Bundle);
    expect(store.state.cloudPreview).toEqual({});
    expect(store.state.cloudGrades).toEqual({});

    // 2) Full bundle arrives while game-1's seed is still in flight -> late seed must be discarded.
    const lateSeedAfterBundle = makeDeferred<ReviewSeed>();
    let bundleAnalysed = false;
    source.getBundle = vi.fn(async () => {
      if (!bundleAnalysed) throw new Error(`game ${game1.id} has not been analysed yet`);
      return bundle;
    });
    source.getReviewSeed = vi.fn(() => lateSeedAfterBundle.promise);

    await ctl.loadGame(game1.id);
    expect(store.state.bundle?.analysis.plies).toEqual([]);
    bundleAnalysed = true;
    live.push({ gameId: game1.id, pass: 0, total: game1.moves.length + 1, depth: 12, status: 'partial', passes: 2 });
    await vi.waitFor(() => expect(store.state.bundle).toBe(bundle));

    lateSeedAfterBundle.resolve({
      openings: [null, { eco: 'A00', name: 'Should Be Ignored', book_plies: 1 }],
      positions: { 0: makeEval(game1.initial_fen, 'e2e4', 99) },
      grades: { 1: { analysis: bundle.analysis.plies[0]!, note: bundle.coach[0]! } },
      sources: { 0: 'desktop' },
      live_count: 1,
      total_positions: 2,
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(store.state.bundle).toBe(bundle);
    expect(store.state.cloudPreview).toEqual({});
    expect(store.state.cloudGrades).toEqual({});

    ctl.dispose();
    live.dispose();
  });

  it('coalesces rapid onAnalysisPartial bursts to 1 in-flight + 1 trailing getReviewSeed and ignores other game_ids', async () => {
    const game = bundle.game;
    const unanalysed = unanalysedBundle(game);
    let emitPartial!: (ev: AnalysisPartialEvent) => void;
    const seedCalls: ReturnType<typeof makeDeferred<ReviewSeed>>[] = [];

    const source = {
      kind: 'tauri',
      onAnalysisProgress: vi.fn(async () => () => undefined),
      onAnalysisPartial: vi.fn((cb: (ev: AnalysisPartialEvent) => void) => {
        emitPartial = cb;
        return () => undefined;
      }),
      getReviewSeed: vi.fn(() => {
        const d = makeDeferred<ReviewSeed>();
        seedCalls.push(d);
        return d.promise;
      }),
    } as unknown as AppSource;

    const store = new Store({
      ...initialState(1440, 900),
      gameId: game.id,
      bundle: unanalysed,
      screen: 'review',
    });
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    // Other game_id events are ignored.
    emitPartial({ game_id: 'other-game', evaluated: 3, total: 20 });
    expect(seedCalls).toHaveLength(0);

    // Rapid burst of 5 events for the active game -> 1 in-flight call immediately.
    for (let i = 1; i <= 5; i++) {
      emitPartial({ game_id: game.id, evaluated: i, total: game.moves.length + 1 });
    }
    expect(seedCalls).toHaveLength(1);

    const firstSeed: ReviewSeed = {
      openings: [null, { eco: 'B00', name: "King's Pawn Game", book_plies: 1 }],
      positions: { 0: makeEval(game.initial_fen, game.moves[0]!.uci, 20, 12) },
      grades: {},
      sources: { 0: 'desktop' },
      live_count: 1,
      total_positions: game.moves.length + 1,
    };
    const trailingSeed: ReviewSeed = {
      openings: [null, { eco: 'B00', name: "King's Pawn Game", book_plies: 1 }],
      positions: {
        0: makeEval(game.initial_fen, game.moves[0]!.uci, 22, 12),
        1: makeEval(game.moves[0]!.fen_after, game.moves[1]!.uci, -18, 12),
      },
      grades: {
        1: { analysis: bundle.analysis.plies[0]!, note: bundle.coach[0]! },
      },
      sources: { 0: 'desktop', 1: 'desktop' },
      live_count: 2,
      total_positions: game.moves.length + 1,
    };

    // Resolving the 1st call triggers exactly 1 trailing refresh.
    seedCalls[0]!.resolve(firstSeed);
    await vi.waitFor(() => expect(seedCalls).toHaveLength(2));

    // Resolving the trailing call triggers no further refreshes.
    seedCalls[1]!.resolve(trailingSeed);
    await vi.waitFor(() => expect(store.state.cloudGrades[1]).toBeDefined());
    await Promise.resolve();
    expect(seedCalls).toHaveLength(2);
    expect(store.state.cloudPreview[1]?.depth).toBe(12);

    ctl.dispose();
    live.dispose();
  });

  it('de-conflicts walkCloudOpening during desktop Pass 0 and sends debounced focusPly on goto to unseeded plies', async () => {
    const game = bundle.game;
    const unanalysed = unanalysedBundle(game);
    const reviewCloudEval = vi.fn(async (_id: string, ply: number) =>
      makeEval(ply === 0 ? game.initial_fen : game.moves[ply - 1]!.fen_after, game.moves[ply]?.uci ?? 'e7e5', 20, 20),
    );
    const prioritiseAnalysis = vi.fn(async () => true);

    const source = {
      kind: 'tauri',
      reviewCloudEval,
      prioritiseAnalysis,
      onAnalysisProgress: vi.fn(async () => () => undefined),
    } as unknown as AppSource;

    const store = new Store({
      ...initialState(1440, 900),
      gameId: game.id,
      bundle: unanalysed,
      screen: 'review',
      ply: 0,
      settings: { ...DEFAULT_SETTINGS, cloud_evals: true },
      pending: { id: game.id, game, phase: 'running', message: null, progress: null },
      cloudGrades: {
        1: { analysis: bundle.analysis.plies[0]!, note: bundle.coach[0]!, confirmed: true, source: 'desktop' },
      },
      cloudPreview: {
        0: makeEval(game.initial_fen, game.moves[0]!.uci, 20, 12),
        1: makeEval(game.moves[0]!.fen_after, game.moves[1]!.uci, -20, 12),
      },
    });
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    // 1) While Desktop Pass 0 is active, cloud opening walk yields to Worker seeding (0 readCloudPosition calls).
    store.set({ ply: 1 });
    await Promise.resolve();
    await ctl.gradeCloudOpening(game.id, (ctl as unknown as { loadToken: number }).loadToken);
    expect(reviewCloudEval).not.toHaveBeenCalled();

    // 2) When Pass 0 is not active, walkCloudOpening skips hydrated ply 1, fetches ply 2, and yields if Pass 0 starts mid-walk.
    store.set({ pending: { id: game.id, game, phase: 'noengine', message: null, progress: null } });
    reviewCloudEval.mockImplementationOnce(async (_id: string, ply: number) => {
      // Simulate Pass 0 becoming active while ply 2's read is in flight.
      store.set({ pending: { id: game.id, game, phase: 'running', message: null, progress: null } });
      return makeEval(game.moves[ply - 1]!.fen_after, game.moves[ply]?.uci ?? 'e7e5', 20, 20);
    });
    await vi.waitFor(() => expect(reviewCloudEval).toHaveBeenCalledTimes(1));
    expect(reviewCloudEval).toHaveBeenCalledWith(game.id, 2);
    await Promise.resolve();
    expect(reviewCloudEval).toHaveBeenCalledTimes(1);

    // 3) Navigating to seeded ply 1 does not send focusPly; navigating to unseeded plies debounces and sends latest ply.
    store.set({ pending: { id: game.id, game, phase: 'running', message: null, progress: null } });
    ctl.goto(1);
    await vi.advanceTimersByTimeAsync(150);
    expect(prioritiseAnalysis).not.toHaveBeenCalled();

    ctl.goto(10);
    await vi.advanceTimersByTimeAsync(16); // applies ply 10 frame, starts 120ms debounce
    await vi.advanceTimersByTimeAsync(60);
    expect(prioritiseAnalysis).not.toHaveBeenCalled();

    ctl.goto(12);
    await vi.advanceTimersByTimeAsync(16); // applies ply 12 frame, resets 120ms debounce
    expect(prioritiseAnalysis).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(120);
    expect(prioritiseAnalysis).toHaveBeenCalledTimes(1);
    expect(prioritiseAnalysis).toHaveBeenCalledWith(game.id, false, 12);

    ctl.dispose();
    live.dispose();
  });

  it('allows incoming desktop Pass-0 seed to surface after cloud_evals is turned off even when a deeper hidden cloud preview was cached', async () => {
    const game = bundle.game;
    const unanalysed = unanalysedBundle(game);
    let emitPartial!: (ev: AnalysisPartialEvent) => void;
    const desktopSeed: ReviewSeed = {
      openings: [null, { eco: 'B00', name: "King's Pawn Game", book_plies: 1 }],
      positions: {
        0: makeEval(game.initial_fen, game.moves[0]!.uci, 20, 12),
        1: makeEval(game.moves[0]!.fen_after, game.moves[1]!.uci, -20, 12),
      },
      grades: {
        1: { analysis: bundle.analysis.plies[0]!, note: bundle.coach[0]! },
      },
      sources: { 0: 'desktop', 1: 'desktop' },
      live_count: 2,
      total_positions: game.moves.length + 1,
    };

    const source = {
      kind: 'tauri',
      onAnalysisProgress: vi.fn(async () => () => undefined),
      onAnalysisPartial: vi.fn((cb: (ev: AnalysisPartialEvent) => void) => {
        emitPartial = cb;
        return () => undefined;
      }),
      getReviewSeed: vi.fn(async () => desktopSeed),
    } as unknown as AppSource;

    const store = new Store({
      ...initialState(1440, 900),
      gameId: game.id,
      bundle: unanalysed,
      screen: 'review',
      settings: { ...DEFAULT_SETTINGS, cloud_evals: false },
      // Deeper (depth 60) Lichess preview + grade left over from when cloud_evals was previously on.
      cloudPreview: {
        0: makeEval(game.initial_fen, game.moves[0]!.uci, 25, 60),
        1: makeEval(game.moves[0]!.fen_after, game.moves[1]!.uci, -25, 60),
      },
      cloudPreviewSources: { 0: 'lichess', 1: 'lichess' },
      cloudGrades: {
        1: { analysis: bundle.analysis.plies[0]!, note: bundle.coach[0]!, confirmed: true, source: 'lichess' },
      },
    });
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    // Before Pass 0 desktop seed arrives, hidden lichess grade must stay hidden.
    expect(cloudGradeAt(store.state, 1)).toBeNull();

    // Pass 0 emits partial desktop evals (depth 12 < 60).
    emitPartial({ game_id: game.id, evaluated: 2, total: game.moves.length + 1 });
    await vi.waitFor(() => expect(source.getReviewSeed).toHaveBeenCalledTimes(1));
    await Promise.resolve();

    // Desktop Pass-0 grade & position MUST now be visible!
    expect(cloudGradeAt(store.state, 1)?.source).toBe('desktop');
    expect(previewAt(store.state, 0)?.evaluation.depth).toBe(12);

    desktopSeed.sources = { 0: 'lichess', 1: 'lichess' };
    desktopSeed.positions[0] = { ...desktopSeed.positions[0]!, depth: 60 };
    emitPartial({ game_id: game.id, evaluated: 3, total: game.moves.length + 1 });
    await vi.waitFor(() => expect(source.getReviewSeed).toHaveBeenCalledTimes(2));
    await Promise.resolve();
    expect(cloudGradeAt(store.state, 1)?.source).toBe('desktop');
    expect(previewAt(store.state, 0)?.evaluation.depth).toBe(12);

    ctl.dispose();
    live.dispose();
  });
});
