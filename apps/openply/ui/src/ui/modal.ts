import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { holdDialogKeys } from './dialogFocus';
import { escapeHtml, icons } from './icons';
import { keyName, type ShortcutGroup } from './shortcuts';

export interface WarningModalOptions {
  title: string;
  /** The policy text, shown verbatim. Blank lines separate paragraphs. */
  text: string;
  confirmLabel: string;
  /** Label of the second button. Defaults to Cancel. */
  cancelLabel?: string;
  /** A box the user must tick before confirming. Omit for a plain yes/no question. */
  checkLabel?: string;
  /** Read-only: no checkbox and no cancel, the button just closes. */
  readOnly?: boolean;
  /** Style the confirm button as a warning (default: whenever there is a box to tick). */
  danger?: boolean;
  /** Resolve to throw an error message that the dialog shows without closing. */
  onConfirm: () => Promise<void>;
}

/**
 * The during-game analysis warning. The text comes from the backend (`get_sealed_live_warning`) and
 * is inserted as text, never reworded; the confirm button stays disabled until the box is checked.
 * Resolves true when the user confirmed and `onConfirm` succeeded, false on cancel.
 */
export function openWarningModal(opts: WarningModalOptions): Promise<boolean> {
  return new Promise((resolve) => {
    const hasCheck = !opts.readOnly && opts.checkLabel !== undefined;
    const warn = !opts.readOnly && (opts.danger ?? hasCheck);
    const scrim = document.createElement('div');
    scrim.className = 'modal-scrim';
    scrim.innerHTML = `
      <div class="modal modal-warn" role="dialog" aria-modal="true" aria-labelledby="mdTitle" aria-describedby="mdText" tabindex="-1">
        <header class="modal-head"><span class="modal-ico">${hasCheck || opts.readOnly ? icons.shield(22) : icons.warn(22)}</span><h2 id="mdTitle">${escapeHtml(opts.title)}</h2></header>
        <div class="modal-text" id="mdText" tabindex="0" role="document" aria-label="${escapeHtml(tr('modal.warningText'))}"></div>
        ${hasCheck ? `<label class="modal-check"><input type="checkbox" id="mdCheck" /><span>${escapeHtml(opts.checkLabel ?? '')}</span></label>` : ''}
        <p class="modal-err" id="mdErr" role="alert" hidden></p>
        <footer class="modal-foot">
          ${opts.readOnly ? '' : `<button class="chip-btn" id="mdCancel" type="button">${opts.cancelLabel ? escapeHtml(opts.cancelLabel) : tr('modal.cancel')}</button>`}
          <button class="btn-primary${warn ? ' is-warn' : ''}" id="mdOk" type="button" ${hasCheck ? 'disabled' : ''}>${escapeHtml(opts.confirmLabel)}</button>
        </footer>
      </div>`;
    const dialog = scrim.querySelector<HTMLElement>('.modal') as HTMLElement;
    const textEl = scrim.querySelector<HTMLElement>('#mdText') as HTMLElement;
    for (const para of opts.text.split(/\n{2,}/)) {
      const trimmed = para.trim();
      if (!trimmed) continue;
      const p = document.createElement(trimmed.startsWith('"') ? 'blockquote' : 'p');
      p.textContent = trimmed;
      textEl.appendChild(p);
    }
    const check = (scrim.querySelector<HTMLInputElement>('#mdCheck') ?? { checked: true, addEventListener: () => undefined }) as HTMLInputElement;
    const ok = scrim.querySelector<HTMLButtonElement>('#mdOk') as HTMLButtonElement;
    const cancel = (scrim.querySelector<HTMLButtonElement>('#mdCancel') ?? { disabled: false, addEventListener: () => undefined }) as HTMLButtonElement;
    const err = scrim.querySelector<HTMLElement>('#mdErr') as HTMLElement;

    const close = (result: boolean) => {
      scrim.remove();
      release();
      resolve(result);
    };
    scrim.addEventListener('mousedown', (e) => {
      if (e.target === scrim) close(false);
    });
    check.addEventListener('change', () => {
      ok.disabled = !check.checked;
    });
    cancel.addEventListener('click', () => close(false));
    ok.addEventListener('click', () => {
      if (!check.checked) return;
      ok.disabled = true;
      cancel.disabled = true;
      err.hidden = true;
      opts
        .onConfirm()
        .then(() => close(true))
        .catch((e: unknown) => {
          err.hidden = false;
          err.textContent = localizeError(e);
          ok.disabled = !check.checked;
          cancel.disabled = false;
        });
    });
    document.body.appendChild(scrim);
    const release = holdDialogKeys(dialog, () => close(false));
  });
}

export interface ConfirmModalOptions {
  title: string;
  /** Shown as text. Blank lines separate paragraphs. */
  text: string;
  confirmLabel: string;
  /** The second choice. Defaults to Cancel. */
  cancelLabel?: string;
  /** Style the confirm button as a warning, for an action that loses data. */
  danger?: boolean;
}

/** A yes/no question in the app's own dialog, instead of `window.confirm`. True when confirmed. */
export function openConfirmModal(opts: ConfirmModalOptions): Promise<boolean> {
  return openWarningModal({ ...opts, onConfirm: async () => undefined });
}

