import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  bindPromotionDialog,
  captureDialogOpener,
  focusDialog,
  holdDialogKeys,
  restoreDialogOpener,
  trapDialogTab,
} from './dialogFocus';

interface FakeEl {
  tagName: string;
  id?: string;
  isConnected: boolean;
  tabIndex: number;
  children: FakeEl[];
  attrs: Record<string, string>;
  listeners: Record<string, ((e: unknown) => void)[]>;
  focused: number;
  menu?: FakeEl;
  summary?: FakeEl;
  open?: boolean;
  focus(): void;
  hasAttribute(name: string): boolean;
  getBoundingClientRect(): { width: number; height: number };
  closest(sel: string): FakeEl | null;
  matches(sel: string): boolean;
  contains(node: unknown): boolean;
  querySelector(sel: string): FakeEl | null;
  querySelectorAll(sel: string): FakeEl[];
  addEventListener(type: string, fn: (e: unknown) => void): void;
  dispatch(type: string, event: unknown): void;
}

const origDoc = globalThis.document;
const origStyle = globalThis.getComputedStyle;
const origHtmlEl = globalThis.HTMLElement;

function makeEl(tag: string, attrs: Record<string, string> = {}): FakeEl {
  const el: FakeEl = {
    tagName: tag.toUpperCase(),
    isConnected: true,
    tabIndex: 0,
    children: [],
    attrs,
    listeners: {},
    focused: 0,
    focus() {
      el.focused += 1;
      (globalThis.document as unknown as { activeElement: unknown }).activeElement = el;
    },
    hasAttribute(name) {
      return name in el.attrs;
    },
    getBoundingClientRect() {
      return { width: 100, height: 32 };
    },
    closest(sel) {
      if (sel === 'details.tools-more') return el.menu ?? null;
      return null;
    },
    matches(sel) {
      return sel === 'summary' && el.tagName === 'SUMMARY';
    },
    contains(node) {
      return node === el || el.children.some((c) => c.contains(node));
    },
    querySelector(sel) {
      if (sel === 'summary') return el.summary ?? null;
      if (sel === '[autofocus]') return el.children.find((c) => 'autofocus' in c.attrs) ?? null;
      if (sel === '[role="dialog"]') return el.children.find((c) => c.attrs['role'] === 'dialog') ?? null;
      return null;
    },
    querySelectorAll() {
      return el.children.filter((c) => !('disabled' in c.attrs));
    },
    addEventListener(type, fn) {
      (el.listeners[type] ??= []).push(fn);
    },
    dispatch(type, event) {
      for (const fn of el.listeners[type] ?? []) fn(event);
    },
  };
  return el;
}

class FakeHtmlEl {}

function installDom() {
  const body = makeEl('body');
  Object.defineProperty(globalThis, 'HTMLElement', { value: FakeHtmlEl, configurable: true });
  Object.defineProperty(globalThis, 'getComputedStyle', {
    value: () => ({ display: 'block', visibility: 'visible' }),
    configurable: true,
  });
  Object.defineProperty(globalThis, 'document', {
    value: { body, activeElement: body },
    configurable: true,
  });
  return body;
}

function asHtml(el: FakeEl): HTMLElement {
  Object.setPrototypeOf(el, FakeHtmlEl.prototype);
  return el as unknown as HTMLElement;
}

afterEach(() => {
  Object.defineProperty(globalThis, 'document', { value: origDoc, configurable: true });
  Object.defineProperty(globalThis, 'getComputedStyle', { value: origStyle, configurable: true });
  Object.defineProperty(globalThis, 'HTMLElement', { value: origHtmlEl, configurable: true });
});

