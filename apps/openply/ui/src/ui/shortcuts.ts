import { t, type MessageKey } from '../i18n';
import type { Route, RouteName } from '../logic/router';

export interface ShortcutItem {
  keys: string[];
  label: MessageKey;
}

export interface ShortcutGroup {
  id: string;
  title: MessageKey;
  items: ShortcutItem[];
}

const KEY_NAMES: Record<string, MessageKey> = {
  'Right-click drag': 'shortcuts.key.rightClickDrag',
  'Right-click': 'shortcuts.key.rightClick',
  'Click': 'shortcuts.key.click',
  'Page Up': 'shortcuts.key.pageUp',
  'Page Down': 'shortcuts.key.pageDown',
  'Shift': 'shortcuts.key.shift',
  'Space': 'shortcuts.key.space',
  'Enter': 'shortcuts.key.enter',
  'Home': 'shortcuts.key.home',
  'End': 'shortcuts.key.end',
  'Ctrl': 'shortcuts.key.ctrl',
  'Backspace': 'shortcuts.key.backspace',
};
// Longer names come first, so "Right-click drag" is not read as "Right-click".
const KEY_NAME = new RegExp(Object.keys(KEY_NAMES).join('|'), 'g');

/** A key or mouse action as it is called in the reader's language. */
export function keyName(key: string): string {
  return key.replace(KEY_NAME, (name) => t(KEY_NAMES[name]!));
}

const boardItems: ShortcutItem[] = [
  { keys: ['Right-click drag'], label: 'shortcuts.boards.arrow' },
  { keys: ['Right-click'], label: 'shortcuts.boards.mark' },
  { keys: ['Shift'], label: 'shortcuts.boards.green' },
  { keys: ['Alt'], label: 'shortcuts.boards.blue' },
  { keys: ['Ctrl/⌘'], label: 'shortcuts.boards.red' },
  { keys: ['Shift+Alt'], label: 'shortcuts.boards.yellow' },
  { keys: ['Click'], label: 'shortcuts.boards.clear' },
];

const general: ShortcutGroup = {
  id: 'shortcut-general',
  title: 'shortcuts.screen.general',
  items: [
    { keys: ['?'], label: 'shortcuts.general.openHelp' },
    { keys: ['Esc'], label: 'shortcuts.general.closeDialog' },
  ],
};

const library: ShortcutGroup = {
  id: 'shortcut-library',
  title: 'shortcuts.screen.library',
  items: [
    { keys: ['Ctrl/⌘ K', '/'], label: 'shortcuts.library.focusSearch' },
    { keys: ['↑', '↓'], label: 'shortcuts.library.moveSelection' },
    { keys: ['Home', 'End'], label: 'shortcuts.library.firstLast' },
    { keys: ['Page Up', 'Page Down'], label: 'shortcuts.library.pageSelection' },
    { keys: ['F'], label: 'shortcuts.library.toggleFavourite' },
    { keys: ['Esc'], label: 'shortcuts.library.escape' },
  ],
};

const review: ShortcutGroup = {
  id: 'shortcut-review',
  title: 'shortcuts.screen.review',
  items: [
    { keys: ['←', '→'], label: 'shortcuts.review.previousNextMove' },
    { keys: ['↑', '↓'], label: 'shortcuts.review.previousNextKeyMove' },
    { keys: ['Home', 'End'], label: 'shortcuts.review.firstLastMove' },
    { keys: ['F'], label: 'shortcuts.review.flipBoard' },
    { keys: ['B'], label: 'shortcuts.review.showBestMove' },
    { keys: ['R'], label: 'shortcuts.review.retry' },
    { keys: ['E'], label: 'shortcuts.review.explorePosition' },
    { keys: ['Space'], label: 'shortcuts.review.toggleContinuation' },
  ],
};

const boards: ShortcutGroup = {
  id: 'shortcut-boards',
  title: 'shortcuts.screen.boards',
  items: boardItems,
};

