import { localizeError } from '../i18n/errors';
import type { AppSource, ArchiveCopyFailure, StartChoice } from '../data/appTypes';
import { t } from '../i18n';
import { escapeHtml as esc, icons } from './icons';
import { formatBytes } from './updateSettings';
import './upgrade.css';

export interface StartGateState {
  failure: ArchiveCopyFailure;
  /** The choice being carried out. */
  busy: StartChoice | null;
  /** Why the archive could not be opened after a choice. It may have been upgraded by then. */
  error: string | null;
  /** Whether opening it was tried before, so that it may no longer be as it was. */
  touched: boolean;
}

/** Why the copy failed, in the reader's words. */
export function copyFailureText(failure: ArchiveCopyFailure): string {
  const { folder, needed_bytes: needed, free_bytes: free, missing_bytes: missing } = failure;
  if (failure.reason === 'not_writable') return t('upgrade.notWritable', { folder });
  if (failure.reason !== 'disk_full') return t('upgrade.other', { folder });
  if (needed == null || free == null || missing == null) return t('upgrade.diskFullPlain', { folder });
  return t('upgrade.diskFull', { folder, needed: formatBytes(needed), free: formatBytes(free), missing: formatBytes(missing) });
}

export function startGateHtml({ failure, busy, error, touched }: StartGateState): string {
  const off = busy ? 'disabled' : '';
  const status = busy === 'try_again' && error == null ? t('upgrade.copying') : busy ? t('upgrade.opening') : '';
  const text = error != null
    ? `<p role="alert">${esc(t('upgrade.openFailedText', { folder: failure.folder }))}</p>
        <p class="up-detail">${esc(t('upgrade.detail', { detail: error }))}</p>`
    : `<p>${esc(t('upgrade.intro'))}</p>
        <p><b>${esc(copyFailureText(failure))}</b></p>
        <p>${touched ? '' : `${esc(t('upgrade.unchanged'))} `}${esc(t('upgrade.noWayBack'))}</p>
        <p class="up-detail">${esc(t('upgrade.detail', { detail: failure.detail }))}</p>`;
  return `<div class="modal-scrim up-scrim">
    <main class="modal modal-warn" aria-labelledby="sgTitle" aria-describedby="sgText" tabindex="-1">
      <header class="modal-head"><span class="modal-ico">${icons.warn(22)}</span><h1 id="sgTitle">${esc(t(error != null ? 'upgrade.openFailed' : 'upgrade.title'))}</h1></header>
      <div class="modal-text" id="sgText" tabindex="0">
        ${text}
      </div>
      <p class="modal-err up-status" role="status">${busy ? '<i class="an-spin"></i>' : ''}${esc(status)}</p>
      <footer class="modal-foot">
        <button class="chip-btn" type="button" data-start="quit">${esc(t('upgrade.quit'))}</button>
        ${error != null ? '' : `<button class="chip-btn" type="button" data-start="without_copy" ${off}>${esc(t('upgrade.withoutCopy'))}</button>`}
        <button class="btn-primary" type="button" data-start="try_again" ${off}>${esc(t('upgrade.tryAgain'))}</button>
      </footer>
    </main>
  </div>`;
}

/**
 * Before the app exists: when the archive needs an upgrade and could not be copied first, ask what
 * to do and wait. Resolves once the shell has opened the archive. Nothing else may be asked of
 * `source` until then.
 */
export async function passStartGate(host: HTMLElement, source: AppSource): Promise<void> {
  const failure = await source.startStatus?.();
  if (!failure) return;
  let state: StartGateState = { failure, busy: null, error: null, touched: false };
  const render = () => {
    host.innerHTML = startGateHtml(state);
  };
  render();
  host.querySelector<HTMLElement>('main')?.focus();
  await new Promise<void>((resolve) => {
    const choose = async (choice: StartChoice) => {
      state = { ...state, busy: choice };
      render();
      try {
        const again = await source.startChoose!(choice);
        if (!again) {
          host.removeEventListener('click', onClick);
          host.replaceChildren();
          resolve();
          return;
        }
        state = { ...state, failure: again, busy: null, error: null };
      } catch (e) {
        state = { ...state, busy: null, error: localizeError(e), touched: true };
      }
      render();
      // The reason may have changed: read it again, with the button one Tab away.
      host.querySelector<HTMLElement>('#sgText')?.focus();
    };
    const onClick = (event: Event) => {
      const action = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-start]')?.dataset['start'];
      if (action === 'quit') void source.quitApp?.();
      else if (action === 'try_again' || action === 'without_copy') void choose(action);
    };
    host.addEventListener('click', onClick);
  });
}
