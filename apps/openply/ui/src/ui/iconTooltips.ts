/**
 * Visible names for icon-only actions, on hover and on keyboard focus.
 *
 * A native `title` never shows for keyboard users, so one delegated listener shows the control's
 * `title` (or `aria-label`) in a small popover. Views need no wiring: any button or link whose face
 * is an icon or a glyph gets it. The popover can be hovered and Escape dismisses it (WCAG 1.4.13).
 */

const CONTROLS = 'button, a[href], summary, [role="button"]';
const HOVER_DELAY = 300;
/** Long enough to move the pointer from the control onto the label. */
const LEAVE_DELAY = 120;
const GAP = 6;
const EDGE = 4;

/** The name to show, or null when the control already says what it does. */
export function iconLabel(el: HTMLElement, savedTitle: string | null = null): string | null {
  // A letter or a digit on the face is a visible label. `innerText` skips CSS-hidden text.
  if (/[\p{L}\p{N}]/u.test(el.innerText ?? '')) return null;
  if (!(el.innerText ?? '').trim() && !el.querySelector('svg')) return null;
  const name = el.getAttribute('title') || savedTitle || el.getAttribute('aria-label');
  return name?.trim() || null;
}

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Below the control, or above when there is no room, and always inside the window. */
export function tooltipPosition(
  target: Box,
  tip: { width: number; height: number },
  view: { width: number; height: number },
): { left: number; top: number } {
  const below = target.top + target.height + GAP;
  const top = below + tip.height + EDGE <= view.height ? below : target.top - GAP - tip.height;
  const centred = target.left + target.width / 2 - tip.width / 2;
  return {
    left: Math.round(Math.max(EDGE, Math.min(centred, view.width - tip.width - EDGE))),
    top: Math.round(Math.max(EDGE, top)),
  };
}

export function installIconTooltips(doc: Document = document): void {
  const win = doc.defaultView!;
  const tip = doc.createElement('div');
  tip.className = 'icon-tip';
  // The control's accessible name already says this to a screen reader.
  tip.setAttribute('aria-hidden', 'true');
  tip.setAttribute('popover', 'manual');
  tip.hidden = true;

  let current: HTMLElement | null = null;
  let timer: number | undefined;
  const titles = new WeakMap<HTMLElement, string>();
  const observer = new MutationObserver(() => {
    if (!current?.isConnected) hide();
    else if (!tip.hidden) show(current);
  });

  /** Holds the native tooltip back while ours is up, so the two never stack. */
  const holdTitle = (el: HTMLElement) => {
    const title = el.getAttribute('title');
    if (title === null) return;
    titles.set(el, title);
    if (!el.hasAttribute('aria-label')) el.setAttribute('aria-label', title);
    el.removeAttribute('title');
  };

  function hide(): void {
    win.clearTimeout(timer);
    observer.disconnect();
    const title = current && titles.get(current);
    if (current && title !== undefined && title !== null) {
      if (!current.hasAttribute('title')) current.setAttribute('title', title);
      titles.delete(current);
    }
    current = null;
    if (tip.matches('[popover]:popover-open')) tip.hidePopover();
    tip.hidden = true;
  }

  function show(el: HTMLElement): void {
    const name = iconLabel(el, titles.get(el) ?? null);
    if (!name || !el.isConnected) return hide();
    holdTitle(el);
    observer.disconnect();
    tip.textContent = name;
    // Inside an open dialog the label has to belong to it, or the modal makes it inert.
    const home = el.closest('dialog[open]') ?? doc.body;
    if (tip.parentElement !== home) home.append(tip);
    tip.hidden = false;
    if (typeof tip.showPopover === 'function' && !tip.matches(':popover-open')) tip.showPopover();
    const box = el.getBoundingClientRect();
    const view = { width: doc.documentElement.clientWidth, height: doc.documentElement.clientHeight };
    const { left, top } = tooltipPosition(box, { width: tip.offsetWidth, height: tip.offsetHeight }, view);
    tip.style.left = `${left}px`;
    tip.style.top = `${top}px`;
    observer.observe(doc.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['aria-label', 'title'] });
  }

  const control = (target: EventTarget | null) =>
    target instanceof win.Element ? target.closest<HTMLElement>(CONTROLS) : null;

  const open = (el: HTMLElement, delay: number) => {
    if (el !== current) hide();
    win.clearTimeout(timer);
    if (!iconLabel(el, titles.get(el) ?? null)) return;
    current = el;
    holdTitle(el);
    if (delay) timer = win.setTimeout(() => show(el), delay);
    else show(el);
  };

  doc.addEventListener('pointerover', (e) => {
    if (e.pointerType === 'touch') return;
    if (tip.contains(e.target as Node)) return win.clearTimeout(timer);
    const el = control(e.target);
    if (!el) return;
    if (el === current && !tip.hidden) win.clearTimeout(timer);
    else open(el, HOVER_DELAY);
  });
  doc.addEventListener('pointerout', (e) => {
    const to = e.relatedTarget as Node | null;
    if (!current || (to && (current.contains(to) || tip.contains(to)))) return;
    if (!current.contains(e.target as Node) && !tip.contains(e.target as Node)) return;
    // A label opened from the keyboard stays with the focused control.
    if (current === doc.activeElement && current.matches(':focus-visible')) return;
    win.clearTimeout(timer);
    timer = win.setTimeout(hide, LEAVE_DELAY);
  });
  doc.addEventListener('focusin', (e) => {
    const el = control(e.target);
    if (el?.matches(':focus-visible')) open(el, 0);
  });
  doc.addEventListener('focusout', (e) => {
    if (e.target === current) hide();
  });
  doc.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') hide();
  }, true);
  doc.addEventListener('pointerdown', (e) => {
    if (!tip.contains(e.target as Node)) hide();
  }, true);
  // Focusing a control can scroll it into view: a focused control's label follows it instead.
  doc.addEventListener('scroll', () => {
    if (current && current === doc.activeElement && !tip.hidden) show(current);
    else hide();
  }, true);
  win.addEventListener('resize', hide);
  win.addEventListener('hashchange', hide);
}