const analysis: ShortcutGroup = {
  id: 'shortcut-analysis',
  title: 'shortcuts.screen.analysis',
  items: [
    { keys: ['←', '→'], label: 'shortcuts.analysis.previousNextMove' },
    { keys: ['↑', '↓', 'Home', 'End'], label: 'shortcuts.analysis.firstLastMove' },
    { keys: ['Space'], label: 'shortcuts.analysis.playBest' },
    { keys: ['F'], label: 'shortcuts.analysis.flipBoard' },
    { keys: ['Ctrl/⌘ V'], label: 'shortcuts.analysis.paste' },
  ],
};

const boardEditor: ShortcutGroup = {
  id: 'shortcut-board-editor',
  title: 'shortcuts.screen.boardEditor',
  items: [
    { keys: ['Ctrl/⌘ V'], label: 'shortcuts.boardEditor.pasteImage' },
    { keys: ['Esc'], label: 'shortcuts.boardEditor.close' },
  ],
};

const coachChat: ShortcutGroup = {
  id: 'shortcut-coach-chat',
  title: 'shortcuts.screen.coachChat',
  items: [
    { keys: ['Enter'], label: 'shortcuts.coachChat.send' },
    { keys: ['Shift+Enter'], label: 'shortcuts.coachChat.newLine' },
    { keys: ['↑', '↓', 'Page Up', 'Page Down', 'Home', 'End'], label: 'shortcuts.coachChat.scroll' },
  ],
};

const lineStudy: ShortcutGroup = {
  id: 'shortcut-line-study',
  title: 'shortcuts.screen.lineStudy',
  items: [
    { keys: ['←', '→'], label: 'shortcuts.lineStudy.previousNext' },
    { keys: ['Home', 'End'], label: 'shortcuts.lineStudy.startEnd' },
    { keys: ['Esc'], label: 'shortcuts.lineStudy.close' },
  ],
};

const insights: ShortcutGroup = {
  id: 'shortcut-insights',
  title: 'nav.insights',
  items: [
    { keys: ['←', '→'], label: 'shortcuts.insights.stepChart' },
    { keys: ['Shift+←', 'Shift+→'], label: 'shortcuts.insights.jumpChart' },
    { keys: ['Home', 'End'], label: 'shortcuts.insights.chartEnds' },
    { keys: ['Enter'], label: 'shortcuts.insights.pinChart' },
    { keys: ['Esc'], label: 'shortcuts.insights.closeChart' },
    { keys: ['Ctrl/⌘ K', '/'], label: 'shortcuts.insights.searchOpenings' },
  ],
};

const trainGroup = (id: string, title: MessageKey, items: ShortcutItem[]): ShortcutGroup => ({
  id: `shortcut-${id}`,
  title,
  items: [...items, ...boardItems],
});

const trainGroups: Record<string, ShortcutGroup> = {
  today: trainGroup('today', 'training.today.today', [
    { keys: ['Enter'], label: 'shortcuts.train.playTypedMove' },
  ]),
  puzzles: trainGroup('puzzles', 'shortcuts.screen.puzzles', [
    { keys: ['H'], label: 'shortcuts.puzzles.hint' },
    { keys: ['S'], label: 'shortcuts.puzzles.showSolution' },
    { keys: ['R'], label: 'shortcuts.puzzles.retry' },
    { keys: ['N'], label: 'shortcuts.puzzles.next' },
    { keys: ['←', '→'], label: 'shortcuts.puzzles.stepThroughSolution' },
    { keys: ['Enter'], label: 'shortcuts.train.playTypedMove' },
  ]),
  woodpecker: trainGroup('woodpecker', 'training.woodpecker.woodpeckerMethod', []),
  'blunder-shield': trainGroup('blunder-shield', 'training.blunderShield.blunderShield', []),
  practice: trainGroup('practice', 'training.practice.practice', []),
  clock: trainGroup('clock', 'training.clock.clockManagementTrainer', [
    { keys: ['Enter'], label: 'shortcuts.train.playTypedMove' },
  ]),
  calculation: trainGroup('calculation', 'training.calculation.calculation', [
    { keys: ['Ctrl/⌘ Enter'], label: 'shortcuts.calculation.submitVariation' },
    { keys: ['Backspace', 'Z', 'Ctrl/⌘ Z'], label: 'shortcuts.calculation.takeBackPremove' },
    { keys: ['Esc', 'Right-click'], label: 'shortcuts.calculation.clearPremoves' },
    { keys: ['V'], label: 'shortcuts.calculation.peekOriginal' },
  ]),
};

