import type { ReviewSettings } from '../data/types';
import { t as tr } from '../i18n';
import { escapeHtml as esc, icons } from './icons';

export interface LichessTokenSectionState {
  open: boolean;
  msg: { ok: boolean; text: string } | null;
}

/** Validate a newly entered Lichess sync token before sending it to the backend. */
export function validateLichessSyncToken(raw: string): { ok: true; token: string } | { ok: false; message: string } {
  const token = raw.trim();
  if (!token) return { ok: false, message: tr('settings.tokenRequired') };
  if (!/^[\x21-\x7E]+$/.test(token)) return { ok: false, message: tr('accounts.lichessToken.whitespace') };
  return { ok: true, token };
}

/**
 * Tucked-away optional Lichess personal API token block under Settings → Accounts.
 * Kept collapsed by default so Accounts stays uncluttered; shows a badge when a token is stored
 * and offers Save/Replace and Remove inside.
 */
export function lichessTokenSection(settings: ReviewSettings, state: LichessTokenSectionState): string {
  const hasToken = Boolean(settings.lichess_sync_token?.trim());
  const noKeychain = settings.secrets_in_keychain !== true;
  const msgHtml = state.msg
    ? `<p class="set-msg ${state.msg.ok ? 'is-ok' : 'is-warn'}" role="${state.msg.ok ? 'status' : 'alert'}">${state.msg.ok ? icons.check(15) : icons.warn(15)}<span>${esc(state.msg.text)}</span></p>`
    : '';
  return `<details class="upd-adv" data-lichess-token-details ${state.open ? 'open' : ''}>
    <summary><span>${esc(tr('accounts.lichessToken.summary'))}</span>${hasToken ? ` <span class="set-badge">${esc(tr('accounts.lichessToken.savedBadge'))}</span>` : ''}</summary>
    <div class="set-row is-stack">
      <div class="set-text">
        <span class="set-label">${esc(tr('accounts.lichessToken.label'))}</span>
        <span class="set-hint" id="lichessSyncTokenHelp">${esc(tr('accounts.lichessToken.benefits'))}</span>
        <span class="set-hint">${esc(tr('accounts.lichessToken.permission'))}</span>
        <span class="set-hint">${esc(tr('accounts.lichessToken.privacy'))}</span>
      </div>
      ${noKeychain ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(tr('accounts.lichessToken.noKeychain'))}</span></p>` : ''}
      <p class="set-hint" data-lichess-token-status>${esc(tr(!hasToken ? 'accounts.lichessToken.statusEmpty' : noKeychain ? 'accounts.lichessToken.statusSavedElsewhere' : 'accounts.lichessToken.statusSaved'))}</p>
      <form class="inline-form" data-form="lichessSyncToken" autocomplete="off">
        <label class="field">
          <span class="sr-only">${esc(tr('accounts.lichessToken.inputLabel'))}</span>
          <input id="lichessSyncTokenInput" name="token" type="password" value="" placeholder="${esc(tr(hasToken ? 'accounts.lichessToken.placeholderSaved' : 'accounts.lichessToken.placeholderEmpty'))}" spellcheck="false" autocomplete="new-password" aria-label="${esc(tr('accounts.lichessToken.inputLabel'))}" aria-describedby="lichessSyncTokenHelp" ${noKeychain ? 'disabled' : ''} />
        </label>
        <button class="chip-btn" type="submit" ${noKeychain ? 'disabled' : ''}>${esc(tr(hasToken ? 'accounts.lichessToken.replace' : 'updateSettings.saveToken'))}</button>
        <button class="chip-btn" type="button" data-action="clearLichessSyncToken" ${hasToken ? '' : 'disabled'}>${esc(tr('accounts.lichessToken.remove'))}</button>
      </form>
      ${msgHtml}
    </div>
  </details>`;
}
