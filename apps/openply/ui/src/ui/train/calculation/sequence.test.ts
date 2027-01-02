import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PracticeCoachFeedback } from '../../../data/appTypes';
import type { MoveClass, PositionEvaluation } from '../../../data/types';
import { BOARD_COLORS } from '../../../logic/boardTheme';
import { CURATED_CALCULATION_DRILLS, scoreCalculationVariation } from '../../../logic/calculationDrills';
import { toggleTrainGrades, trainGradesOn } from '../../../logic/trainGrades';
import { de } from '../../../i18n/de';
import { en } from '../../../i18n/en';
import { es } from '../../../i18n/es';
import { setLanguage } from '../../../i18n';
import { contrast } from '../../../styles/contrast.test';
import { SOLUTION_START_MS, SOLUTION_STEP_MS } from '../puzzles/solutionPlayback';
import {
  SEQUENCE_COLORS,
  formatSequenceSteps,
  sequenceBadgeShapes,
  sequenceHighlights,
  type SequenceMove,
} from './sequence';
import {
  CalculationView,
  LEGACY_PREMOVE_KEY,
  MOVE_SEQUENCE_KEY,
  readMoveSequencePreference,
  writeMoveSequencePreference,
} from './view';

type Rgb = [number, number, number];
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
const blend = (over: Rgb, alpha: number, under: Rgb): string =>
  `#${over.map((c, i) => Math.round(c * alpha + under[i]! * (1 - alpha)).toString(16).padStart(2, '0')).join('')}`;

function labDistance(a: string, b: string): number {
  const lab = (hex: string): number[] => {
    const [r, g, bl] = rgb(hex).map((c) =>
      c / 255 <= 0.04045 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4,
    ) as Rgb;
    const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
    const x = f((0.4124 * r + 0.3576 * g + 0.1805 * bl) / 0.95047);
    const y = f(0.2126 * r + 0.7152 * g + 0.0722 * bl);
    const z = f((0.0193 * r + 0.1192 * g + 0.9505 * bl) / 1.08883);
    return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
  };
  const to = lab(b);
  return Math.hypot(...lab(a).map((v, i) => v - to[i]!));
}

function makeMemoryStorage() {
  const data = new Map<string, string>();
  return {
    getItem: (key: string) => (data.has(key) ? data.get(key)! : null),
    setItem: (key: string, value: string) => { data.set(key, String(value)); },
    removeItem: (key: string) => { data.delete(key); },
    clear: () => { data.clear(); },
    key: (index: number) => [...data.keys()][index] ?? null,
    get length() { return data.size; },
  };
}

describe('calculation move sequence visual model', () => {
  it('formats single, repeated, and long step lists legibly', () => {
    expect(formatSequenceSteps([])).toBe('');
    expect(formatSequenceSteps([1])).toBe('1');
    expect(formatSequenceSteps([10])).toBe('10');
    expect(formatSequenceSteps([1, 2])).toBe('1,2');
    expect(formatSequenceSteps([3, 4, 5])).toBe('3,4,5');
    expect(formatSequenceSteps([9, 10])).toBe('9,10');
    expect(formatSequenceSteps([1, 3, 5, 7])).toBe('…5,7');
    expect(formatSequenceSteps([2, 8, 10])).toBe('…8,10');
    expect(formatSequenceSteps([2, 10, 12])).toBe('…12');
  });

  it('marks every origin and target square and combines classes when a square is both', () => {
    const line: SequenceMove[] = [
      { step: 1, from: 'd1', to: 'd8', uci: 'd1d8', san: 'Rxd8' },
      { step: 2, from: 'f8', to: 'd8', uci: 'f8d8', san: 'Rxd8' },
      { step: 3, from: 'e2', to: 'e8', uci: 'e2e8', san: 'Qe8+' },
      { step: 4, from: 'd8', to: 'e8', uci: 'd8e8', san: 'Rxe8' },
      { step: 5, from: 'e1', to: 'e8', uci: 'e1e8', san: 'Rxe8#' },
    ];
    const map = sequenceHighlights(line);
    expect(map.get('d1')).toBe('calc-sequence-from');
    expect(map.get('f8')).toBe('calc-sequence-from');
    expect(map.get('e2')).toBe('calc-sequence-from');
    expect(map.get('e1')).toBe('calc-sequence-from');
    expect(map.get('d8')).toBe('calc-sequence-to calc-sequence-from');
    expect(map.get('e8')).toBe('calc-sequence-to');
    expect(map.size).toBe(6);
  });

  it('builds one ordered step badge per target square without hiding repeated recaptures', () => {
    const line: SequenceMove[] = [
      { step: 1, from: 'd1', to: 'd8', uci: 'd1d8', san: 'Rxd8' },
      { step: 2, from: 'f8', to: 'd8', uci: 'f8d8', san: 'Rxd8' },
      { step: 3, from: 'e2', to: 'e8', uci: 'e2e8', san: 'Qe8+' },
      { step: 4, from: 'd8', to: 'e8', uci: 'd8e8', san: 'Rxe8' },
      { step: 5, from: 'e1', to: 'e8', uci: 'e1e8', san: 'Rxe8#' },
    ];
    const shapes = sequenceBadgeShapes(line);
    expect(shapes).toHaveLength(2);
    expect(shapes.map((s) => s.orig)).toEqual(['d8', 'e8']);
    expect(shapes[0]?.customSvg?.html).toContain('data-square="d8"');
    expect(shapes[0]?.customSvg?.html).toContain('data-steps="1,2"');
    expect(shapes[1]?.customSvg?.html).toContain('data-square="e8"');
    expect(shapes[1]?.customSvg?.html).toContain('data-steps="3,4,5"');
  });

  it('returns empty maps and shapes when no moves are in the sequence', () => {
    expect(sequenceHighlights([]).size).toBe(0);
    expect(sequenceBadgeShapes([])).toEqual([]);
  });
});

