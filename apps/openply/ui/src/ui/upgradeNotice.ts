import type { AppSource, UpgradeCopy } from '../data/appTypes';
import { t } from '../i18n';
import { escapeHtml as esc, icons } from './icons';
import { formatBytes } from './updateSettings';
import './upgrade.css';

/** How to go back to the version from before the upgrade, as in the desktop shell's README. */
export function goBackHtml(copy: UpgradeCopy): string {
  const folder = copy.path.slice(0, -copy.name.length - 1);
  const steps = [
    t('upgrade.stepClose'),
    t('upgrade.stepMove', { folder }),
    t('upgrade.stepCopy', { name: copy.name }),
    t('upgrade.stepInstall'),
  ];
  return `<ol class="up-steps">${steps.map((step) => `<li>${esc(step)}</li>`).join('')}</ol><p>${esc(t('upgrade.goBackNote'))}</p>`;
}

export function upgradeNoticeHtml(copy: UpgradeCopy): string {
  return `<div class="modal" role="dialog" aria-modal="true" aria-labelledby="unTitle" aria-describedby="unText" tabindex="-1">
      <header class="modal-head"><span class="modal-ico">${icons.shield(22)}</span><h2 id="unTitle">${esc(t('upgrade.noticeTitle'))}</h2></header>
      <div class="modal-text" id="unText" tabindex="0">
        <p>${esc(t('upgrade.noticeText', { size: formatBytes(copy.bytes) }))}</p>
        <p><b>${esc(copy.path)}</b></p>
        <p>${esc(t('upgrade.whereToDelete', { section: t('settings.backup') }))}</p>
        <h3>${esc(t('upgrade.goBack'))}</h3>
        ${goBackHtml(copy)}
      </div>
      <footer class="modal-foot">
        <button class="chip-btn" type="button" data-notice="settings">${esc(t('upgrade.openSettings'))}</button>
        <button class="btn-primary" type="button" data-notice="ok">${esc(t('upgrade.understood'))}</button>
      </footer>
    </div>`;
}

/** After an upgrade: say once that a copy was kept, where, and how to go back. */
export async function showUpgradeNotice(source: AppSource, openSettings: () => void): Promise<void> {
  const copy = (await source.archiveBackupStatus?.())?.upgrade_notice;
  if (!copy) return;
  const previous = document.activeElement as HTMLElement | null;
  const scrim = document.createElement('div');
  scrim.className = 'modal-scrim up-scrim';
  scrim.innerHTML = upgradeNoticeHtml(copy);
  document.body.appendChild(scrim);
  const stops = [...scrim.querySelectorAll<HTMLElement>('[tabindex="0"], button')];
  scrim.querySelector<HTMLElement>('.modal')?.focus();
  const settings = await new Promise<boolean>((resolve) => {
    scrim.addEventListener('click', (event) => {
      const action = (event.target as HTMLElement).closest<HTMLElement>('[data-notice]')?.dataset['notice'];
      if (action) resolve(action === 'settings');
    });
    scrim.addEventListener('keydown', (event) => {
      // The page behind stays still: shortcuts listen on the document.
      event.stopPropagation();
      if (event.key === 'Escape') {
        event.preventDefault();
        resolve(false);
      } else if (event.key === 'Tab') {
        event.preventDefault();
        const at = stops.indexOf(document.activeElement as HTMLElement);
        const next = event.shiftKey ? (at <= 0 ? stops.length : at) - 1 : (at + 1) % stops.length;
        stops[next]?.focus();
      }
    });
  });
  scrim.remove();
  previous?.focus?.();
  // Seeing the notice again at the next start is harmless.
  await source.dismissUpgradeNotice?.().catch(() => undefined);
  if (settings) openSettings();
}
