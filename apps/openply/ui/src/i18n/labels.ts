import { onLocaleChange, t, type MessageKey } from './index';

const targets = ['text', 'aria-label', 'placeholder', 'title'] as const;

/** Mark a persistent element in a template. Text labels belong on leaf elements. */
export function label(key: MessageKey, target: typeof targets[number] = 'text'): string {
  return `data-i18n-${target}="${key}"`;
}

/** Keep form values, focus and handlers intact when the language changes. */
export function bindLabels(root: HTMLElement, onChange?: () => void): () => void {
  const refresh = () => {
    for (const target of targets) {
      const attr = `data-i18n-${target}`;
      for (const node of root.querySelectorAll(`[${attr}]`)) {
        const text = t(node.getAttribute(attr) as MessageKey);
        if (target === 'text') node.textContent = text;
        else node.setAttribute(target, text);
      }
    }
  };
  refresh();
  return onLocaleChange(() => {
    refresh();
    onChange?.();
  });
}