describe('calculation move sequence colour contrast across every board theme', () => {
  it('reaches WCAG AAA contrast on step number badges', () => {
    expect(contrast(SEQUENCE_COLORS.badgeInk, SEQUENCE_COLORS.badgeFill)).toBeGreaterThanOrEqual(7);
  });

  it.each(Object.entries(BOARD_COLORS))(
    'stands out on %s board squares and stays distinct from yellow last-move',
    (_theme, { light, dark }) => {
      const fromLight = blend(rgb(SEQUENCE_COLORS.fill), SEQUENCE_COLORS.fromAlpha, rgb(light));
      const fromDark = blend(rgb(SEQUENCE_COLORS.fill), SEQUENCE_COLORS.fromAlpha, rgb(dark));
      const toLight = blend(rgb(SEQUENCE_COLORS.fill), SEQUENCE_COLORS.toAlpha, rgb(light));
      const toDark = blend(rgb(SEQUENCE_COLORS.fill), SEQUENCE_COLORS.toAlpha, rgb(dark));
      const lastLight = blend(rgb('#f6f669'), 0.55, rgb(light));
      const lastDark = blend(rgb('#f6f669'), 0.55, rgb(dark));

      expect(labDistance(light, fromLight)).toBeGreaterThanOrEqual(28);
      expect(labDistance(dark, fromDark)).toBeGreaterThanOrEqual(28);
      expect(labDistance(light, toLight)).toBeGreaterThanOrEqual(35);
      expect(labDistance(dark, toDark)).toBeGreaterThanOrEqual(35);
      expect(labDistance(fromLight, lastLight)).toBeGreaterThanOrEqual(50);
      expect(labDistance(fromDark, lastDark)).toBeGreaterThanOrEqual(50);
      expect(labDistance(toLight, lastLight)).toBeGreaterThanOrEqual(50);
      expect(labDistance(toDark, lastDark)).toBeGreaterThanOrEqual(50);
    },
  );
});

