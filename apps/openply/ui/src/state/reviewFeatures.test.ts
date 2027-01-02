import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Chess } from 'chess.js';
import { exploreSteps } from '../logic/exploreLine';
import type { ThreatReport } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import { readReviewBookmarks } from '../data/reviewBookmarks';
import { boardModel } from './boardModel';
import { Controller } from './actions';
import { reviewCoachView } from './coachContext';
import { LiveModel } from './live';
import { activeFen, displayedScore, gradeExplainShown, isSpoilerHidden } from './selectors';
import { initialState, Store } from './store';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';
import { renderCoach } from '../ui/coach';
import { renderControls } from '../ui/controls';
import { renderAnnotatedPgn } from '../logic/pgnExport';
import { classifyTablebaseResponse } from '../logic/tablebase';
import { createBranchFromUcis, updateNodeNote } from '../logic/variationTree';

function stubStorage(): void {
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
    removeItem: (k: string) => values.delete(k),
  });
  vi.stubGlobal('window', {
    setTimeout: globalThis.setTimeout.bind(globalThis),
    clearTimeout: globalThis.clearTimeout.bind(globalThis),
    setInterval: globalThis.setInterval.bind(globalThis),
    clearInterval: globalThis.clearInterval.bind(globalThis),
  });
}

async function gotoFlush(ctl: Controller, ply: number): Promise<void> {
  ctl.goto(ply);
  await new Promise((r) => setTimeout(r, 30));
}

async function setupController(gameCount = 4): Promise<{
  source: PreviewSource;
  store: Store;
  ctl: Controller;
  gameId: string;
}> {
  const source = new PreviewSource(gameCount);
  const games = await source.listGames();
  const gameId = games[0]!.id;
  const store = new Store(initialState(1280, 800));
  const ctl = new Controller(store, source, new LiveModel(source));
  await ctl.loadGame(gameId, 1);
  return { source, store, ctl, gameId };
}

