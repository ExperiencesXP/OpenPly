import type { MessageKey } from '../i18n';
import type { RouteName } from '../logic/router';

export interface ShortcutItem {
  keys: string[];
  label: MessageKey;
}

export interface ShortcutGroup {
  id: string;
  title: MessageKey;
  items: ShortcutItem[];
}

const lineStudy: ShortcutGroup = {
  id: 'shortcut-line-study',
  title: 'shortcuts.screen.lineStudy',
  items: [
    { keys: ['←', '→'], label: 'shortcuts.lineStudy.previousNext' },
    { keys: ['Home', 'End'], label: 'shortcuts.lineStudy.startEnd' },
  ],
};

const groups: Record<'library' | 'review' | 'train' | 'analysis', ShortcutGroup> = {
  library: {
    id: 'shortcut-library',
    title: 'shortcuts.screen.library',
    items: [
      { keys: ['↑', '↓'], label: 'shortcuts.library.moveSelection' },
      { keys: ['Home', 'End'], label: 'shortcuts.library.firstLast' },
      { keys: ['Page Up', 'Page Down'], label: 'shortcuts.library.pageSelection' },
      { keys: ['F'], label: 'shortcuts.library.toggleFavourite' },
    ],
  },
  review: {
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
      { keys: ['Space'], label: 'shortcuts.review.toggleMoveVisibility' },
    ],
  },
  train: {
    id: 'shortcut-train',
    title: 'shortcuts.screen.puzzles',
    items: [
      { keys: ['H'], label: 'shortcuts.puzzles.hint' },
      { keys: ['S'], label: 'shortcuts.puzzles.showSolution' },
      { keys: ['R'], label: 'shortcuts.puzzles.retry' },
      { keys: ['N'], label: 'shortcuts.puzzles.next' },
      { keys: ['←', '→'], label: 'shortcuts.puzzles.stepThroughSolution' },
    ],
  },
  analysis: {
    id: 'shortcut-analysis',
    title: 'shortcuts.screen.analysis',
    items: [
      { keys: ['←', '→'], label: 'shortcuts.analysis.previousNextMove' },
      { keys: ['↑', '↓'], label: 'shortcuts.analysis.firstLastMove' },
      { keys: ['Home', 'End'], label: 'shortcuts.analysis.firstLastMove' },
      { keys: ['F'], label: 'shortcuts.analysis.flipBoard' },
    ],
  },
};

/** Return only shortcuts that work on this screen, with that screen's group first. */
export function shortcutGroupsFor(screen: RouteName): ShortcutGroup[] {
  const primary = screen === 'library' ? groups.library : screen === 'train' ? groups.train : screen === 'analysis' ? groups.analysis : groups.review;
  return [primary, ...Object.values(groups).filter(group => group !== primary), lineStudy];
}

export function isShortcutHelpKey(event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'metaKey' | 'target'>): boolean {
  if (event.key !== '?' || event.ctrlKey || event.altKey || event.metaKey) return false;
  const target = event.target as (EventTarget & { closest?: (selector: string) => Element | null }) | null;
  if (!target || typeof target.closest !== 'function') return true;
  return !target.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"], [contenteditable="plaintext-only"]');
}

export function bindShortcutHelp(
  onOpen: () => void,
  target: Pick<Document, 'addEventListener' | 'removeEventListener' | 'querySelector'>,
): () => void {
  const onKey = (event: KeyboardEvent) => {
    if (!isShortcutHelpKey(event)) return;
    if (target.querySelector('dialog[open], [role="dialog"]:not([hidden])')) return;
    event.preventDefault();
    onOpen();
  };
  target.addEventListener('keydown', onKey);
  return () => target.removeEventListener('keydown', onKey);
}
