/** Keyboard map (spec 2.2). Pure so it can be unit tested; the DOM glue lives in ui/app.ts. */

export type KeyAction =
  | 'prev'
  | 'next'
  | 'prevKey'
  | 'nextKey'
  | 'first'
  | 'last'
  | 'flip'
  | 'best'
  | 'retry'
  | 'toggleShow'
  | 'explore'
  | 'escape';

export interface KeyLike {
  key: string;
  ctrlKey?: boolean;
  metaKey?: boolean;
  altKey?: boolean;
  target?: { tagName?: string; isContentEditable?: boolean; type?: string } | null;
}

const TEXT_INPUT_TYPES = new Set([
  'text',
  'search',
  'url',
  'tel',
  'email',
  'password',
  'number',
  'date',
  'time',
  'datetime-local',
  'month',
  'week',
]);

/** True while a text-entry control has focus: the review must never capture keys then. */
export function isTextEntry(target: KeyLike['target']): boolean {
  if (!target) return false;
  const tag = (target.tagName ?? '').toUpperCase();
  if (target.isContentEditable) return true;
  if (tag === 'TEXTAREA' || tag === 'SELECT') return true;
  if (tag === 'INPUT') return TEXT_INPUT_TYPES.has((target.type ?? 'text').toLowerCase());
  return false;
}

export function keyToAction(e: KeyLike): KeyAction | null {
  if (isTextEntry(e.target)) return null;
  // Space toggles a focused pause checkbox even when the Review shortcuts are active.
  if (e.target?.type === 'checkbox' && (e.key === ' ' || e.key === 'Spacebar')) return null;
  // Arrows and Space pick another option while a radio button has focus.
  if (e.target?.type === 'radio' && (e.key.startsWith('Arrow') || e.key === ' ')) return null;
  if (e.ctrlKey || e.metaKey || e.altKey) return null;
  switch (e.key) {
    case 'ArrowLeft':
      return 'prev';
    case 'ArrowRight':
      return 'next';
    case 'ArrowUp':
      return 'prevKey';
    case 'ArrowDown':
      return 'nextKey';
    case 'Home':
      return 'first';
    case 'End':
      return 'last';
    case 'f':
    case 'F':
      return 'flip';
    case 'b':
    case 'B':
      return 'best';
    case 'r':
    case 'R':
      return 'retry';
    case ' ':
    case 'Spacebar':
      return 'toggleShow';
    case 'e':
    case 'E':
      return 'explore';
    case 'Escape':
      return 'escape';
    default:
      return null;
  }
}
