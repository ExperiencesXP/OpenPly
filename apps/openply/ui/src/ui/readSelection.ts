/**
 * Right-click on selected text: read it aloud, or copy it.
 *
 * One listener for the whole page. It only replaces the platform's menu when the click is on a
 * selection that can be read, so text fields, boards and plain right-clicks keep theirs. Reading
 * is asked for here, so it does not depend on the coach's read-aloud switch.
 */
import { languages, t as tr } from '../i18n';
import type { Language } from '../i18n/locale';
import type { VoiceOptions } from '../data/types';
import { proseToSpeech } from '../logic/speech';
import { icons } from './icons';
import type { Voice } from './voice';

const EDGE = 4;

interface Deps {
  voice: Voice;
  options: () => VoiceOptions | null | undefined;
  toast: (message: string) => void;
}

/** The language `el` is written in, or null when it is one the voices do not know. */
export function textLanguage(el: Pick<Element, 'closest'> | null): Language | null {
  const code = el?.closest('[lang]')?.getAttribute('lang')?.toLowerCase().split('-')[0] ?? '';
  return Object.hasOwn(languages, code) ? code as Language : null;
}

/** At the pointer, moved back inside the window where it would stick out. */
export function menuPosition(
  at: { x: number; y: number },
  menu: { width: number; height: number },
  view: { width: number; height: number },
): { left: number; top: number } {
  return {
    left: Math.round(Math.max(EDGE, Math.min(at.x, view.width - menu.width - EDGE))),
    top: Math.round(Math.max(EDGE, Math.min(at.y, view.height - menu.height - EDGE))),
  };
}

export function installReadSelection({ voice, options, toast }: Deps): () => void {
  const off = new AbortController();
  const { signal } = off;
  let menu: HTMLElement | null = null;
  let bar: HTMLElement | null = null;
  let opener: HTMLElement | null = null;

  /** On top of everything, and inside an open modal dialog so it can be used there. */
  const showOnTop = (el: HTMLElement, near: Element | null) => {
    (near?.closest('dialog[open]') ?? document.body).append(el);
    el.setAttribute('popover', 'manual');
    el.showPopover?.();
  };

  const closeMenu = (refocus = false) => {
    if (!menu) return;
    menu.remove();
    menu = null;
    if (refocus && opener?.isConnected) opener.focus({ preventScroll: true });
    opener = null;
  };

  const updateBar = () => {
    const text = bar?.querySelector('span');
    const label = tr(voice.loading ? 'readSelection.loading' : 'readSelection.reading');
    if (text && text.textContent !== label) text.textContent = label;
  };

  const read = (text: string, language: Language, near: Element | null) => {
    if (!voice.canSpeak(options(), language)) return toast(tr('voiceSettings.silent', { language: languages[language] }));
    const mine = document.createElement('div');
    mine.className = 'read-bar';
    mine.innerHTML = `${icons.speaker(16)}<span role="status"></span><button type="button" class="chip-btn"></button>`;
    const stop = mine.querySelector('button')!;
    stop.textContent = tr('readSelection.stop');
    stop.addEventListener('click', () => voice.cancel());
    // Ends the text being read before, which takes that bar away.
    voice.speak(proseToSpeech(text, language), options(), language, () => {
      mine.remove();
      if (bar === mine) bar = null;
    });
    if (!voice.busy) return;
    bar = mine;
    showOnTop(mine, near);
    updateBar();
  };

  const openMenu = (at: { x: number; y: number }, text: string, language: Language, near: Element | null) => {
    closeMenu();
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const el = document.createElement('div');
    menu = el;
    el.className = 'read-menu';
    el.setAttribute('role', 'menu');
    el.setAttribute('aria-label', tr('readSelection.menu'));
    const add = (icon: string, label: string, run: () => void) => {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'tm-item';
      item.setAttribute('role', 'menuitem');
      item.tabIndex = -1;
      item.innerHTML = `<span class="tm-ico" aria-hidden="true">${icon}</span><span></span>`;
      item.lastElementChild!.textContent = label;
      item.addEventListener('click', () => {
        closeMenu(true);
        run();
      });
      el.append(item);
    };
    add(icons.speaker(16), tr('voiceSettings.readAloud'), () => read(text, language, near));
    add(icons.copy(16), tr('readSelection.copy'), () => {
      Promise.resolve()
        .then(() => navigator.clipboard.writeText(text))
        .catch(() => toast(tr('readSelection.copyFailed')));
    });
    showOnTop(el, near);
    const view = { width: document.documentElement.clientWidth, height: document.documentElement.clientHeight };
    const { left, top } = menuPosition(at, { width: el.offsetWidth, height: el.offsetHeight }, view);
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
    el.querySelector('button')!.focus({ preventScroll: true });
  };

  document.addEventListener('contextmenu', (e) => {
    if (menu?.contains(e.target as Node)) return e.preventDefault();
    closeMenu();
    // Shift + right-click keeps the platform's own menu within reach.
    if (e.defaultPrevented || e.shiftKey || !(e.target instanceof Element)) return;
    if (e.target.closest('input, textarea, select, [contenteditable]')) return;
    const selection = document.getSelection();
    const text = selection?.toString().trim();
    if (!selection?.rangeCount || !text) return;
    const range = selection.getRangeAt(0);
    const rects = [...range.getClientRects()];
    const inside = rects.some((r) => e.clientX >= r.left - 2 && e.clientX <= r.right + 2 && e.clientY >= r.top - 2 && e.clientY <= r.bottom + 2);
    // Opened with the keyboard, the event has no pointer and its place says nothing.
    const byKeyboard = (e as PointerEvent).pointerType === '';
    const last = rects.at(-1);
    if (!last || (!inside && !byKeyboard)) return;
    const node = range.commonAncestorContainer;
    const near = node instanceof Element ? node : node.parentElement;
    const language = textLanguage(near);
    if (!language) return;
    e.preventDefault();
    openMenu(inside ? { x: e.clientX, y: e.clientY } : { x: last.left, y: last.bottom }, text, language, near);
  }, { signal });

  // Before the page's shortcuts, which would step through the game or close a panel.
  document.addEventListener('keydown', (e) => {
    if (!menu) return;
    const items = [...menu.querySelectorAll('button')];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const focus = (i: number) => items[(i + items.length) % items.length]!.focus();
    if (e.key === 'ArrowDown') focus(at + 1);
    else if (e.key === 'ArrowUp') focus(at - 1);
    else if (e.key === 'Home') focus(0);
    else if (e.key === 'End') focus(-1);
    else if (e.key === 'Escape' || e.key === 'Tab') closeMenu(true);
    else {
      // Enter and Space press the focused item; nothing reaches the page behind.
      e.stopPropagation();
      return;
    }
    e.preventDefault();
    e.stopPropagation();
  }, { capture: true, signal });
  document.addEventListener('pointerdown', (e) => {
    if (menu && !menu.contains(e.target as Node)) closeMenu();
  }, { capture: true, signal });
  document.addEventListener('scroll', () => closeMenu(), { capture: true, signal });
  // A dialog that closes takes the bar's place in the page away, not the voice.
  document.addEventListener('close', (e) => {
    if (bar && (e.target as Node).contains(bar)) showOnTop(bar, null);
  }, { capture: true, signal });
  for (const event of ['resize', 'blur', 'hashchange']) window.addEventListener(event, () => closeMenu(), { signal });
  const unlisten = voice.onVoicesChanged(updateBar);

  return () => {
    off.abort();
    unlisten();
    closeMenu();
    if (bar) voice.cancel();
  };
}