/** Return only shortcuts that work on this screen, with that screen's group first. */
export function shortcutGroupsFor(screen: RouteName | Route, section?: string): ShortcutGroup[] {
  const name = typeof screen === 'string' ? screen : screen.name;
  const trainSection = typeof screen === 'string'
    ? section
    : screen.name === 'train' ? screen.section : undefined;
  switch (name) {
    case 'library':
      return [library, general];
    case 'review':
      return [review, boards, coachChat, lineStudy, general];
    case 'analysis':
      return [analysis, boards, boardEditor, coachChat, lineStudy, general];
    case 'insights':
      return [insights, coachChat, general];
    case 'train': {
      const primary = trainGroups[trainSection ?? ''] ?? trainGroups.today!;
      return [primary, coachChat, lineStudy, general];
    }
    default:
      return [general];
  }
}

/** A control that takes typed text keeps keys such as ? and / for itself. */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!target) return false;
  const el = target as (EventTarget & { closest?: (selector: string) => Element | null; isContentEditable?: boolean });
  if (el.isContentEditable === true) return true;
  if (typeof el.closest !== 'function') return false;
  return Boolean(el.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"]'));
}

export function isShortcutHelpKey(event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'metaKey' | 'target'>): boolean {
  if (event.key !== '?' || event.ctrlKey || event.altKey || event.metaKey) return false;
  return !isTypingTarget(event.target);
}

/** Ctrl/Cmd+K and / focus a screen's search box when no text field or dialog is using the key. */
export function isSearchFocusKey(event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'metaKey' | 'target'>): boolean {
  if (event.altKey || isTypingTarget(event.target)) return false;
  if (event.key === '/' && !event.ctrlKey && !event.metaKey) return true;
  return (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k';
}

function isOpenDialog(el: Element): boolean {
  if (typeof el.closest === 'function' && el.closest('[hidden], [inert], [aria-hidden="true"]')) return false;
  if (el.tagName === 'DIALOG' && !el.hasAttribute('open')) return false;
  const view = (el as Element & { ownerDocument?: Document | null }).ownerDocument?.defaultView;
  const computed = view?.getComputedStyle?.(el)
    ?? (typeof globalThis.getComputedStyle === 'function' ? globalThis.getComputedStyle(el) : null);
  if (computed && (computed.display === 'none' || computed.visibility === 'hidden')) return false;
  return true;
}

export interface DialogQueryRoot {
  querySelector(selectors: string): Element | null;
  querySelectorAll?(selectors: string): ArrayLike<Element>;
}

export interface ShortcutEventTarget extends DialogQueryRoot {
  addEventListener(type: string, listener: EventListener): void;
  removeEventListener(type: string, listener: EventListener): void;
}

/** True while a native open dialog or a visible ARIA dialog covers the screen. */
export function hasOpenDialog(target: DialogQueryRoot): boolean {
  if (typeof target.querySelectorAll === 'function') {
    return Array.from(target.querySelectorAll('dialog, [role="dialog"], [role="alertdialog"]')).some(isOpenDialog);
  }
  const one = target.querySelector('dialog[open], [role="dialog"]:not([hidden])');
  return Boolean(one && isOpenDialog(one));
}

export function bindShortcutHelp(
  onOpen: () => void,
  target: ShortcutEventTarget,
): () => void {
  const onKey = (raw: Event) => {
    const event = raw as KeyboardEvent;
    if (event.defaultPrevented || !isShortcutHelpKey(event)) return;
    if (hasOpenDialog(target)) return;
    event.preventDefault();
    onOpen();
  };
  target.addEventListener('keydown', onKey);
  return () => target.removeEventListener('keydown', onKey);
}
