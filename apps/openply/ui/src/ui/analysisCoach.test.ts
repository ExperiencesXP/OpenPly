import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, type PositionEvaluation, type Score } from '../data/types';
import type { BranchGrade, BranchGradeInput } from '../data/appTypes';
import { AnalysisTree, type AnalysisNode } from '../logic/analysisTree';
import { AnalysisView } from './analysisView';

interface FakeEl {
  hidden: boolean;
  dataset: Record<string, string>;
  innerHTML: string;
  firstElementChild: object | null;
  toggleAttribute(name: string, force?: boolean): boolean;
}

function fakeEl(): FakeEl {
  const el: FakeEl = {
    hidden: false,
    dataset: {},
    innerHTML: '',
    get firstElementChild() {
      return this.innerHTML ? {} : null;
    },
    toggleAttribute: () => false,
  };
  return el;
}

interface ViewInternals {
  tree: AnalysisTree;
  built: boolean;
  active: boolean;
  reviewMode: boolean;
  evals: Map<string, { evaluation: PositionEvaluation; source: 'local' | 'cloud' | 'tablebase' }>;
  evalRevs: Map<string, number>;
  evalSeq: number;
  grades: Map<string, { analysis: BranchGrade['analysis']; note: BranchGrade['note']; key: string }>;
  graded: Map<string, { analysis: BranchGrade['analysis']; note: BranchGrade['note']; key: string }>;
  board: { badge: ReturnType<typeof vi.fn> };
  $: (id: string) => FakeEl;
  setEval(fen: string, result: { evaluation: PositionEvaluation; source: 'local' | 'cloud' | 'tablebase' }): void;
  grade(node: AnalysisNode): { analysis: BranchGrade['analysis']; note: BranchGrade['note']; key: string } | null;
  renderCoach(): void;
  patchMovesForFen(fen: string): void;
  whiteScore(ev: { evaluation: PositionEvaluation; source: 'local' | 'cloud' | 'tablebase' } | undefined, fen?: string): Score | null;
}

function makeEval(fen: string, uci: string, score: Score, depth = 16): PositionEvaluation {
  return { fen, depth, lines: [{ uci, score, pv: [uci], depth, nodes: null }] };
}

function makeView(gradeBranchMove?: (input: BranchGradeInput) => Promise<BranchGrade>) {
  const coachEl = fakeEl();
  const badge = vi.fn();
  const view = new AnalysisView({} as HTMLElement, {
    source: { gradeBranchMove },
    getSettings: () => ({ ...DEFAULT_SETTINGS }),
    ownNames: () => new Set<string>(),
    gamesChanged: () => undefined,
    go: () => undefined,
    toast: () => undefined,
  } as unknown as ConstructorParameters<typeof AnalysisView>[1]);
  const inside = view as unknown as ViewInternals;
  inside.built = true;
  inside.active = true;
  inside.reviewMode = true;
  inside.board = { badge };
  inside.$ = (id: string) => (id === 'anCoach' ? coachEl : fakeEl());
  inside.patchMovesForFen = vi.fn();
  return { inside, coachEl, badge };
}

beforeEach(() => {
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined });
});
afterEach(() => vi.unstubAllGlobals());

