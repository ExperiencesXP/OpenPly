/**
 * Shared keyboard-focus helpers for modal dialogs, drawers, popovers and promotion pickers:
 * - capture and restore the control that opened the dialog
 * - focus a sensible initial control inside the dialog
 * - keep Tab / Shift+Tab cycling inside the dialog without escaping to `document.body` or the page behind
 */

const FOCUSABLE = [
  'a[href]',
  'button:not(:disabled)',
  'input:not(:disabled):not([type="hidden"])',
  'select:not(:disabled)',
  'textarea:not(:disabled)',
  'summary',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

/** Visible, enabled focusable descendants of `dialog`. Works in real browsers and jsdom. */
export function dialogFocusables(dialog: HTMLElement): HTMLElement[] {
  const hasLayout = dialog.getBoundingClientRect().width > 0;
  return [...dialog.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => {
    if (el.closest('[hidden], [inert]')) return false;
    const details = el.closest('details');
    if (details && !details.open && el.tagName !== 'SUMMARY') return false;
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') return false;
    if (hasLayout) {
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) return false;
    }
    return true;
  });
}

/**
 * Remember the control that opened a dialog. When triggered from a `<details>` menu item whose menu
 * closes immediately, remember the menu's `<summary>` button instead.
 */
export function captureDialogOpener(): HTMLElement | null {
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  if (!active || active === document.body) return null;
  const menu = active.closest<HTMLDetailsElement>('details.tools-more');
  if (menu && !active.matches('summary')) {
    return menu.querySelector<HTMLElement>('summary') ?? active;
  }
  return active;
}

/** Return focus to `opener` if it is still mounted in the document. */
export function restoreDialogOpener(opener: HTMLElement | null): void {
  if (!opener || !opener.isConnected) return;
  opener.focus({ preventScroll: true });
}

/** Move initial focus into `dialog`: preferred selector, `[autofocus]`, first focusable, or `dialog`. */
export function focusDialog(dialog: HTMLElement, preferred?: string): void {
  const target = (preferred ? dialog.querySelector<HTMLElement>(preferred) : null)
    ?? dialog.querySelector<HTMLElement>('[autofocus]')
    ?? dialogFocusables(dialog)[0]
    ?? dialog;
  if (target === dialog && !dialog.hasAttribute('tabindex')) dialog.tabIndex = -1;
  target.focus({ preventScroll: true });
}

/** Keep Tab and Shift+Tab inside `dialog`. Returns true when the event was handled. */
export function trapDialogTab(dialog: HTMLElement, event: KeyboardEvent): boolean {
  if (event.key !== 'Tab') return false;
  const items = dialogFocusables(dialog);
  if (items.length === 0) {
    event.preventDefault();
    if (!dialog.hasAttribute('tabindex')) dialog.tabIndex = -1;
    dialog.focus({ preventScroll: true });
    return true;
  }
  const first = items[0]!;
  const last = items[items.length - 1]!;
  const active = document.activeElement as HTMLElement | null;
  if (event.shiftKey) {
    if (!active || active === first || active === dialog || !dialog.contains(active)) {
      event.preventDefault();
      last.focus();
      return true;
    }
  } else if (!active || active === last || !dialog.contains(active)) {
    event.preventDefault();
    first.focus();
    return true;
  }
  return false;
}

/**
 * Keyboard contract for inline promotion picker dialogs: initial focus on the first choice,
 * Tab trap across the four pieces, and Escape to cancel without firing board shortcuts behind it.
 */
export function bindPromotionDialog(
  layer: HTMLElement,
  onCancel: () => void,
): { focus(): void; restore(): void } {
  let opener: HTMLElement | null = null;
  layer.addEventListener('keydown', (event) => {
    const dialog = layer.querySelector<HTMLElement>('[role="dialog"]');
    if (!dialog) return;
    event.stopPropagation();
    if (event.key === 'Escape') {
      event.preventDefault();
      onCancel();
      return;
    }
    trapDialogTab(dialog, event);
  });
  return {
    focus() {
      opener = captureDialogOpener();
      const dialog = layer.querySelector<HTMLElement>('[role="dialog"]');
      if (dialog) focusDialog(dialog);
    },
    restore() {
      const target = opener;
      opener = null;
      restoreDialogOpener(target);
    },
  };
}
