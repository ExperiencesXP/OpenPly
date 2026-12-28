/** What names a control across a redraw: its tag, id, field and the action or item it carries. */
function identity(el: HTMLElement): string {
  return JSON.stringify([el.tagName, el.id, ...['name', 'value', 'href'].map((name) => el.getAttribute(name)), { ...el.dataset }]);
}

/** Controls of one kind: a later version of the same list has them in the same places. */
function kind(el: HTMLElement): string {
  return JSON.stringify([el.tagName, el.classList[0] ?? '', Object.keys(el.dataset)]);
}

/**
 * Replace the content of `el` and leave the keyboard focus on the control it was on. When that
 * control is gone, the focus goes to the one of the same kind in its place, else to `el` itself:
 * never to another action, and never back to the top of the page.
 */
export function replaceHtml(el: HTMLElement, html: string): void {
  const active = document.activeElement as HTMLElement | null;
  if (!active || active === el || !el.contains(active)) {
    el.innerHTML = html;
    return;
  }
  const all = (): HTMLElement[] => [...el.querySelectorAll<HTMLElement>(active.tagName)];
  const id = identity(active);
  const type = kind(active);
  const same = all().filter((x) => identity(x) === id).indexOf(active);
  const place = all().filter((x) => kind(x) === type).indexOf(active);
  el.innerHTML = html;
  const target = all().filter((x) => identity(x) === id)[same] ?? all().filter((x) => kind(x) === type)[place];
  target?.focus({ preventScroll: true });
  // A control that is disabled now does not take the focus.
  if (target && document.activeElement === target) return;
  if (!el.hasAttribute('tabindex')) el.tabIndex = -1;
  el.focus({ preventScroll: true });
}