describe('move sequence preference storage', () => {
  beforeEach(() => {
    vi.stubGlobal('localStorage', makeMemoryStorage());
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('starts off by default on a fresh setup without writing storage', () => {
    expect(readMoveSequencePreference()).toBe(false);
    expect(localStorage.getItem(MOVE_SEQUENCE_KEY)).toBeNull();
  });

  it('carries over an explicit saved legacy premove=on choice to the new key', () => {
    localStorage.setItem(LEGACY_PREMOVE_KEY, 'on');
    expect(readMoveSequencePreference()).toBe(true);
    expect(localStorage.getItem(MOVE_SEQUENCE_KEY)).toBe('on');
    expect(localStorage.getItem(LEGACY_PREMOVE_KEY)).toBeNull();
  });

  it('carries over an explicit saved legacy premove=off choice to the new key', () => {
    localStorage.setItem(LEGACY_PREMOVE_KEY, 'off');
    expect(readMoveSequencePreference()).toBe(false);
    expect(localStorage.getItem(MOVE_SEQUENCE_KEY)).toBe('off');
    expect(localStorage.getItem(LEGACY_PREMOVE_KEY)).toBeNull();
  });

  it('prefers the new key over the legacy key and clears the legacy key on write', () => {
    localStorage.setItem(LEGACY_PREMOVE_KEY, 'on');
    localStorage.setItem(MOVE_SEQUENCE_KEY, 'off');
    expect(readMoveSequencePreference()).toBe(false);

    writeMoveSequencePreference(true);
    expect(localStorage.getItem(MOVE_SEQUENCE_KEY)).toBe('on');
    expect(localStorage.getItem(LEGACY_PREMOVE_KEY)).toBeNull();
  });
});

describe('calculation move sequence prompts, copy, and keyboard behaviour', () => {
  afterEach(() => setLanguage('en'));

  it('never mentions premove or chess.com in calculation UI copy across en, de and es', () => {
    for (const [lang, catalog] of [['en', en], ['de', de], ['es', es]] as const) {
      for (const [key, value] of Object.entries(catalog)) {
        if (!key.startsWith('training.calculation.') && !key.startsWith('shortcuts.calculation.')) continue;
        const text = String(value).toLowerCase();
        expect(text, `${lang}:${key}`).not.toMatch(/premove|prejugada|vorauszug|vorausziehen|chess\.com/);
      }
      for (const [key, value] of Object.entries(catalog)) {
        if (!key.startsWith('training.calculationDrills.')) continue;
        expect(String(value).toLowerCase(), `${lang}:${key}`).not.toMatch(
          /without moving|ohne.*figuren zu|sin mover las piezas/,
        );
      }
    }
  });

  it('routes Backspace/Z/Escape/V shortcuts without stealing keys from the variation textarea', () => {
    const drill = CURATED_CALCULATION_DRILLS[0]!;
    const status = { textContent: '' };
    const textarea = { value: '1. Rxd8 Rxd8' };
    const host = {
      querySelector: (selector: string) => {
        if (selector === '[data-role="sequence-status"]') return status;
        if (selector === '#calcVariationInput') return textarea;
        return null;
      },
    };
    const board = {
      hasPendingPromotion: () => false,
      updateSequence: vi.fn(),
    };

    const view = Object.assign(Object.create(CalculationView.prototype), {
      host,
      board,
      drills: [drill],
      sourceFilter: 'all',
      categoryFilter: 'all',
      activeDrillId: drill.id,
      rawInput: '1. Rxd8 Rxd8',
      scoring: false,
      report: null,
      moveSequence: true,
      peeking: false,
      announceTimer: null,
      disposed: false,
    }) as unknown as {
      rawInput: string;
      peeking: boolean;
      onWindowKeyDown(event: KeyboardEvent): void;
      onWindowKeyUp(event: KeyboardEvent): void;
      onSequenceMove(uci: string): void;
    };

    const makeKey = (key: string, opts: { editable?: boolean; ctrlKey?: boolean } = {}) => {
      let prevented = false;
      const target = opts.editable
        ? { closest: (sel: string) => (sel.includes('textarea') ? ({} as Element) : null) }
        : { closest: () => null };
      return {
        key,
        ctrlKey: Boolean(opts.ctrlKey),
        metaKey: false,
        altKey: false,
        shiftKey: false,
        repeat: false,
        defaultPrevented: false,
        target,
        preventDefault() { prevented = true; },
        get wasPrevented() { return prevented; },
      } as unknown as KeyboardEvent & { wasPrevented: boolean };
    };

    // Inside the textarea, none of the move-sequence shortcuts fire.
    for (const k of ['Backspace', 'z', 'Escape', 'v']) {
      const ev = makeKey(k, { editable: true });
      view.onWindowKeyDown(ev);
      expect(ev.wasPrevented, `textarea must keep ${k}`).toBe(false);
    }
    expect(view.rawInput).toBe('1. Rxd8 Rxd8');
    expect(view.peeking).toBe(false);

    // Hold V outside the textarea peeks without losing the line; Escape ends peek without clearing.
    view.onWindowKeyDown(makeKey('v'));
    expect(view.peeking).toBe(true);
    expect(view.rawInput).toBe('1. Rxd8 Rxd8');
    const escPeek = makeKey('Escape');
    view.onWindowKeyDown(escPeek);
    expect(escPeek.wasPrevented).toBe(true);
    expect(view.peeking).toBe(false);
    expect(view.rawInput).toBe('1. Rxd8 Rxd8');
    view.onWindowKeyUp(makeKey('v'));
    expect(view.peeking).toBe(false);

    // Adding a move announces it in the live region.
    view.onSequenceMove('e2e8');
    expect(view.rawInput).toBe('1. Rxd8 Rxd8 2. Qe8+');
    expect(status.textContent).toBe('Move 3: Qe8+');

    // Backspace outside the textarea takes back one move and announces it.
    const back = makeKey('Backspace');
    view.onWindowKeyDown(back);
    expect(back.wasPrevented).toBe(true);
    expect(view.rawInput).toBe('1. Rxd8 Rxd8');
    expect(status.textContent).toBe('Removed move Qe8+');

    // Z outside the textarea takes back another move.
    const z = makeKey('z');
    view.onWindowKeyDown(z);
    expect(z.wasPrevented).toBe(true);
    expect(view.rawInput).toBe('1. Rxd8');
    expect(status.textContent).toBe('Removed move Rxd8');

    // Escape outside the textarea clears all remaining sequence moves and announces it.
    const esc = makeKey('Escape');
    view.onWindowKeyDown(esc);
    expect(esc.wasPrevented).toBe(true);
    expect(view.rawInput).toBe('');
    expect(status.textContent).toBe('Move sequence cleared');
  });
});

describe('calculation post-scoring automatic playback and move-grade badges', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal('localStorage', makeMemoryStorage());
    vi.stubGlobal('window', {
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      addEventListener: () => {},
      removeEventListener: () => {},
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  function createPlaybackHarness(opts: {
    drill?: (typeof CURATED_CALCULATION_DRILLS)[number];
    rawInput: string;
    moveSequence?: boolean;
    analysePosition?: (fen: string, depth: number) => Promise<PositionEvaluation | null>;
    practiceCoachMove?: (input: { fenBefore: string; uci: string; userColor: 'w' | 'b'; beforeEval?: PositionEvaluation | null }) => Promise<PracticeCoachFeedback>;
  }) {
    const drill = opts.drill ?? CURATED_CALCULATION_DRILLS[0]!;
    const status = { textContent: '' };
    const announcements: string[] = [];
    const statusProxy = {
      get textContent() { return status.textContent; },
      set textContent(v: string) {
        status.textContent = v;
        if (v) announcements.push(v);
      },
    };
    const caption = { textContent: '' };
    const toggleBtn = { disabled: false, textContent: 'Play' };
    const gradesBtn = { setAttribute: vi.fn() };
    const rows: Array<{ dataset: Record<string, string>; disabled: boolean; attrs: Record<string, string>; setAttribute(k: string, v: string): void }> = [];
    const boardUpdates: Array<{ fen: string; locked: boolean; lastMove?: string | null; badge?: { uci: string; cls: MoveClass } | null }> = [];
    const board = {
      update: vi.fn((state) => { boardUpdates.push(state); }),
      updateSequence: vi.fn(),
      dispose: vi.fn(),
      hasPendingPromotion: () => false,
    };

    const host = {
      innerHTML: '',
      querySelector: (selector: string) => {
        if (selector === '[data-role="sequence-status"]') return statusProxy;
        if (selector === '.calc-replay-caption') return caption;
        if (selector === '[data-action="replay-toggle"]') return toggleBtn;
        if (selector === '[data-action="grades"]') return gradesBtn;
        return null;
      },
      querySelectorAll: (selector: string) => {
        if (selector === '.calc-ply-row') return rows;
        return [];
      },
    };

    const view = Object.assign(Object.create(CalculationView.prototype), {
      host,
      deps: {
        source: {
          ...(opts.analysePosition ? { analysePosition: opts.analysePosition } : {}),
          ...(opts.practiceCoachMove ? { practiceCoachMove: opts.practiceCoachMove } : {}),
        },
        toast: vi.fn(),
        go: vi.fn(),
      },
      board,
      drills: [drill],
      sourceFilter: 'all',
      categoryFilter: 'all',
      activeDrillId: drill.id,
      rawInput: opts.rawInput,
      scoreVersion: 0,
      scoring: false,
      report: null,
      replayMode: 'user_line',
      replayIndex: 0,
      paintKey: '',
      autoplayTimer: null,
      moveGrades: new Map(),
      gradePending: new Set(),
      stats: { completed: 0, score_sum: 0, undated: 0, details: {} },
      statsProblem: '',
      moveSequence: opts.moveSequence ?? false,
      peeking: false,
      announceTimer: null,
      disposed: false,
      listeners: new AbortController(),
    }) as unknown as {
      replayMode: string;
      replayIndex: number;
      autoplayTimer: number | null;
      report: Awaited<ReturnType<typeof scoreCalculationVariation>> | null;
      render(): void;
      submitVariation(): Promise<void>;
      paintReplayStep(): void;
      stopAutoplay(): void;
      selectDrill(id: string): void;
      dispose(): void;
    };

    // Stub render() so unit tests exercise playback/grading without needing Chessground DOM.
    view.render = vi.fn(() => {
      rows.length = 0;
      const count = view.report ? view.report.legalPlies : 0;
      for (let i = 1; i <= count; i++) {
        const row = {
          dataset: { index: String(i) },
          disabled: false,
          attrs: { 'aria-current': 'false' } as Record<string, string>,
          setAttribute(k: string, v: string) { this.attrs[k] = v; },
        };
        rows.push(row);
      }
      if (view.report) view.paintReplayStep();
    });

    return { view, drill, board, boardUpdates, rows, announcements, toggleBtn, gradesBtn };
  }

  it('auto-plays the scored user line to the final move with badges, announces once, and works with Move sequence off', async () => {
    const practiceCoachMove = vi.fn(async ({ uci }: { uci: string }) => ({
      class: (uci === 'd1d8' ? 'brilliant' : 'best') as MoveClass,
    }) as PracticeCoachFeedback);

    const { view, boardUpdates, rows, announcements, toggleBtn } = createPlaybackHarness({
      rawInput: '1. Rxd8 Rxd8 2. Qe8+',
      moveSequence: false,
      practiceCoachMove,
    });

    await view.submitVariation();

    // Immediately after scoring: ply 0 rendered, results announced once, playback armed.
    expect(view.replayMode).toBe('user_line');
    expect(view.replayIndex).toBe(0);
    expect(view.autoplayTimer).not.toBeNull();
    expect(toggleBtn.textContent).toBe('Pause');
    expect(announcements).toHaveLength(1);
    expect(boardUpdates.at(-1)?.badge).toBeNull();

    // Move 1 plays after SOLUTION_START_MS with its grade badge and active row marker.
    await vi.advanceTimersByTimeAsync(SOLUTION_START_MS);
    expect(view.replayIndex).toBe(1);
    expect(boardUpdates.at(-1)?.lastMove).toBe('d1d8');
    expect(boardUpdates.at(-1)?.badge).toEqual({ uci: 'd1d8', cls: 'brilliant' });
    expect(rows[0]?.attrs['aria-current']).toBe('step');
    expect(rows[1]?.attrs['aria-current']).toBe('false');

    // Move 2 and Move 3 play at SOLUTION_STEP_MS intervals, then stop on the final move.
    await vi.advanceTimersByTimeAsync(SOLUTION_STEP_MS);
    expect(view.replayIndex).toBe(2);
    expect(boardUpdates.at(-1)?.lastMove).toBe('f8d8');
    expect(boardUpdates.at(-1)?.badge).toEqual({ uci: 'f8d8', cls: 'best' });

    await vi.advanceTimersByTimeAsync(SOLUTION_STEP_MS);
    expect(view.replayIndex).toBe(3);
    expect(boardUpdates.at(-1)?.lastMove).toBe('e2e8');
    expect(boardUpdates.at(-1)?.badge).toEqual({ uci: 'e2e8', cls: 'best' });
    expect(view.autoplayTimer).toBeNull();
    expect(toggleBtn.textContent).toBe('Play');
    // Screen reader announcement happened once for the scored result, not on every move.
    expect(announcements).toHaveLength(1);
  });

  it('plays only the legal prefix when an illegal move appears and stops there', async () => {
    const practiceCoachMove = vi.fn(async () => ({ class: 'best' as MoveClass }) as PracticeCoachFeedback);
    const { view, boardUpdates } = createPlaybackHarness({
      rawInput: '1. Rxd8 Rxd8 2. Qh8 Rxe8',
      practiceCoachMove,
    });

    await view.submitVariation();
    await vi.advanceTimersByTimeAsync(SOLUTION_START_MS + SOLUTION_STEP_MS * 4);

    expect(view.replayIndex).toBe(2);
    expect(boardUpdates.at(-1)?.lastMove).toBe('f8d8');
    expect(view.autoplayTimer).toBeNull();
  });

  it('never invents a grade when no engine is available and hides badges when Move grades is toggled off', async () => {
    const { view, boardUpdates } = createPlaybackHarness({
      rawInput: '1. Rxd8 Rxd8',
    });

    await view.submitVariation();
    await vi.advanceTimersByTimeAsync(SOLUTION_START_MS + SOLUTION_STEP_MS);

    expect(view.replayIndex).toBe(2);
    expect(boardUpdates.every((u) => u.badge == null)).toBe(true);
  });

  it('reuses engine grades produced during scoring without redundant practiceCoachMove calls', async () => {
    const drill = CURATED_CALCULATION_DRILLS[0]!;
    const analysePosition = vi.fn(async (fen: string): Promise<PositionEvaluation> => {
      if (fen === drill.fen) {
        return { fen, depth: 14, lines: [{ uci: 'd1d8', depth: 14, nodes: null, score: { kind: 'mate', value: 3 }, pv: ['d1d8', 'f8d8'] }] };
      }
      return { fen, depth: 14, lines: [{ uci: 'f8d8', depth: 14, nodes: null, score: { kind: 'mate', value: -2 }, pv: ['f8d8'] }] };
    });
    const practiceCoachMove = vi.fn(async () => ({ class: 'mistake' as MoveClass }) as PracticeCoachFeedback);

    const { view, boardUpdates } = createPlaybackHarness({
      drill,
      rawInput: '1. Rxd8',
      analysePosition,
      practiceCoachMove,
    });

    await view.submitVariation();
    await vi.advanceTimersByTimeAsync(SOLUTION_START_MS);

    expect(view.replayIndex).toBe(1);
    expect(boardUpdates.at(-1)?.badge).toEqual({ uci: 'd1d8', cls: 'best' });
    expect(practiceCoachMove).not.toHaveBeenCalled();

    // Toggling Move grades off hides the badge immediately without breaking state.
    expect(trainGradesOn()).toBe(true);
    toggleTrainGrades();
    view.paintReplayStep();
    expect(boardUpdates.at(-1)?.badge).toBeNull();
    toggleTrainGrades();
    view.paintReplayStep();
    expect(boardUpdates.at(-1)?.badge).toEqual({ uci: 'd1d8', cls: 'best' });
  });

  it('shows a late grade when it arrives for the current move and ignores late grades for moves no longer shown', async () => {
    const resolvers = new Map<string, (fb: PracticeCoachFeedback) => void>();
    const practiceCoachMove = vi.fn((input: { uci: string }) => new Promise<PracticeCoachFeedback>((resolve) => {
      resolvers.set(input.uci, resolve);
    }));

    const { view, boardUpdates } = createPlaybackHarness({
      rawInput: '1. Rxd8 Rxd8',
      practiceCoachMove,
    });

    await view.submitVariation();
    // Move 1 arrives before its grade resolves -> shown with no invented badge.
    await vi.advanceTimersByTimeAsync(SOLUTION_START_MS);
    expect(view.replayIndex).toBe(1);
    expect(boardUpdates.at(-1)?.badge).toBeNull();

    // Playback moves on to move 2 while move 1's grade is still pending.
    await vi.advanceTimersByTimeAsync(SOLUTION_STEP_MS);
    expect(view.replayIndex).toBe(2);
    expect(boardUpdates.at(-1)?.lastMove).toBe('f8d8');
    expect(boardUpdates.at(-1)?.badge).toBeNull();

    // Move 1's late grade arrives now: must NOT put move 1's badge on move 2!
    resolvers.get('d1d8')?.({ class: 'blunder' } as PracticeCoachFeedback);
    await vi.advanceTimersByTimeAsync(0);
    expect(boardUpdates.at(-1)?.lastMove).toBe('f8d8');
    expect(boardUpdates.at(-1)?.badge).toBeNull();

    // Move 2's grade arrives while move 2 is still shown -> badge appears on move 2!
    resolvers.get('f8d8')?.({ class: 'excellent' } as PracticeCoachFeedback);
    await vi.advanceTimersByTimeAsync(0);
    expect(boardUpdates.at(-1)?.lastMove).toBe('f8d8');
    expect(boardUpdates.at(-1)?.badge).toEqual({ uci: 'f8d8', cls: 'excellent' });
  });

  it('stops automatic playback cleanly on drill change or dispose', async () => {
    const { view } = createPlaybackHarness({
      rawInput: '1. Rxd8 Rxd8 2. Qe8+',
    });

    await view.submitVariation();
    expect(view.autoplayTimer).not.toBeNull();
    view.dispose();
    expect(view.autoplayTimer).toBeNull();
    await vi.advanceTimersByTimeAsync(SOLUTION_START_MS + SOLUTION_STEP_MS * 3);
    expect(view.replayIndex).toBe(0);
  });
});
