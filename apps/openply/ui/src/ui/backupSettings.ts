import type { ArchiveBackupStatus } from '../data/appTypes';
import { formatDateTime, t as tr, tn } from '../i18n';
import { escapeHtml as esc, icons } from './icons';
import { formatBytes } from './updateSettings';
import { goBackHtml } from './upgradeNotice';

export interface BackupSectionState {
  status: ArchiveBackupStatus | null;
  busy: 'backup' | 'restore' | null;
  msg: { ok: boolean; text: string } | null;
  /** Whether a new backup offers to carry preferences. */
  includePreferences: boolean;
}

export const emptyBackupState = (): BackupSectionState => ({ status: null, busy: null, msg: null, includePreferences: true });

/**
 * Settings → Backup & restore. `available` is false outside the desktop app; `secretsInKeychain`
 * indicates whether the system keychain is available for new secrets.
 */
export function backupSection(state: BackupSectionState, available: boolean, secretsInKeychain: boolean): string {
  const head = `<h3>${tr('settings.backup')}</h3><p class="set-hint pad">${tr('backup.intro')}</p>`;
  if (!available) return `<section>${head}<p class="set-hint pad">${tr('backup.desktopOnly')}</p></section>`;

  const pending = state.status?.restore_pending ?? null;
  const last = state.status?.last_restore ?? null;
  const busy = state.busy !== null;

  let lastHtml = '';
  if (last) {
    const parts: string[] = [];
    if (last.ok) {
      parts.push(tn('backup.restored', last.games ?? 0));
      if (last.preferences === true) parts.push(tr('backup.preferencesUsed'));
      else if (last.preferences === false) parts.push(tr('backup.preferencesKept'));
      if (last.engine_choice_needed) parts.push(tr('backup.engineChoiceNeeded'));
      if (last.safety_copy) parts.push(tr('backup.safetyCopy', { path: esc(last.safety_copy) }));
    } else if (last.error === null) {
      parts.push(tr('backup.restoreInterrupted'));
    } else {
      parts.push(tr('backup.restoreFailed', { error: esc(last.error) }));
    }
    const text = parts.join(' ');
    lastHtml = `<div class="set-msg ${last.ok ? 'is-ok' : 'is-warn'}" role="status">${last.ok ? icons.check(15) : icons.warn(15)}<span>${text} <button class="link" type="button" data-action="dismissRestoreResult">${tr('backup.dismiss')}</button></span></div>`;
  }

  const pendingPrefs = pending && state.status?.restore_preferences != null
    ? ` ${tr(state.status.restore_preferences ? 'backup.pendingPreferencesUsed' : 'backup.pendingPreferencesKept')}`
    : '';
  const pendingHtml = pending
    ? `<div class="set-msg" role="status">${icons.info(15)}<span>${tn('backup.pending', pending.games)}${pendingPrefs}</span></div>
      <div class="btn-row"><button class="chip-btn" type="button" data-action="restartApp" data-primary ${busy ? 'disabled' : ''}>${icons.retry(14)}<span>${tr('backup.restartNow')}</span></button><button class="chip-btn" type="button" data-action="cancelRestore" ${busy ? 'disabled' : ''}>${tr('backup.keepCurrent')}</button></div>`
    : '';

  const spin = '<i class="an-spin"></i>';
  const prefsChoice = `<label class="set-row">
      <span class="set-text"><span class="set-label">${tr('backup.includePreferences')}</span><span class="set-hint">${tr('backup.includePreferencesHelp')}</span></span>
      <input type="checkbox" data-backup-prefs ${state.includePreferences ? 'checked' : ''} ${busy ? 'disabled' : ''} aria-label="${esc(tr('backup.includePreferences'))}">
    </label>`;
  const buttons = `${prefsChoice}<div class="btn-row">
      <button class="chip-btn" type="button" data-action="backupArchive" ${busy ? 'disabled' : ''}>${state.busy === 'backup' ? spin : icons.download(14)}<span>${tr('backup.backUp')}</span></button>
      <button class="chip-btn" type="button" data-action="restoreArchive" ${busy ? 'disabled' : ''}>${state.busy === 'restore' ? spin : icons.retry(14)}<span>${tr('backup.restore')}</span></button>
    </div>`;

  const copies = state.status?.upgrade_copies ?? [];
  const copiesHtml = copies.length
    ? `<section><h3>${esc(tr('upgrade.copiesTitle'))}</h3>${copies.map((copy) => `<div class="up-copy">
        <p><b>${esc(tr('upgrade.copyMade', { date: formatDateTime(copy.made_ms), size: formatBytes(copy.bytes) }))}</b><br>${esc(copy.path)}</p>
        <details><summary>${esc(tr('upgrade.goBack'))}</summary>${goBackHtml(copy)}</details>
        <div class="btn-row"><button class="chip-btn" type="button" data-action="deleteUpgradeCopy" data-name="${esc(copy.name)}" ${busy ? 'disabled' : ''}>${esc(tr('upgrade.delete'))}</button></div>
      </div>`).join('')}</section>`
    : '';

  const msgHtml = state.msg
    ? `<p class="set-msg ${state.msg.ok ? 'is-ok' : 'is-warn'}" role="${state.msg.ok ? 'status' : 'alert'}">${state.msg.ok ? icons.check(15) : icons.warn(15)}<span>${esc(state.msg.text)}</span></p>`
    : '';

  return `<section>${head}
    <p class="set-hint pad">${secretsInKeychain ? tr('backup.secretsInKeychain') : tr('backup.secretsInArchive')}</p>
    ${lastHtml}
    ${pendingHtml}
    ${buttons}
    ${msgHtml}
  </section>${copiesHtml}`;
}