describe('Review 10 features end-to-end through Controller', () => {
  beforeEach(() => {
    stubStorage();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const explored = async () => {
    const made = await setupController();
    const { source, store, ctl } = made;
    source.analysePosition = vi.fn(async (fen: string, depth: number) => {
      const lines = new Chess(fen).moves({ verbose: true }).slice(0, 3).map((m, i) => (
        { uci: m.lan, score: { kind: 'cp' as const, value: 20 - i }, pv: [m.lan], depth, nodes: null }));
      return { fen, depth, lines };
    });
    await gotoFlush(ctl, 0);
    const sans = () => exploreSteps(store.state.explore!).slice(1).map((step) => step.feedback?.san);
    return { ...made, sans, settle: () => new Promise((r) => setTimeout(r, 40)) };
  };

  it('steps through an explored variation with the arrow keys and keeps its moves', async () => {
    const { store, ctl, sans } = await explored();
    for (const uci of ['d2d4', 'd7d5', 'c2c4', 'e7e6']) ctl.exploreMove(uci);
    ctl.handleKey('prev');
    ctl.handleKey('prev');
    expect(store.state.explore?.history).toHaveLength(3);
    expect(sans()).toEqual(['d4', 'd5', 'c4', 'e6']);
    expect(activeFen(store.state)).toBe(store.state.explore?.history[2]?.fen);
    ctl.handleKey('first');
    ctl.handleKey('prev');
    expect(store.state.explore?.history, 'the line stays at its start').toHaveLength(1);
    ctl.handleKey('last');
    ctl.handleKey('next');
    expect(store.state.explore?.history).toHaveLength(5);

    // Playing the same move again goes on; another one takes its place from there.
    ctl.exploreStep(2);
    ctl.exploreMove('c2c4');
    expect(sans()).toEqual(['d4', 'd5', 'c4', 'e6']);
    ctl.exploreStep(2);
    ctl.exploreMove('g1f3');
    expect(sans()).toEqual(['d4', 'd5', 'Nf3']);
    expect(store.state.ply).toBe(0);
    ctl.exitExplore();
    expect(store.state.explore).toBeNull();
  });

  it('grades a move that was left before its search was done once the board is back on it', async () => {
    const { store, ctl, settle } = await explored();
    for (const uci of ['a2a3', 'h7h6', 'h2h3']) ctl.exploreMove(uci);
    await settle();
    expect(store.state.explore?.history[2]?.feedback?.graded).toBeFalsy();
    for (const i of [0, 1, 2, 3]) {
      ctl.exploreStep(i);
      await settle();
    }
    expect(exploreSteps(store.state.explore!).slice(1).map((step) => step.feedback?.graded)).toEqual([true, true, true]);
  });

  it('evaluates the missing parent when moves are played faster than the search or via a multi-move engine line', async () => {
    const { source, store, ctl } = await explored();
    const baseAnalyse = source.analysePosition.bind(source);
    // Delay searches so fast moves cancel intermediate ones before they finish.
    source.analysePosition = vi.fn((fen: string, depth: number) =>
      new Promise<Awaited<ReturnType<typeof baseAnalyse>>>((resolve) => setTimeout(() => resolve(baseAnalyse(fen, depth)), 20)),
    );
    const waitReady = async () => {
      for (let i = 0; i < 40; i += 1) {
        if (store.state.explore?.feedback?.status === 'ready' && store.state.explore?.feedback?.graded) return;
        await new Promise((r) => setTimeout(r, 20));
      }
    };

    for (const uci of ['a2a3', 'a7a6', 'h2h3']) ctl.exploreMove(uci);
    await waitReady();
    expect(store.state.explore?.feedback?.analysis?.san).toBe('h3');
    expect(store.state.explore?.feedback?.graded).toBe(true);
    expect(store.state.explore?.history.at(-2)?.evaluation).not.toBeNull();

    // Multi-move engine line click whose moves are not in the shallow cached PV.
    const nextMoves = ['h7h6', 'b2b3', 'b7b6', 'c2c3'];
    ctl.exploreLine(nextMoves);
    await waitReady();
    expect(store.state.explore?.feedback?.analysis?.san).toBe('c3');
    expect(store.state.explore?.feedback?.graded).toBe(true);
    expect(store.state.explore?.history.at(-2)?.evaluation).not.toBeNull();
  });

  it('shows the whole coach note of an explored move', async () => {
    const { store, ctl, settle } = await explored();
    ctl.exploreMove('d2d4');
    await settle();
    const ex = store.state.explore!;
    const words = (text: string) => [{ kind: 'text' as const, text }];
    const feedback = { ...ex.feedback!, note: { ...ex.feedback!.note!, aside: words('ASIDE'), deeper: [words('DEEPER')] } };
    const shown = (moves: number, deeperOpen: boolean) => renderCoach({
      ...store.state, deeperOpen, layout: { ...store.state.layout, moves }, explore: { ...ex, feedback },
    }).html;
    expect(shown(300, false)).toContain('ASIDE');
    expect(shown(300, false)).toContain('DEEPER');
    expect(shown(0, false)).toContain('data-action="deeper"');
    expect(shown(0, false)).not.toContain('DEEPER');
    expect(shown(0, true)).toContain('DEEPER');
  });

  it('shows two engine lines for an explored position only when asked, and remembers it', async () => {
    const { source, store, ctl, settle } = await explored();
    ctl.exploreMove('d2d4');
    await settle();
    expect(renderCoach(store.state).html).not.toContain('vd-lines');
    ctl.toggleVariationLines();
    await settle();
    expect(source.analysePosition).toHaveBeenLastCalledWith(store.state.explore?.fen, 16);
    expect(renderCoach(store.state).html.match(/<li><b>/g)).toHaveLength(2);
    expect(initialState(1280, 800).variationLines.on).toBe(true);
    ctl.exploreLine([store.state.variationLines.evaluation!.lines[1]!.uci]);
    await settle();
    expect(store.state.explore?.history).toHaveLength(3);
    expect(store.state.variationLines.evaluation?.fen).toBe(store.state.explore?.fen);
    ctl.toggleVariationLines();
    expect(initialState(1280, 800).variationLines.on).toBe(false);
  });

  it('goes on exploring from the shown line instead of dropping it', async () => {
    const { store, ctl } = await explored();
    await gotoFlush(ctl, 9);
    ctl.show();
    const line = store.state.variation!;
    store.set({ variation: { ...line, idx: 2 } });
    ctl.startExplore();
    expect(store.state.explore?.fen).toBe(line.fens[2]);
    expect(store.state.explore?.history).toHaveLength(3);
    expect(store.state.explore?.from).toBe(9);
  });

  it('1. Compare candidate moves steps each continuation independently from the same position', async () => {
    const { store, ctl } = await setupController();
    const bundle = store.state.bundle!;
    const target = bundle.analysis.plies.find((p) => (bundle.positions[p.ply - 1]?.lines.length ?? 0) >= 2)
      ?? bundle.analysis.plies[2]!;
    await gotoFlush(ctl, target.ply);
    ctl.openCompare();

    const cmp = store.state.compare;
    expect(cmp).not.toBeNull();
    expect(cmp!.candidates.length).toBeGreaterThanOrEqual(2);
    const first = cmp!.candidates[0]!;
    const second = cmp!.candidates[1]!;
    expect(first.fens[0]).toBe(second.fens[0]);

    const firstStartIdx = first.idx;
    const secondStartIdx = second.idx;
    if (first.ucis.length > 1) {
      ctl.stepCompareCandidate(first.id, 1);
      expect(store.state.compare!.candidates[0]!.idx).toBe(Math.min(firstStartIdx + 1, first.ucis.length));
      expect(store.state.compare!.candidates[1]!.idx).toBe(secondStartIdx);
    }
    ctl.jumpCompareCandidate(second.id, 0);
    expect(store.state.compare!.activeId).toBe(second.id);
    expect(activeFen(store.state)).toBe(second.fens[0]);
    ctl.exploreFromCompare(first.id);
    expect(store.state.explore).not.toBeNull();
    expect(store.state.compare).toBeNull();
  });

  it('2. Show opponent threat demonstrates threat, punishment, and defence tabs', async () => {
    const { source, store, ctl } = await setupController();
    const customThreat: ThreatReport = {
      fen_before: store.state.bundle!.positions[0]!.fen_before,
      fen_after: store.state.bundle!.positions[0]!.fen_after,
      threat: {
        fen_start: store.state.bundle!.positions[0]!.fen_before,
        ucis: [store.state.bundle!.analysis.plies[1]!.uci],
        sans: [store.state.bundle!.analysis.plies[1]!.san],
        score: { kind: 'cp', value: 180 },
        arrows: [],
      },
      punishment: {
        fen_start: store.state.bundle!.positions[0]!.fen_after,
        ucis: [store.state.bundle!.analysis.plies[1]!.uci],
        sans: [store.state.bundle!.analysis.plies[1]!.san],
        score: { kind: 'cp', value: 220 },
        arrows: [],
      },
      defence: null,
      defence_supported: false,
      threat_note: 'Opponent threatens immediate counterplay.',
      punishment_note: 'After your move, opponent punishes directly.',
      defence_note: 'No engine-supported defence was found.',
    };
    vi.spyOn(source, 'reviewThreat').mockResolvedValue(customThreat);

    await gotoFlush(ctl, 1);
    await ctl.openThreat();
    expect(store.state.threat).not.toBeNull();
    expect(store.state.threat!.loading).toBe(false);
    expect(store.state.threat!.report?.defence_supported).toBe(false);

    ctl.selectThreatTab('punishment');
    expect(store.state.threat!.tab).toBe('punishment');
    ctl.selectThreatTab('defence');
    expect(store.state.threat!.tab).toBe('defence');
    expect(store.state.threat!.ucis).toEqual([]);
    ctl.closeThreat();
    expect(store.state.threat).toBeNull();
  });

  it('3. Play out position vs Stockfish and compare continuation afterward', async () => {
    const { source, store, ctl, gameId } = await setupController();
    await gotoFlush(ctl, 2);
    const finish = vi.spyOn(source, 'practiceFinish');
    await ctl.startPlayout({ rating: 1600, userColor: 'w' });
    expect(store.state.playout).not.toBeNull();
    expect(store.state.playout!.fromPly).toBe(2);

    const legal = [...boardModel(store.state).dests.entries()];
    expect(legal.length).toBeGreaterThan(0);
    const [orig, dests] = legal[0]!;
    await ctl.playoutMove(`${orig}${dests[0]!}`);
    expect(store.state.playout!.moves.length).toBeGreaterThanOrEqual(1);

    await ctl.finishPlayout();
    const saved = finish.mock.calls.at(-1)?.[0];
    expect(saved?.origin).toMatchObject({ game_id: gameId, ply: 2 });
    expect(saved?.origin?.label).toContain(' vs ');
    const cmp = store.state.playout!.comparison;
    expect(cmp).not.toBeNull();
    expect(cmp!.rows.length).toBeGreaterThanOrEqual(1);
    expect(ctl.savePlayoutAsBranch('My playout try')).toBe(true);
    expect(readReviewBookmarks()[0]?.branches?.[0]?.name).toBe('My playout try');
  });

  it('4. Replay without spoilers hides evals/grades before reveal and shows choices afterward', async () => {
    const { store, ctl } = await setupController();
    ctl.startSpoilerFree('both');
    expect(isSpoilerHidden(store.state)).toBe(true);
    expect(displayedScore(store.state)).toBeNull();
    const bmBefore = boardModel(store.state);
    expect(bmBefore.mode).toBe('spoiler');
    expect(bmBefore.badge).toBeNull();
    expect(bmBefore.shapes).toEqual([]);

    const origMove = store.state.bundle!.game.moves[0]!;
    ctl.spoilerMove(origMove.uci);
    expect(store.state.ply).toBe(1);
    expect(store.state.spoilerFree!.choices[1]?.matchedOriginal).toBe(true);
    expect(displayedScore(store.state)).toBeNull();

    ctl.revealSpoilerFree();
    expect(isSpoilerHidden(store.state)).toBe(false);
    expect(displayedScore(store.state)).not.toBeNull();
  });

  it('4b. Exploring in spoiler-free replay hides spoilers and lets Next / ArrowRight return to the game', async () => {
    const { store, ctl, settle } = await explored();
    ctl.startSpoilerFree('b');
    ctl.exploreMove('g2g4');
    await settle();

    // No grade badge, no best-move or coach arrows, no eval score.
    const bm = boardModel(store.state);
    expect(bm.badge).toBeNull();
    expect(bm.shapes).toEqual([]);
    expect(displayedScore(store.state)).toBeNull();

    // Controls keep Next enabled with a "Back to game" label and coach explains how to leave.
    const controls = renderControls(store.state);
    const nextBtn = controls.match(/<button[^>]*data-action="next"[^>]*>/)?.[0] ?? '';
    expect(nextBtn).not.toContain('disabled');
    expect(nextBtn).toContain('Back to game position');
    const coachHtml = renderCoach(store.state).html;
    expect(coachHtml).toContain('return to the game');

    // Stepping back stays inside the explored line; stepping forward to the end and once more exits explore.
    ctl.handleKey('prev');
    expect(store.state.explore?.history).toHaveLength(1);
    expect(store.state.explore?.future).toHaveLength(1);
    ctl.handleKey('next');
    expect(store.state.explore?.history).toHaveLength(2);
    expect(store.state.explore?.future).toHaveLength(0);
    ctl.handleKey('next');
    expect(store.state.explore).toBeNull();
    expect(isSpoilerHidden(store.state)).toBe(true);
  });

  it('5. Save variation tree attaches named branches with notes and reloads them into Explore', async () => {
    const { store, ctl } = await setupController();
    const rootFen = store.state.bundle!.positions[1]!.fen_after;
    let branch = createBranchFromUcis('Sideline', rootFen, ['g1f3', 'b8c6'])!;
    branch = updateNodeNote(branch, branch.moves[0]!.id, 'Develops with tempo');

    const saved = ctl.attachBranchToBookmark(2, branch);
    expect(saved[0]!.branches![0]!.name).toBe('Sideline');

    ctl.loadSavedBranch(saved[0]!, saved[0]!.branches![0]!, branch.moves[0]!.children[0]!.id);
    expect(store.state.explore).not.toBeNull();
    expect(store.state.explore!.from).toBe(2);
    expect(store.state.explore!.history.length).toBe(3);
  });

  it('6. Tablebase view handles opt-in, 50-move rule win vs draw, and refreshes on navigation', async () => {
    const { source, store, ctl } = await setupController();
    const tbFen = '8/8/8/8/8/5k2/p7/R5K1 w - - 80 60';
    const tbSpy = vi.spyOn(source, 'reviewTablebase').mockResolvedValue(
      classifyTablebaseResponse(
        tbFen,
        {
          category: 'cursed-win',
          dtm: 25,
          dtz: 25,
          checkmate: false,
          stalemate: false,
          insufficient_material: false,
          moves: [
            { uci: 'a1e1', san: 'Re1', category: 'loss', dtm: -24, dtz: -24, checkmate: false },
            { uci: 'a1a2', san: 'Rxa2', category: 'loss', dtm: -10, dtz: -10, checkmate: false },
          ],
        },
        true,
      ),
    );

    ctl.toggleTablebase();
    await Promise.resolve();
    expect(store.state.tablebase.open).toBe(true);
    expect(store.state.tablebase.report?.outcome).toBe('win');
    expect(store.state.tablebase.report?.moves.find((m) => m.uci === 'a1e1')?.fifty_move_draw).toBe(true);

    await gotoFlush(ctl, 2);
    await Promise.resolve();
    expect(tbSpy).toHaveBeenCalledTimes(2);
  });

  it('7. Find this position in my games uses Review lookup without calling getInsights', async () => {
    const { source, store, ctl, gameId } = await setupController(4);
    const insightsSpy = vi.spyOn(source, 'getInsights');
    const findSpy = vi.spyOn(source, 'reviewFindPosition');

    await gotoFlush(ctl, 0);
    ctl.toggleFindInGames();
    await vi.waitFor(() => expect(store.state.positionMatches.loading).toBe(false));
    await vi.waitFor(() => expect(store.state.positionMatches.result).not.toBeNull());

    expect(findSpy).toHaveBeenCalledTimes(1);
    expect(insightsSpy).not.toHaveBeenCalled();
    expect(store.state.positionMatches.result!.matches.some((m) => m.game_id === gameId && m.ply === 0)).toBe(true);
  });

  it('8. Explain the grade tracks deeper-pass grade changes during refresh()', async () => {
    const { source, store, ctl, gameId } = await setupController();
    await gotoFlush(ctl, 1);
    // Open on its own while the move list has its own column; the reader's choice wins.
    expect(gradeExplainShown(store.state)).toBe(store.state.layout.moves > 0);
    if (gradeExplainShown(store.state)) ctl.toggleGradeExplain();
    expect(gradeExplainShown(store.state)).toBe(false);
    ctl.toggleGradeExplain();
    expect(store.state.gradeExplainOpen).toBe(true);

    const cur = structuredClone(store.state.bundle!);
    const first = cur.analysis.plies[0]!;
    const flippedClass = first.class === 'best' ? 'inaccuracy' : 'best';
    const updated = structuredClone(cur);
    updated.analysis.depth = cur.analysis.depth + 6;
    updated.analysis.plies[0] = { ...first, class: flippedClass };
    updated.positions[0] = { ...updated.positions[0]!, depth: cur.positions[0]!.depth + 6 };
    vi.spyOn(source, 'getBundle').mockResolvedValue(updated);

    ctl.onProgress({
      gameId,
      pass: 1,
      total: updated.game.moves.length + 1,
      depth: updated.analysis.depth,
      status: 'complete',
    });
    await vi.waitFor(() => expect(store.state.gradeChanges[1]).toBeDefined());
    expect(store.state.gradeChanges[1]).toEqual(
      expect.objectContaining({
        ply: 1,
        fromClass: first.class,
        toClass: flippedClass,
      }),
    );
  });

  it('9. Pin a comparison board preserves pinned position across navigation and jumps back', async () => {
    const { store, ctl } = await setupController();
    await gotoFlush(ctl, 3);
    const fenAt3 = activeFen(store.state);
    ctl.pinCurrentBoard();
    expect(store.state.pinnedBoard?.fen).toBe(fenAt3);
    expect(store.state.pinnedBoard?.ply).toBe(3);

    await gotoFlush(ctl, 1);
    expect(store.state.ply).toBe(1);
    expect(store.state.pinnedBoard?.fen).toBe(fenAt3);

    ctl.jumpToPinnedBoard();
    await new Promise((r) => setTimeout(r, 30));
    expect(store.state.ply).toBe(3);
    ctl.unpinBoard();
    expect(store.state.pinnedBoard).toBeNull();
  });

  it('10. Export annotated PGN writes grades, branches, and notes and verifies reimport', async () => {
    const { source, store } = await setupController();
    const bundle = store.state.bundle!;
    const rendered = renderAnnotatedPgn(bundle, {
      game_id: bundle.game.id,
      include_grades: true,
      selected_classes: ['best', 'inaccuracy', 'mistake', 'miss', 'blunder', 'brilliant', 'great'],
      include_evals: true,
      include_clocks: true,
      include_coach_notes: true,
      variations: [],
      notes: [{ ply: 1, text: 'Opening check' }],
    });
    expect(rendered.verified).toBe(true);
    expect(rendered.pgn).toContain('Opening check');
    const verified = await source.exportAnnotatedPgn!({
      game_id: bundle.game.id,
      include_grades: true,
      selected_classes: ['blunder', 'mistake', 'inaccuracy'],
      include_evals: false,
      include_clocks: false,
      include_coach_notes: false,
      variations: [],
      notes: [{ ply: 1, text: 'Key moment' }],
    });
    expect(verified.verified).toBe(true);
    expect(verified.pgn).toContain('Key moment');
  });

  it('11. Cloud-graded unanalysed moves support expanded coach, Show, Retry, boardModel, and Ask Coach context', async () => {
    const { source, store, ctl } = await setupController();
    const analysed = store.state.bundle!;
    const target = analysed.analysis.plies.find(
      (p) => (p.class === 'blunder' || p.class === 'mistake') && p.best_uci && p.best_uci !== p.uci,
    )!;
    const ply = target.ply;
    const beforePos = analysed.positions[ply - 1]!;
    const afterPos = analysed.positions[ply]!;
    const note = analysed.coach[ply - 1]!;

    const beforeLines = beforePos.lines.length >= 2
      ? beforePos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 24, nodes: null }))
      : [
          { uci: target.best_uci!, score: { kind: 'cp' as const, value: 80 }, pv: [target.best_uci!, afterPos.lines[0]?.uci ?? 'e7e5'], depth: 24, nodes: null },
          { uci: target.uci, score: { kind: 'cp' as const, value: -200 }, pv: [target.uci], depth: 24, nodes: null },
        ];
    const afterLines = afterPos.lines.length > 0 && afterPos.lines[0]!.pv.length > 0
      ? afterPos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 24, nodes: null }))
      : [{ uci: 'e7e5', score: { kind: 'cp' as const, value: 200 }, pv: ['e7e5'], depth: 24, nodes: null }];

    const unanalysed = unanalysedBundle(analysed.game);
    expect(hasEngineAnalysis(unanalysed)).toBe(false);

    store.set({
      bundle: unanalysed,
      screen: 'review',
      ply,
      deeperOpen: true,
      gradeExplainOpen: true,
      settings: { ...store.state.settings, cloud_evals: true, coach_ai_provider: 'ollama' },
      cloudGrades: {
        [ply]: {
          analysis: target,
          note: {
            ...note,
            why: note.why.length ? note.why : [{ kind: 'text', text: 'Allows tactics.' }],
            deeper: note.deeper.length ? note.deeper : [[{ kind: 'text', text: 'Engine prefers another move.' }]],
            replies: [
              { question: 'why', answer: [{ kind: 'text', text: 'Leaves a piece undefended.' }] },
            ],
          },
          confirmed: true,
        },
      },
      cloudPreview: {
        [ply - 1]: { fen: beforePos.fen_before, depth: 24, lines: beforeLines },
        [ply]: { fen: afterPos.fen_before, depth: 24, lines: afterLines },
      },
    });

    // boardModel renders move-class badge and best-move green arrow.
    const bm = boardModel(store.state);
    expect(bm.badge).toEqual({ square: target.uci.slice(2, 4), cls: target.class });
    expect(bm.shapes.some((sh) => sh.brush === 'green' && sh.orig === target.best_uci!.slice(0, 2) && sh.dest === target.best_uci!.slice(2, 4))).toBe(true);

    // coachContext provides ply-specific starters and built-in replies.
    const coachView = reviewCoachView(store.state, true);
    expect(coachView.starters.some((q) => q.includes(target.san))).toBe(true);
    expect(coachView.builtIn?.replies).toHaveLength(1);

    // renderCoach displays expanded controls + Retry + Show + difficulty + Why this grade?
    const card = renderCoach(store.state, true, true, true, 'why').html;
    expect(card).toContain('class="badge-btn"');
    expect(card).toContain('class="why"');
    expect(card).toContain('class="coach-reply-hint"');
    expect(card).toContain('data-action="studyLines"');
    expect(card).toContain('class="coach-meta"');
    expect(card).toContain('class="ge-dock is-open"');
    expect(card).toContain('data-action="toggleShow"');
    expect(card).toContain('data-action="retry"');

    // Controller.toggleShow() plays the cloud continuation.
    ctl.toggleShow();
    expect(store.state.variation?.kind).toBe('show');
    expect(store.state.variation?.ucis.length).toBeGreaterThan(0);
    ctl.toggleShow();
    expect(store.state.variation).toBeNull();

    // Controller.startRetry() enters Retry card and boardModel retry target, then solves it.
    ctl.startRetry();
    expect(store.state.retry).toMatchObject({ ply, status: 'try' });
    const retryCard = renderCoach(store.state).html;
    expect(retryCard).toContain('Find a better move');
    const retryBoard = boardModel(store.state);
    expect(retryBoard.mode).toBe('retry');
    expect(retryBoard.movableColor).toBe(target.color);
    expect(retryBoard.dests.get(target.best_uci!.slice(0, 2))).toContain(target.best_uci!.slice(2, 4));
    ctl.retryMove(target.best_uci!);
    expect(store.state.retry?.status).toBe('solved');
    ctl.endRetry();
    expect(store.state.retry).toBeNull();
    expect(source).toBeDefined();
  });
});
