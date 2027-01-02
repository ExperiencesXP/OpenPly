import { t as tr, tn } from '../i18n';
import { localizeError } from '../i18n/errors';
import type { AccountGameCounts, RemoveGames } from '../data/appTypes';
import { holdDialogKeys } from './dialogFocus';
import { escapeHtml, icons } from './icons';

export interface RemoveAccountOptions {
  username: string;
  counts: AccountGameCounts;
  /** Throw to show the message in the dialog and keep it open. */
  onConfirm: (games: RemoveGames) => Promise<void>;
}

/** What the dialog offers. Choices that would remove the same games, or none, are left out. */
export function removalChoices({ own, shared }: AccountGameCounts): { games: RemoveGames; label: string; hint: string }[] {
  const choices: { games: RemoveGames; label: string; hint: string }[] = [
    { games: 'none', label: tr('accounts.removal.keep'), hint: tr('accounts.removal.keepHint') },
  ];
  if (own > 0) {
    choices.push({
      games: 'own',
      label: tn('accounts.removal.own', own),
      hint: shared > 0 ? tn('accounts.removal.ownHint', shared) : '',
    });
  }
  if (shared > 0) {
    choices.push({ games: 'all', label: tn('accounts.removal.all', own + shared), hint: tn('accounts.removal.allHint', shared) });
  }
  return choices;
}

/** Ask whether an account's games should leave the library with it. Keeping them is preselected. */
export function openRemoveAccountModal(opts: RemoveAccountOptions): Promise<boolean> {
  return new Promise((resolve) => {
    const choices = removalChoices(opts.counts);
    let busy = false;
    const scrim = document.createElement('div');
    scrim.className = 'modal-scrim';
    scrim.innerHTML = `
      <form class="modal modal-warn" role="dialog" aria-modal="true" aria-labelledby="mdTitle" tabindex="-1">
        <header class="modal-head"><span class="modal-ico">${icons.warn(22)}</span><h2 id="mdTitle">${escapeHtml(tr('accounts.removal.title', { username: opts.username }))}</h2></header>
        ${choices.length > 1
          ? `<fieldset class="modal-choices"><legend>${escapeHtml(tr('accounts.removal.question'))}</legend>${choices
              .map((c, i) => `<label class="modal-choice"><input type="radio" name="games" value="${c.games}"${i === 0 ? ' checked' : ''} /><span><b>${escapeHtml(c.label)}</b>${c.hint ? `<small>${escapeHtml(c.hint)}</small>` : ''}</span></label>`)
              .join('')}<p class="modal-note">${escapeHtml(tr('accounts.removal.warning'))}</p></fieldset>`
          : `<p class="modal-choices">${escapeHtml(tr('accounts.removal.noGames'))}</p>`}
        <p class="modal-err" id="mdErr" role="alert" hidden></p>
        <footer class="modal-foot">
          <button class="chip-btn" id="mdCancel" type="button">${escapeHtml(tr('modal.cancel'))}</button>
          <button class="btn-primary is-warn" id="mdOk" type="submit">${escapeHtml(tr('accounts.removeAccount'))}</button>
        </footer>
      </form>`;
    const form = scrim.querySelector('form') as HTMLFormElement;
    const ok = scrim.querySelector('#mdOk') as HTMLButtonElement;
    const cancel = scrim.querySelector('#mdCancel') as HTMLButtonElement;
    const err = scrim.querySelector('#mdErr') as HTMLElement;
    const close = (result: boolean) => {
      if (busy) return;
      scrim.remove();
      release();
      resolve(result);
    };
    const setBusy = (on: boolean) => {
      busy = on;
      form.querySelectorAll('input').forEach((input) => { input.disabled = on; });
      ok.disabled = on;
      cancel.disabled = on;
    };
    scrim.addEventListener('mousedown', (e) => {
      if (e.target === scrim) close(false);
    });
    cancel.addEventListener('click', () => close(false));
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      if (busy) return;
      const games = (form.querySelector<HTMLInputElement>('input[name="games"]:checked')?.value ?? 'none') as RemoveGames;
      err.hidden = true;
      setBusy(true);
      opts.onConfirm(games).then(
        () => {
          setBusy(false);
          close(true);
        },
        (error: unknown) => {
          setBusy(false);
          err.textContent = localizeError(error);
          err.hidden = false;
        },
      );
    });
    document.body.appendChild(scrim);
    const release = holdDialogKeys(form, () => close(false));
  });
}
