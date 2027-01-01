import type { DeepenOption } from '../logic/queue';
import { escapeHtml, icons } from './icons';

let close: ((refocus: boolean) => void) | null = null;

/**
 * Let the user pick how deep to go. One option needs no menu and is picked right away. The menu
 * sits on the page itself, so the clipped top bar and the recycled Library rows cannot cut it off.
 */
export function chooseDepth(
  anchor: HTMLElement,
  options: readonly DeepenOption[],
  label: (option: DeepenOption) => string,
  pick: (option: DeepenOption) => void,
): void {
  const wasOpen = close != null && anchor.getAttribute('aria-expanded') === 'true';
  close?.(false);
  if (wasOpen || options.length === 0) return;
  if (options.length === 1) {
    pick(options[0]!);
    return;
  }
  const menu = document.createElement('div');
  menu.className = 'tm-menu depth-menu';
  menu.setAttribute('role', 'menu');
  menu.setAttribute('aria-label', anchor.getAttribute('aria-label') ?? anchor.textContent?.trim() ?? '');
  menu.innerHTML = options
    .map((option, i) => `<button class="tm-item" role="menuitem" type="button" data-index="${i}"><span class="tm-ico">${icons.deepen(15)}</span><span class="tm-label">${escapeHtml(label(option))}</span></button>`)
    .join('');
  document.body.append(menu);
  const items = [...menu.querySelectorAll<HTMLButtonElement>('button')];

  const at = anchor.getBoundingClientRect();
  const { width, height } = menu.getBoundingClientRect();
  const below = at.bottom + 6;
  const top = below + height > window.innerHeight - 8 ? at.top - height - 6 : below;
  menu.style.left = `${Math.max(8, Math.min(at.left, window.innerWidth - width - 8))}px`;
  menu.style.top = `${Math.max(8, top)}px`;

  const outside = (e: Event) => {
    const target = e.target as Node;
    // A press on the button itself is left to its click, which closes the menu.
    if (!menu.contains(target) && !anchor.contains(target)) close?.(false);
  };
  // Only when the button itself moved away: a repaint behind the menu also reports scrolling.
  const moved = () => {
    const now = anchor.getBoundingClientRect();
    if (Math.abs(now.top - at.top) > 2 || Math.abs(now.left - at.left) > 2) close?.(false);
  };
  close = (refocus) => {
    close = null;
    document.removeEventListener('pointerdown', outside, true);
    document.removeEventListener('scroll', moved, true);
    window.removeEventListener('resize', moved);
    menu.remove();
    anchor.setAttribute('aria-expanded', 'false');
    if (refocus && anchor.isConnected) anchor.focus({ preventScroll: true });
  };
  document.addEventListener('pointerdown', outside, true);
  document.addEventListener('scroll', moved, true);
  window.addEventListener('resize', moved);
  menu.addEventListener('click', (e) => {
    const button = (e.target as HTMLElement).closest<HTMLElement>('[data-index]');
    if (!button) return;
    close?.(true);
    pick(options[Number(button.dataset['index'])]!);
  });
  menu.addEventListener('keydown', (e) => {
    // The arrow keys belong to the menu here, not to the board behind it.
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      close?.(true);
    } else if (e.key === 'Tab') {
      close?.(true);
    } else if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
      e.preventDefault();
      const now = items.indexOf(document.activeElement as HTMLButtonElement);
      const next = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : now + (e.key === 'ArrowDown' ? 1 : -1);
      items[(next + items.length) % items.length]!.focus();
    }
  });
  anchor.setAttribute('aria-expanded', 'true');
  items[0]!.focus({ preventScroll: true });
}
