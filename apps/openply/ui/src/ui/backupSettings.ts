import type { ArchiveBackupStatus } from '../data/appTypes';
import { t as tr, tn } from '../i18n';
import { escapeHtml as esc, icons } from './icons';

export interface BackupSectionState {
  status: ArchiveBackupStatus | null;
  busy: 'backup' | 'restore' | null;
  msg: { ok: boolean; text: string } | null;
}

export const emptyBackupState = (): BackupSectionState => ({ status: null, busy: null, msg: null });

/**
 * Settings → Backup & restore. `available` is false outside the desktop app; `secretsInKeychain`
 * says whether saved keys and tokens live outside the archive (and so outside every backup).
 */
export function backupSection(state: BackupSectionState, available: boolean, secretsInKeychain: boolean): string {
  const head = `<h3>${tr('settings.backup')}</h3><p class="set-hint pad">${tr('backup.intro')}</p>`;
  if (!available) return `<section>${head}<p class="set-hint pad">${tr('backup.desktopOnly')}</p></section>`;

  const pending = state.status?.restore_pending ?? null;
  const last = state.status?.last_restore ?? null;
  const busy = state.busy !== null;

  let lastHtml = '';
  if (last) {
    const text = last.ok
      ? `${tn('backup.restored', last.games ?? 0)}${last.safety_copy ? ` ${tr('backup.safetyCopy', { path: esc(last.safety_copy) })}` : ''}`
      : tr('backup.restoreFailed', { error: esc(last.error ?? '') });
    lastHtml = `<div class="set-msg ${last.ok ? 'is-ok' : 'is-warn'}" role="status">${last.ok ? icons.check(15) : icons.warn(15)}<span>${text} <button class="link" type="button" data-action="dismissRestoreResult">${tr('backup.dismiss')}</button></span></div>`;
  }

  const pendingHtml = pending
    ? `<div class="set-msg" role="status">${icons.info(15)}<span>${tn('backup.pending', pending.games)}</span></div>
      <div class="btn-row"><button class="chip-btn" type="button" data-action="restartApp" data-primary ${busy ? 'disabled' : ''}>${icons.retry(14)}<span>${tr('backup.restartNow')}</span></button><button class="chip-btn" type="button" data-action="cancelRestore" ${busy ? 'disabled' : ''}>${tr('backup.keepCurrent')}</button></div>`
    : '';

  const spin = '<i class="an-spin"></i>';
  const buttons = `<div class="btn-row">
      <button class="chip-btn" type="button" data-action="backupArchive" ${busy ? 'disabled' : ''}>${state.busy === 'backup' ? spin : icons.download(14)}<span>${tr('backup.backUp')}</span></button>
      <button class="chip-btn" type="button" data-action="restoreArchive" ${busy ? 'disabled' : ''}>${state.busy === 'restore' ? spin : icons.retry(14)}<span>${tr('backup.restore')}</span></button>
    </div>`;

  const msgHtml = state.msg
    ? `<p class="set-msg ${state.msg.ok ? 'is-ok' : 'is-warn'}" role="${state.msg.ok ? 'status' : 'alert'}">${state.msg.ok ? icons.check(15) : icons.warn(15)}<span>${esc(state.msg.text)}</span></p>`
    : '';

  return `<section>${head}
    <p class="set-hint pad">${secretsInKeychain ? tr('backup.secretsInKeychain') : tr('backup.secretsInArchive')}</p>
    ${lastHtml}
    ${pendingHtml}
    ${buttons}
    ${msgHtml}
  </section>`;
}
