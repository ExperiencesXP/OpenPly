import { afterEach, describe, expect, it, vi } from 'vitest';
import { de } from '../i18n/de';
import { en } from '../i18n/en';
import { es } from '../i18n/es';
import { setLanguage } from '../i18n';
import { bindShortcutHelp, hasOpenDialog, isSearchFocusKey, isShortcutHelpKey, keyName, shortcutGroupsFor, type ShortcutGroup } from './shortcuts';

interface FakeDialog {
  tagName?: string;
  hidden?: boolean;
  inert?: boolean;
  ariaHidden?: boolean;
  open?: boolean;
  display?: string;
  visibility?: string;
}

function dialogEl(opts: FakeDialog = {}): Element {
  const hidden = Boolean(opts.hidden || opts.inert || opts.ariaHidden);
  return {
    tagName: opts.tagName ?? 'DIV',
    hasAttribute: (name: string) => name === 'open' && Boolean(opts.open),
    closest: (selector: string) => hidden && selector.includes('[') ? ({} as Element) : null,
    ownerDocument: {
      defaultView: {
        getComputedStyle: () => ({ display: opts.display ?? 'block', visibility: opts.visibility ?? 'visible' }),
      },
    },
  } as unknown as Element;
}

describe('keyboard shortcuts help', () => {
  function keyTarget() {
    let listener: ((event: Event) => void) | null = null;
    let dialogs: Element[] = [];
    return {
      addEventListener: (_type: string, callback: EventListenerOrEventListenerObject) => { listener = callback as (event: Event) => void; },
      removeEventListener: () => { listener = null; },
      querySelector: () => dialogs[0] ?? null,
      querySelectorAll: () => dialogs,
      dispatch(event: KeyboardEvent) { listener?.(event); },
      setDialogOpen(open: boolean) { dialogs = open ? [dialogEl({ tagName: 'SECTION' })] : []; },
      setDialogs(next: Element[]) { dialogs = next; },
    };
  }

  function keyEvent(target: EventTarget | null = null, init: KeyboardEventInit = {}) {
    let prevented = false;
    return {
      key: '?', ctrlKey: false, altKey: false, metaKey: false, target,
      ...init,
      preventDefault() { prevented = true; },
      get defaultPrevented() { return prevented; },
    } as KeyboardEvent;
  }

  it('opens from ? including layouts that use Shift', () => {
    const open = vi.fn();
    const target = keyTarget();
    const unbind = bindShortcutHelp(open, target);
    const event = keyEvent(null, { shiftKey: true });
    target.dispatch(event);
    expect(open).toHaveBeenCalledOnce();
    expect(event.defaultPrevented).toBe(true);
    unbind();
  });

  it('does not open while typing or while another dialog is open', () => {
    const open = vi.fn();
    const target = keyTarget();
    const unbind = bindShortcutHelp(open, target);
    for (const tag of ['input', 'textarea', 'select', '[contenteditable="true"]', '[role="textbox"]']) {
      target.dispatch(keyEvent({ closest: (selector: string) => selector.includes(tag.startsWith('[') ? tag.slice(1, -1).split('=')[0]! : tag) ? ({} as Element) : null } as unknown as EventTarget));
    }
    target.dispatch(keyEvent({ isContentEditable: true } as unknown as EventTarget));
    for (const init of [{ ctrlKey: true }, { altKey: true }, { metaKey: true }]) {
      target.dispatch(keyEvent(null, init));
    }
    target.setDialogOpen(true);
    target.dispatch(keyEvent());
    expect(open).not.toHaveBeenCalled();
    unbind();
  });

  it('ignores an already handled ? key', () => {
    const open = vi.fn();
    const target = keyTarget();
    const unbind = bindShortcutHelp(open, target);
    const event = keyEvent();
    Object.defineProperty(event, 'defaultPrevented', { value: true });
    target.dispatch(event);
    expect(open).not.toHaveBeenCalled();
    unbind();
  });

  it('does not block ? for hidden, inert or CSS-hidden role=dialog panels', () => {
    const open = vi.fn();
    const target = keyTarget();
    const unbind = bindShortcutHelp(open, target);
    target.setDialogs([
      dialogEl({ hidden: true }),
      dialogEl({ inert: true }),
      dialogEl({ ariaHidden: true }),
      dialogEl({ display: 'none' }),
      dialogEl({ visibility: 'hidden' }),
      dialogEl({ tagName: 'DIALOG', open: false }),
    ]);
    expect(hasOpenDialog(target)).toBe(false);
    target.dispatch(keyEvent());
    expect(open).toHaveBeenCalledOnce();
    target.setDialogs([dialogEl({ tagName: 'DIALOG', open: true })]);
    expect(hasOpenDialog(target)).toBe(true);
    target.dispatch(keyEvent());
    expect(open).toHaveBeenCalledOnce();
    unbind();
  });

  it('opens search with Ctrl/Cmd+K or / unless a field is taking the text', () => {
    expect(isSearchFocusKey(keyEvent(null, { key: 'k', ctrlKey: true }))).toBe(true);
    expect(isSearchFocusKey(keyEvent(null, { key: 'k', metaKey: true }))).toBe(true);
    expect(isSearchFocusKey(keyEvent(null, { key: '/' }))).toBe(true);
    expect(isSearchFocusKey(keyEvent(null, { key: '/', ctrlKey: true }))).toBe(false);
    expect(isSearchFocusKey(keyEvent(null, { key: '/', altKey: true }))).toBe(false);
    expect(isSearchFocusKey(keyEvent({ closest: (sel: string) => sel.includes('input') ? ({} as Element) : null } as unknown as EventTarget, { key: '/', }))).toBe(false);
    expect(isShortcutHelpKey(keyEvent(null, { key: 'k', ctrlKey: true }))).toBe(false);
  });

  it('puts the current screen group first and only shows shortcuts for that screen', () => {
    expect(shortcutGroupsFor('library')[0]?.title).toBe('shortcuts.screen.library');
    expect(shortcutGroupsFor('review')[0]?.title).toBe('shortcuts.screen.review');
    expect(shortcutGroupsFor('analysis')[0]?.title).toBe('shortcuts.screen.analysis');
    expect(shortcutGroupsFor({ name: 'train', section: 'puzzles' })[0]?.title).toBe('shortcuts.screen.puzzles');
    expect(shortcutGroupsFor('library').map((g) => g.title)).not.toContain('shortcuts.screen.review');
    expect(shortcutGroupsFor('settings').map((g) => g.id)).toEqual(['shortcut-general']);
    expect(shortcutGroupsFor('review').map((g) => g.id)).toEqual([
      'shortcut-review', 'shortcut-boards', 'shortcut-coach-chat', 'shortcut-line-study', 'shortcut-general',
    ]);
    expect(shortcutGroupsFor('analysis').map((g) => g.id)).toContain('shortcut-board-editor');
  });

  it('names the exercise for every Train section and does not show Puzzles shortcuts elsewhere', () => {
    const puzzles = shortcutGroupsFor({ name: 'train', section: 'puzzles' })[0]!;
    expect(puzzles.title).toBe('shortcuts.screen.puzzles');
    expect(puzzles.items.map((item) => item.label)).toEqual(expect.arrayContaining([
      'shortcuts.puzzles.hint', 'shortcuts.puzzles.showSolution', 'shortcuts.puzzles.retry',
      'shortcuts.puzzles.next', 'shortcuts.puzzles.stepThroughSolution', 'shortcuts.train.playTypedMove',
    ]));
    const expected: Record<string, string> = {
      today: 'training.today.today',
      puzzles: 'shortcuts.screen.puzzles',
      woodpecker: 'training.woodpecker.woodpeckerMethod',
      'blunder-shield': 'training.blunderShield.blunderShield',
      practice: 'training.practice.practice',
      clock: 'training.clock.clockManagementTrainer',
      calculation: 'training.calculation.calculation',
    };
    for (const [section, title] of Object.entries(expected)) {
      const group = shortcutGroupsFor({ name: 'train', section })[0]!;
      expect(group.title, section).toBe(title);
      expect(group.items.length, section).toBeGreaterThan(0);
      if (section !== 'puzzles') expect(group.items.map((item) => item.label), section).not.toContain('shortcuts.puzzles.hint');
    }
    expect(shortcutGroupsFor({ name: 'train', section: 'clock' })[0]!.items.map((item) => item.label)).toContain('shortcuts.train.playTypedMove');
    expect(shortcutGroupsFor({ name: 'train', section: 'calculation' })[0]!.items.map((item) => item.label)).toContain('shortcuts.calculation.submitVariation');
    expect(shortcutGroupsFor({ name: 'train', section: 'practice' })[0]!.items.map((item) => item.keys).flat()).toContain('Right-click drag');
  });

  it('lists the board modifiers, coach chat, image editor, Escape, Enter and clipboard shortcuts', () => {
    const labels = (groups: ShortcutGroup[]) => groups.flatMap((g) => g.items.map((item) => item.label));
    const keys = (groups: ShortcutGroup[], label: string) => groups.flatMap((g) => g.items).find((item) => item.label === label)?.keys;
    const review = shortcutGroupsFor('review');
    expect(keys(review, 'shortcuts.review.toggleContinuation')).toEqual(['Space']);
    expect(keys(review, 'shortcuts.review.flipBoard')).toEqual(['F']);
    expect(keys(review, 'shortcuts.review.explorePosition')).toEqual(['E']);
    expect(keys(review, 'shortcuts.review.retry')).toEqual(['R']);
    expect(labels(review)).toContain('shortcuts.coachChat.send');
    expect(labels(review)).toContain('shortcuts.lineStudy.close');
    const boards = review.find((g) => g.id === 'shortcut-boards')!;
    for (const key of ['Shift', 'Alt', 'Ctrl/⌘', 'Shift+Alt']) {
      expect(boards.items.map((item) => item.keys).flat()).toContain(key);
    }
    const analysis = shortcutGroupsFor('analysis');
    expect(keys(analysis, 'shortcuts.analysis.paste')).toEqual(['Ctrl/⌘ V']);
    expect(keys(analysis, 'shortcuts.boardEditor.pasteImage')).toEqual(['Ctrl/⌘ V']);
    expect(keys(analysis, 'shortcuts.analysis.flipBoard')).toEqual(['F']);
    const library = shortcutGroupsFor('library');
    expect(keys(library, 'shortcuts.library.focusSearch')).toEqual(['Ctrl/⌘ K', '/']);
    expect(keys(library, 'shortcuts.library.toggleFavourite')).toEqual(['F']);
    expect(keys(library, 'shortcuts.general.openHelp')).toEqual(['?']);
    expect(keys(library, 'shortcuts.general.closeDialog')).toEqual(['Esc']);
    const insights = shortcutGroupsFor('insights');
    expect(labels(insights)).toEqual(expect.arrayContaining([
      'shortcuts.insights.stepChart', 'shortcuts.insights.pinChart', 'shortcuts.insights.closeChart', 'shortcuts.insights.searchOpenings',
    ]));
  });

  it('has localized text for every listed shortcut in all supported catalogs', () => {
    const routes = ['library', 'review', 'analysis', 'insights', 'player', 'opening', 'import', 'settings'] as const;
    const sections = ['today', 'puzzles', 'woodpecker', 'blunder-shield', 'practice', 'clock', 'calculation'];
    const all = [
      ...routes.flatMap((route) => shortcutGroupsFor(route)),
      ...sections.flatMap((section) => shortcutGroupsFor({ name: 'train', section })),
    ];
    for (const group of all) {
      expect(en[group.title], group.title).toBeTruthy();
      expect(es[group.title], group.title).toBeTruthy();
      expect(de[group.title], group.title).toBeTruthy();
      for (const item of group.items) {
        expect(en[item.label], item.label).toBeTruthy();
        expect(es[item.label], item.label).toBeTruthy();
        expect(de[item.label], item.label).toBeTruthy();
      }
    }
  });
});

describe('Key names', () => {
  afterEach(() => setLanguage('en'));

  it('names keys and mouse actions in the reader’s language', () => {
    expect(['Right-click drag', 'Shift+Enter', 'Ctrl/⌘ K', 'F'].map(keyName)).toEqual(['Right-click drag', 'Shift+Enter', 'Ctrl/⌘ K', 'F']);
    setLanguage('de');
    expect(['Right-click drag', 'Shift+Enter', 'Ctrl/⌘ K', 'Page Up'].map(keyName)).toEqual(['Rechtsklick und ziehen', 'Umschalt+Eingabe', 'Strg/⌘ K', 'Bild ↑']);
  });
});
