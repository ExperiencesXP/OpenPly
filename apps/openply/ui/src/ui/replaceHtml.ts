function datasetKey(el: HTMLElement): string {
  const ds = el.dataset;
  let out = '';
  for (const k in ds) out += `\0${k}=${ds[k] ?? ''}`;
  return out;
}

function datasetNames(el: HTMLElement): string {
  const ds = el.dataset;
  let out = '';
  for (const k in ds) out += `\0${k}`;
  return out;
}

/** What names a control across a redraw: its tag, id, field and the action or item it carries. */
function identity(el: HTMLElement): string {
  return `${el.tagName}\x01${el.id}\x01${el.getAttribute('name') ?? '\x02'}\x01${el.getAttribute('value') ?? '\x02'}\x01${el.getAttribute('href') ?? '\x02'}\x01${datasetKey(el)}`;
}

/** Controls of one kind: a later version of the same list has them in the same places. */
function kind(el: HTMLElement): string {
  return `${el.tagName}\x01${el.classList[0] ?? ''}\x01${datasetNames(el)}`;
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
  const tag = active.tagName;
  const id = identity(active);
  const type = kind(active);
  let same = 0;
  let place = 0;
  const before = el.getElementsByTagName(tag);
  for (let i = 0; i < before.length; i++) {
    const x = before[i] as HTMLElement;
    if (x === active) break;
    if (identity(x) === id) same++;
    if (kind(x) === type) place++;
  }
  el.innerHTML = html;
  const after = el.getElementsByTagName(tag);
  let target: HTMLElement | undefined;
  let fallback: HTMLElement | undefined;
  let sameSeen = 0;
  let placeSeen = 0;
  for (let i = 0; i < after.length; i++) {
    const x = after[i] as HTMLElement;
    if (identity(x) === id) {
      if (sameSeen === same) {
        target = x;
        break;
      }
      sameSeen++;
    }
    if (!fallback && kind(x) === type) {
      if (placeSeen === place) fallback = x;
      placeSeen++;
    }
  }
  const focusTarget = target ?? fallback;
  focusTarget?.focus({ preventScroll: true });
  // A control that is disabled now does not take the focus.
  if (focusTarget && document.activeElement === focusTarget) return;
  if (!el.hasAttribute('tabindex')) el.tabIndex = -1;
  el.focus({ preventScroll: true });
}
