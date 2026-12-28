import { describe, expect, it, vi } from 'vitest';
import { de } from '../i18n/de';
import { en } from '../i18n/en';
import { es } from '../i18n/es';
import { bindShortcutHelp, shortcutGroupsFor } from './shortcuts';

describe('keyboard shortcuts help', () => {
  function keyTarget() {
    let listener: ((event: Event) => void) | null = null;
    let dialogOpen = false;
    return {
      addEventListener: (_type: string, callback: EventListenerOrEventListenerObject) => { listener = callback as (event: Event) => void; },
      removeEventListener: () => { listener = null; },
      querySelector: () => dialogOpen ? ({} as Element) : null,
      dispatch(event: KeyboardEvent) { listener?.(event); },
      setDialogOpen(open: boolean) { dialogOpen = open; },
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
    for (const tag of ['input', 'textarea', 'select', '[contenteditable="true"]']) {
      target.dispatch(keyEvent({ closest: (selector: string) => selector.includes(tag.startsWith('[') ? 'contenteditable' : tag) ? ({} as Element) : null } as unknown as EventTarget));
    }
    for (const init of [{ ctrlKey: true }, { altKey: true }, { metaKey: true }]) {
      target.dispatch(keyEvent(null, init));
    }
    target.setDialogOpen(true);
    target.dispatch(keyEvent());
    expect(open).not.toHaveBeenCalled();
    unbind();
  });

  it('puts the current screen group first', () => {
    expect(shortcutGroupsFor('library')[0]?.title).toBe('shortcuts.screen.library');
    expect(shortcutGroupsFor('review')[0]?.title).toBe('shortcuts.screen.review');
    expect(shortcutGroupsFor('train')[0]?.title).toBe('shortcuts.screen.puzzles');
    expect(shortcutGroupsFor('analysis')[0]?.title).toBe('shortcuts.screen.analysis');
  });

  it('has localized text for every listed shortcut in all supported catalogs', () => {
    for (const group of shortcutGroupsFor('review')) {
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