describe('AnalysisView coach card and grading', () => {
  it('redraws the coach card after stepping back to the root and forward again', () => {
    const { inside, coachEl } = makeView();
    const e4 = inside.tree.play('e2e4')!;
    inside.setEval(inside.tree.root.fen, { evaluation: makeEval(inside.tree.root.fen, 'e2e4', { kind: 'cp', value: 30 }), source: 'local' });
    inside.setEval(e4.fen, { evaluation: makeEval(e4.fen, 'e7e5', { kind: 'cp', value: -30 }), source: 'local' });

    inside.renderCoach();
    expect(coachEl.innerHTML).toContain('an-coach-head');
    expect(coachEl.dataset['cls']).toBe('best');

    // Step to root: writes "Play or step to a move...".
    inside.tree.goTo(inside.tree.root.id);
    inside.renderCoach();
    expect(coachEl.innerHTML).toContain('Play or step to a move');

    // Step back to e4: must NOT keep the stale root text.
    inside.tree.goTo(e4.id);
    inside.renderCoach();
    expect(coachEl.innerHTML).toContain('an-coach-head');
    expect(coachEl.innerHTML).not.toContain('Play or step to a move');
    expect(coachEl.dataset['cls']).toBe('best');
  });

  it('grades checkmate, stalemate and dead draws when the terminal position has no engine lines', () => {
    // 1. Checkmate (4. Qxf7#)
    const mateCase = makeView();
    mateCase.inside.tree = new AnalysisTree('r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4');
    const mateNode = mateCase.inside.tree.play('h5f7')!;
    mateCase.inside.setEval(mateCase.inside.tree.root.fen, {
      evaluation: makeEval(mateCase.inside.tree.root.fen, 'h5f7', { kind: 'mate', value: 1 }),
      source: 'local',
    });
    mateCase.inside.setEval(mateNode.fen, {
      evaluation: { fen: mateNode.fen, depth: 18, lines: [] },
      source: 'local',
    });
    mateCase.inside.renderCoach();
    expect(mateCase.coachEl.dataset['cls']).toBe('best');
    expect(mateCase.coachEl.innerHTML).toContain('Qxf7#');
    expect(mateCase.coachEl.innerHTML).not.toContain('Grading');
    expect(mateCase.badge).toHaveBeenCalledWith({ square: 'f7', cls: 'best' });
    expect(mateCase.inside.whiteScore(mateCase.inside.evals.get(mateNode.fen), mateNode.fen)).toEqual({ kind: 'mate', value: 1 });

    // 2. Stalemate from a winning position
    const staleCase = makeView();
    staleCase.inside.tree = new AnalysisTree('7k/5Q2/8/6K1/8/8/8/8 w - - 0 1');
    const staleNode = staleCase.inside.tree.play('f7g6')!;
    staleCase.inside.setEval(staleCase.inside.tree.root.fen, {
      evaluation: makeEval(staleCase.inside.tree.root.fen, 'f7f8', { kind: 'mate', value: 2 }),
      source: 'local',
    });
    staleCase.inside.setEval(staleNode.fen, {
      evaluation: { fen: staleNode.fen, depth: 18, lines: [] },
      source: 'local',
    });
    staleCase.inside.renderCoach();
    expect(staleCase.coachEl.dataset['cls']).toBe('blunder');
    expect(staleCase.inside.whiteScore(staleCase.inside.evals.get(staleNode.fen), staleNode.fen)).toEqual({ kind: 'cp', value: 0 });

    // 3. Dead draw by insufficient material (K vs K)
    const drawCase = makeView();
    drawCase.inside.tree = new AnalysisTree('4k3/8/8/4n3/4K3/8/8/8 w - - 0 1');
    const drawNode = drawCase.inside.tree.play('e4e5')!;
    drawCase.inside.setEval(drawCase.inside.tree.root.fen, {
      evaluation: makeEval(drawCase.inside.tree.root.fen, 'e4e5', { kind: 'cp', value: 0 }),
      source: 'local',
    });
    drawCase.inside.renderCoach();
    expect(drawCase.coachEl.dataset['cls']).toBe('best');
    expect(drawCase.inside.whiteScore(undefined, drawNode.fen)).toEqual({ kind: 'cp', value: 0 });
  });

  it('says a move is being graded, not a guess, and asks a failing backend once per search', async () => {
    const gradeBranchMove = vi.fn(async (): Promise<BranchGrade> => { throw new Error('backend unavailable'); });
    const { inside, coachEl, badge } = makeView(gradeBranchMove);
    const e4 = inside.tree.play('e2e4')!;
    inside.setEval(inside.tree.root.fen, { evaluation: makeEval(inside.tree.root.fen, 'd2d4', { kind: 'cp', value: 80 }), source: 'local' });
    inside.setEval(e4.fen, { evaluation: makeEval(e4.fen, 'e7e5', { kind: 'cp', value: 20 }), source: 'local' });
    inside.renderCoach();
    expect(coachEl.innerHTML).toContain('Grading e4');
    expect(badge).toHaveBeenLastCalledWith(null);
    await new Promise((r) => setTimeout(r, 10));
    inside.renderCoach();
    await new Promise((r) => setTimeout(r, 10));
    expect(gradeBranchMove).toHaveBeenCalledTimes(1);
    expect(coachEl.dataset['cls']).toBeUndefined();
    expect(coachEl.innerHTML).toContain('backend unavailable');
  });

  it('keeps an earlier backend grade when a deeper gradeBranchMove request fails', async () => {
    let fail = false;
    const gradeBranchMove = vi.fn(async (input: BranchGradeInput): Promise<BranchGrade> => {
      if (fail) throw new Error('backend unavailable');
      return {
        analysis: {
          ply: input.ply ?? 1,
          color: 'w',
          san: input.san,
          uci: input.uci,
          phase: 'opening',
          score_before: { kind: 'cp', value: 30 },
          score_after: { kind: 'cp', value: 30 },
          ep_before: 0.53,
          ep_after: 0.53,
          ep_loss: 0,
          class: 'great',
          overridden_band: null,
          turning_point: false,
          best_uci: input.uci,
          best_pv: [input.uci],
          ep_if_best: 0.53,
          think_ms: null,
          pressure: null,
          motifs: [],
          blunder_cause: null,
          move_accuracy: 100,
        },
        note: {
          ply: input.ply ?? 1,
          class: 'great',
          headline: [{ kind: 'text', text: 'e4 is great' }],
          why: [{ kind: 'text', text: 'FULL BACKEND NOTE' }],
          better: [],
          time: [],
          deeper: [],
          arrows: [],
          buttons: [],
          retry_available: false,
          replies: [],
        },
      };
    });
    const { inside, coachEl } = makeView(gradeBranchMove);
    const e4 = inside.tree.play('e2e4')!;
    // Intentionally score after worse so the quick local grade is not 'great'.
    inside.setEval(inside.tree.root.fen, { evaluation: makeEval(inside.tree.root.fen, 'd2d4', { kind: 'cp', value: 80 }, 16), source: 'local' });
    inside.setEval(e4.fen, { evaluation: makeEval(e4.fen, 'e7e5', { kind: 'cp', value: 20 }, 16), source: 'local' });

    inside.renderCoach();
    await new Promise((r) => setTimeout(r, 10));
    expect(coachEl.dataset['cls']).toBe('great');
    expect(coachEl.innerHTML).toContain('FULL BACKEND NOTE');

    // Deeper search arrives, but the backend grade request fails: the good grade must stay.
    fail = true;
    inside.setEval(e4.fen, { evaluation: makeEval(e4.fen, 'e7e5', { kind: 'cp', value: 20 }, 24), source: 'local' });
    inside.renderCoach();
    await new Promise((r) => setTimeout(r, 10));
    expect(gradeBranchMove).toHaveBeenCalledTimes(2);
    expect(coachEl.dataset['cls']).toBe('great');
    expect(coachEl.innerHTML).toContain('FULL BACKEND NOTE');
  });
});