export interface RenameModalOptions {
  title: string;
  label: string;
  value: string;
  maxLength: number;
  confirmLabel: string;
  emptyError: string;
  tooLongError: string;
  /** Resolve to throw an error message that the dialog shows without closing. */
  onSave: (name: string) => Promise<void>;
}

/** Rename dialog sharing the app's modal shell, focus trap and Escape handling. */
export function openRenameModal(opts: RenameModalOptions): Promise<boolean> {
  return new Promise((resolve) => {
    let saving = false;
    const scrim = document.createElement('div');
    scrim.className = 'modal-scrim';
    scrim.innerHTML = `
      <form class="modal modal-rename" role="dialog" aria-modal="true" aria-labelledby="mdTitle" tabindex="-1" novalidate>
        <header class="modal-head"><span class="modal-ico modal-ico-edit">${icons.edit(20)}</span><h2 id="mdTitle">${escapeHtml(opts.title)}</h2></header>
        <label class="modal-field" for="mdRenameInput">
          <span>${escapeHtml(opts.label)}</span>
          <input id="mdRenameInput" class="modal-input" type="text" autocomplete="off" />
        </label>
        <p class="modal-err" id="mdErr" role="alert" hidden></p>
        <footer class="modal-foot">
          <button class="chip-btn" id="mdCancel" type="button">${tr('modal.cancel')}</button>
          <button class="btn-primary" id="mdOk" type="submit">${escapeHtml(opts.confirmLabel)}</button>
        </footer>
      </form>`;
    const form = scrim.querySelector<HTMLFormElement>('form') as HTMLFormElement;
    const input = scrim.querySelector<HTMLInputElement>('#mdRenameInput') as HTMLInputElement;
    const ok = scrim.querySelector<HTMLButtonElement>('#mdOk') as HTMLButtonElement;
    const cancel = scrim.querySelector<HTMLButtonElement>('#mdCancel') as HTMLButtonElement;
    const err = scrim.querySelector<HTMLElement>('#mdErr') as HTMLElement;
    input.value = opts.value;

    const showErr = (message: string) => {
      err.hidden = false;
      err.textContent = message;
      input.setAttribute('aria-invalid', 'true');
      input.setAttribute('aria-describedby', 'mdErr');
    };
    const clearErr = () => {
      err.hidden = true;
      err.textContent = '';
      input.removeAttribute('aria-invalid');
      input.removeAttribute('aria-describedby');
    };
    const close = (result: boolean) => {
      if (saving) return;
      scrim.remove();
      release();
      resolve(result);
    };

    scrim.addEventListener('mousedown', (e) => {
      if (e.target === scrim) close(false);
    });
    cancel.addEventListener('click', () => close(false));
    input.addEventListener('input', clearErr);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      if (saving) return;
      const trimmed = input.value.trim();
      if (!trimmed) {
        showErr(opts.emptyError);
        input.focus();
        return;
      }
      if ([...trimmed].length > opts.maxLength) {
        showErr(opts.tooLongError);
        input.focus();
        return;
      }
      saving = true;
      input.disabled = true;
      ok.disabled = true;
      cancel.disabled = true;
      clearErr();
      opts
        .onSave(trimmed)
        .then(() => {
          saving = false;
          close(true);
        })
        .catch((error: unknown) => {
          saving = false;
          input.disabled = false;
          ok.disabled = false;
          cancel.disabled = false;
          showErr(localizeError(error));
          input.focus();
        });
    });
    document.body.appendChild(scrim);
    const release = holdDialogKeys(form, () => close(false));
    input.focus();
    input.select();
  });
}

/** Show the keyboard shortcuts for the current screen in the standard focus-trapped modal. */
export function openShortcutsModal(groups: ShortcutGroup[]): () => void {
  const scrim = document.createElement('div');
  scrim.className = 'modal-scrim';
  scrim.innerHTML = `
    <section class="modal modal-shortcuts" role="dialog" aria-modal="true" aria-labelledby="shortcutTitle" tabindex="-1">
      <header class="modal-head"><span class="modal-ico shortcut-question" aria-hidden="true">?</span><h2 id="shortcutTitle">${escapeHtml(tr('shortcuts.title'))}</h2></header>
      <div class="modal-text shortcut-groups">${groups.map(group => `
        <section class="shortcut-group" aria-labelledby="${escapeHtml(group.id)}">
          <h3 id="${escapeHtml(group.id)}">${escapeHtml(tr(group.title))}</h3>
          <dl>${group.items.map(item => `<div class="shortcut-row"><dt>${escapeHtml(tr(item.label))}</dt><dd>${item.keys.map(key => `<kbd>${escapeHtml(keyName(key))}</kbd>`).join(' ')}</dd></div>`).join('')}</dl>
        </section>`).join('')}
      </div>
      <footer class="modal-foot"><button class="btn-primary" type="button" data-close>${escapeHtml(tr('settings.close'))}</button></footer>
    </section>`;
  const dialog = scrim.querySelector<HTMLElement>('[role="dialog"]')!;
  const close = () => { scrim.remove(); release(); };
  scrim.addEventListener('mousedown', event => { if (event.target === scrim) close(); });
  scrim.querySelector('[data-close]')?.addEventListener('click', close);
  document.body.appendChild(scrim);
  const release = holdDialogKeys(dialog, close);
  return close;
}