describe('dialogFocus', () => {
  it('captures the menu summary when opened from a closing tools-more menu item', () => {
    installDom();
    const summary = asHtml(makeEl('summary'));
    const menu = makeEl('details');
    menu.summary = summary as unknown as FakeEl;
    const item = makeEl('button');
    item.menu = menu;
    asHtml(item).focus();

    const opener = captureDialogOpener();
    expect(opener).toBe(summary);
    restoreDialogOpener(opener);
    expect(document.activeElement).toBe(summary);
  });

  it('traps Tab and Shift+Tab at dialog boundaries', () => {
    installDom();
    const dlg = makeEl('div', { role: 'dialog', tabindex: '-1' });
    const first = makeEl('button');
    const disabled = makeEl('button', { disabled: '' });
    const last = makeEl('button');
    dlg.children.push(first, disabled, last);

    focusDialog(asHtml(dlg));
    expect(document.activeElement).toBe(first);

    last.focus();
    const preventFwd = vi.fn();
    expect(trapDialogTab(asHtml(dlg), { key: 'Tab', shiftKey: false, preventDefault: preventFwd } as unknown as KeyboardEvent)).toBe(true);
    expect(preventFwd).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(first);

    const preventBack = vi.fn();
    expect(trapDialogTab(asHtml(dlg), { key: 'Tab', shiftKey: true, preventDefault: preventBack } as unknown as KeyboardEvent)).toBe(true);
    expect(preventBack).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(last);
  });

  it('wires promotion picker initial focus, Tab wrap, Escape cancel and focus return', () => {
    installDom();
    const opener = asHtml(makeEl('button'));
    const layer = makeEl('div');
    const dialog = makeEl('div', { role: 'dialog' });
    const q = makeEl('button');
    const n = makeEl('button');
    dialog.children.push(q, n);
    layer.children.push(dialog);

    let cancelled = 0;
    const ctl = bindPromotionDialog(asHtml(layer), () => {
      cancelled += 1;
      ctl.restore();
    });

    opener.focus();
    ctl.focus();
    expect(document.activeElement).toBe(q);

    const preventTab = vi.fn();
    const stopTab = vi.fn();
    layer.dispatch('keydown', { key: 'Tab', shiftKey: true, preventDefault: preventTab, stopPropagation: stopTab });
    expect(preventTab).toHaveBeenCalledTimes(1);
    expect(stopTab).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(n);

    const preventEsc = vi.fn();
    const stopEsc = vi.fn();
    layer.dispatch('keydown', { key: 'Escape', preventDefault: preventEsc, stopPropagation: stopEsc });
    expect(cancelled).toBe(1);
    expect(preventEsc).toHaveBeenCalledTimes(1);
    expect(stopEsc).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(opener);
  });

  it('gives every key to the newest open dialog, also when nothing in it has the focus', () => {
    const body = installDom();
    const listeners = new Set<(e: unknown) => void>();
    vi.stubGlobal('window', {
      addEventListener: (_type: string, fn: (e: unknown) => void, capture: boolean) => capture && listeners.add(fn),
      removeEventListener: (_type: string, fn: (e: unknown) => void) => listeners.delete(fn),
    });
    try {
      const press = (key: string) => {
        const event = { key, shiftKey: false, preventDefault: vi.fn(), stopPropagation: vi.fn() };
        for (const fn of listeners) fn(event);
        return event;
      };
      const opener = asHtml(makeEl('button'));
      opener.focus();
      const [below, above] = [vi.fn(), vi.fn()];
      const first = asHtml(makeEl('div', { tabindex: '-1' }));
      const second = asHtml(makeEl('div', { tabindex: '-1' }));
      const releaseFirst = holdDialogKeys(first, below);
      const releaseSecond = holdDialogKeys(second, above);
      expect(document.activeElement).toBe(second);

      asHtml(body).focus();
      expect(press('ArrowRight').stopPropagation).toHaveBeenCalledOnce();
      expect(document.activeElement).toBe(second);
      press('Escape');
      expect(above).toHaveBeenCalledOnce();
      expect(below).not.toHaveBeenCalled();

      releaseSecond();
      releaseSecond();
      expect(document.activeElement).toBe(first);
      press('Escape');
      expect(below).toHaveBeenCalledOnce();
      releaseFirst();
      expect(document.activeElement).toBe(opener);
      expect(listeners.size).toBe(0);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
