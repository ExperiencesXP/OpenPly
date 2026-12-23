/**
 * Scrolls a row of tabs so that the selected one is in view, without moving the page around it.
 * Narrow screens show only the first few tabs of a row.
 */
export function keepTabInView(row: HTMLElement | null): void {
  const tab = row?.querySelector<HTMLElement>('[aria-selected="true"], [aria-pressed="true"], [aria-current], .is-current');
  if (!row || !tab) return;
  row.scrollLeft = tab.offsetLeft - row.offsetLeft - (row.clientWidth - tab.offsetWidth) / 2;
}
