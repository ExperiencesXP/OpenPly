import { afterEach, describe, expect, it, vi } from 'vitest';
import { BOARD_COLORS } from '../../../logic/boardTheme';
import { CURATED_CALCULATION_DRILLS } from '../../../logic/calculationDrills';
import { de } from '../../../i18n/de';
import { en } from '../../../i18n/en';
import { es } from '../../../i18n/es';
import { setLanguage } from '../../../i18n';
import { contrast } from '../../../styles/contrast.test';
import {
  PREMOVE_COLORS,
  formatPremoveSteps,
  premoveBadgeShapes,
  premoveHighlights,
  type QueuedPremove,
} from './premove';
import { CalculationView } from './view';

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

describe('calculation premove visual model', () => {
  it('formats single, repeated, and long step lists legibly', () => {
    expect(formatPremoveSteps([])).toBe('');
    expect(formatPremoveSteps([1])).toBe('1');
    expect(formatPremoveSteps([10])).toBe('10');
    expect(formatPremoveSteps([1, 2])).toBe('1,2');
    expect(formatPremoveSteps([3, 4, 5])).toBe('3,4,5');
    expect(formatPremoveSteps([9, 10])).toBe('9,10');
    expect(formatPremoveSteps([1, 3, 5, 7])).toBe('…5,7');
    expect(formatPremoveSteps([2, 8, 10])).toBe('…8,10');
    expect(formatPremoveSteps([2, 10, 12])).toBe('…12');
  });

  it('marks every origin and target square and combines classes when a square is both', () => {
    const line: QueuedPremove[] = [
      { step: 1, from: 'd1', to: 'd8', uci: 'd1d8', san: 'Rxd8' },
      { step: 2, from: 'f8', to: 'd8', uci: 'f8d8', san: 'Rxd8' },
      { step: 3, from: 'e2', to: 'e8', uci: 'e2e8', san: 'Qe8+' },
      { step: 4, from: 'd8', to: 'e8', uci: 'd8e8', san: 'Rxe8' },
      { step: 5, from: 'e1', to: 'e8', uci: 'e1e8', san: 'Rxe8#' },
    ];
    const map = premoveHighlights(line);
    expect(map.get('d1')).toBe('calc-premove-from');
    expect(map.get('f8')).toBe('calc-premove-from');
    expect(map.get('e2')).toBe('calc-premove-from');
    expect(map.get('e1')).toBe('calc-premove-from');
    expect(map.get('d8')).toBe('calc-premove-to calc-premove-from');
    expect(map.get('e8')).toBe('calc-premove-to');
    expect(map.size).toBe(6);
  });

  it('builds one ordered step badge per target square without hiding repeated recaptures', () => {
    const line: QueuedPremove[] = [
      { step: 1, from: 'd1', to: 'd8', uci: 'd1d8', san: 'Rxd8' },
      { step: 2, from: 'f8', to: 'd8', uci: 'f8d8', san: 'Rxd8' },
      { step: 3, from: 'e2', to: 'e8', uci: 'e2e8', san: 'Qe8+' },
      { step: 4, from: 'd8', to: 'e8', uci: 'd8e8', san: 'Rxe8' },
      { step: 5, from: 'e1', to: 'e8', uci: 'e1e8', san: 'Rxe8#' },
    ];
    const shapes = premoveBadgeShapes(line);
    expect(shapes).toHaveLength(2);
    expect(shapes.map((s) => s.orig)).toEqual(['d8', 'e8']);
    expect(shapes[0]?.customSvg?.html).toContain('data-square="d8"');
    expect(shapes[0]?.customSvg?.html).toContain('data-steps="1,2"');
    expect(shapes[1]?.customSvg?.html).toContain('data-square="e8"');
    expect(shapes[1]?.customSvg?.html).toContain('data-steps="3,4,5"');
  });

  it('returns empty maps and shapes when no premoves are queued', () => {
    expect(premoveHighlights([]).size).toBe(0);
    expect(premoveBadgeShapes([])).toEqual([]);
  });
});

describe('calculation premove colour contrast across every board theme', () => {
  it('reaches WCAG AAA contrast on step number badges', () => {
    expect(contrast(PREMOVE_COLORS.badgeInk, PREMOVE_COLORS.badgeFill)).toBeGreaterThanOrEqual(7);
  });

  it.each(Object.entries(BOARD_COLORS))(
    'stands out on %s board squares and stays distinct from yellow last-move',
    (_theme, { light, dark }) => {
      const fromLight = blend(rgb(PREMOVE_COLORS.fill), PREMOVE_COLORS.fromAlpha, rgb(light));
      const fromDark = blend(rgb(PREMOVE_COLORS.fill), PREMOVE_COLORS.fromAlpha, rgb(dark));
      const toLight = blend(rgb(PREMOVE_COLORS.fill), PREMOVE_COLORS.toAlpha, rgb(light));
      const toDark = blend(rgb(PREMOVE_COLORS.fill), PREMOVE_COLORS.toAlpha, rgb(dark));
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

describe('calculation premove prompts and keyboard behaviour', () => {
  afterEach(() => setLanguage('en'));

  it('never tells the user "without moving the pieces" in drill prompts across en, de and es', () => {
    for (const [lang, catalog] of [['en', en], ['de', de], ['es', es]] as const) {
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
        if (selector === '[data-role="premove-status"]') return status;
        if (selector === '#calcVariationInput') return textarea;
        return null;
      },
    };
    const board = {
      hasPendingPromotion: () => false,
      updatePremove: vi.fn(),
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
      premove: true,
      peeking: false,
      announceTimer: null,
      disposed: false,
    }) as unknown as {
      rawInput: string;
      peeking: boolean;
      onWindowKeyDown(event: KeyboardEvent): void;
      onWindowKeyUp(event: KeyboardEvent): void;
      onPremove(uci: string): void;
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

    // Inside the textarea, none of the premove shortcuts fire.
    for (const k of ['Backspace', 'z', 'Escape', 'v']) {
      const ev = makeKey(k, { editable: true });
      view.onWindowKeyDown(ev);
      expect(ev.wasPrevented, `textarea must keep ${k}`).toBe(false);
    }
    expect(view.rawInput).toBe('1. Rxd8 Rxd8');
    expect(view.peeking).toBe(false);

    // Hold V outside the textarea peeks without losing the line; Escape ends peek without wiping premoves.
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

    // Queueing a premove announces it in the live region.
    view.onPremove('e2e8');
    expect(view.rawInput).toBe('1. Rxd8 Rxd8 2. Qe8+');
    expect(status.textContent).toBe('Premove 3: Qe8+');

    // Backspace outside the textarea takes back one premove and announces it.
    const back = makeKey('Backspace');
    view.onWindowKeyDown(back);
    expect(back.wasPrevented).toBe(true);
    expect(view.rawInput).toBe('1. Rxd8 Rxd8');
    expect(status.textContent).toBe('Removed premove Qe8+');

    // Z outside the textarea takes back another premove.
    const z = makeKey('z');
    view.onWindowKeyDown(z);
    expect(z.wasPrevented).toBe(true);
    expect(view.rawInput).toBe('1. Rxd8');
    expect(status.textContent).toBe('Removed premove Rxd8');

    // Escape outside the textarea cancels all remaining premoves and announces it.
    const esc = makeKey('Escape');
    view.onWindowKeyDown(esc);
    expect(esc.wasPrevented).toBe(true);
    expect(view.rawInput).toBe('');
    expect(status.textContent).toBe('All premoves cancelled');
  });
});
