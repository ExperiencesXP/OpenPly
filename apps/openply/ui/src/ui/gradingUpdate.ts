import type { AppSource, GradingStatus } from '../data/appTypes';
import { regradeAll, type RegradeSummary } from '../logic/gradingUpdate';
import { t } from '../i18n';
import { escapeHtml } from './icons';

export type GradingNoticeResult = 'updated' | 'later';

function summaryLines(s: RegradeSummary): string[] {
  const lines = [t('grading.updated', { count: s.updated })];
  if (s.brilliantDelta > 0) lines.push(t('grading.brilliantsGained', { count: s.brilliantDelta }));
  if (s.brilliantDelta < 0) lines.push(t('grading.brilliantsLost', { count: -s.brilliantDelta }));
  if (s.changedPlies > 0) lines.push(t('grading.changedMoves', { count: s.changedPlies }));
  return lines;
}

/**
 * The one-time "Grading updated" dialog: what changed in plain words, then either regrade the
 * archive now (fast, local, from stored engine results) or leave it for later. Either choice
 * marks the notice as seen; "Later" leaves the Insights banner and open-time regrading in place.
 */
export function openGradingUpdateModal(
  source: AppSource,
  status: GradingStatus,
  hooks: { viewInsights(): void; updated(): void },
): Promise<GradingNoticeResult> {
  return new Promise((resolve) => {
    const previous = document.activeElement as HTMLElement | null;
    const scrim = document.createElement('div');
    scrim.className = 'modal-scrim';
    const highlights = status.notes.flatMap((n) => n.highlights);
    scrim.innerHTML = `
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="guTitle" aria-describedby="guBody" tabindex="-1">
        <header class="modal-head"><h2 id="guTitle">${escapeHtml(t('grading.title'))}</h2></header>
        <div class="modal-text" id="guBody">
          <p>${escapeHtml(t('grading.intro'))}</p>
          <ul>${highlights.map((h) => `<li>${escapeHtml(h)}</li>`).join('')}</ul>
          <progress id="guBar" max="${status.stale_count}" value="0" hidden></progress>
          <p id="guStatus" role="status" aria-live="polite"></p>
        </div>
        <footer class="modal-foot">
          <button class="chip-btn" id="guLater" type="button">${escapeHtml(t('grading.later'))}</button>
          <button class="btn-primary" id="guUpdate" type="button">${escapeHtml(t('grading.update', { count: status.stale_count }))}</button>
        </footer>
      </div>`;
    const q = <T extends HTMLElement>(sel: string) => scrim.querySelector<T>(sel) as T;
    const dialog = q('.modal');
    const later = q<HTMLButtonElement>('#guLater');
    const update = q<HTMLButtonElement>('#guUpdate');
    const bar = q<HTMLProgressElement>('#guBar');
    const statusEl = q('#guStatus');
    let busy = false;

    const close = (result: GradingNoticeResult) => {
      scrim.removeEventListener('keydown', onKey);
      scrim.remove();
      previous?.focus?.();
      resolve(result);
    };
    const dismiss = async () => {
      try {
        await source.dismissGradingNotice?.();
      } catch {
        // Seeing the notice again next launch is harmless.
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !busy) {
        e.preventDefault();
        e.stopPropagation();
        void dismiss().then(() => close('later'));
        return;
      }
      if (e.key !== 'Tab') return;
      const focusable = [...dialog.querySelectorAll<HTMLElement>('button:not(:disabled), [tabindex="0"]')].filter(
        (el) => el.offsetParent !== null,
      );
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (!first || !last) return;
      if (e.shiftKey && (document.activeElement === first || document.activeElement === dialog)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    };
    scrim.addEventListener('keydown', onKey);
    scrim.addEventListener('mousedown', (e) => {
      if (e.target === scrim && !busy) void dismiss().then(() => close('later'));
    });
    later.onclick = () => void dismiss().then(() => close('later'));
    update.onclick = async () => {
      busy = true;
      later.disabled = true;
      update.disabled = true;
      bar.hidden = false;
      try {
        const summary = await regradeAll(source, status.stale_count, (done, total) => {
          bar.value = done;
          statusEl.textContent = t('grading.progress', { done, total });
        });
        await dismiss();
        hooks.updated();
        bar.hidden = true;
        statusEl.textContent = summaryLines(summary).join(' · ');
        later.textContent = t('grading.close');
        later.disabled = false;
        update.textContent = t('grading.viewInsights');
        update.disabled = false;
        later.onclick = () => close('updated');
        update.onclick = () => {
          close('updated');
          hooks.viewInsights();
        };
      } catch {
        statusEl.textContent = t('grading.error');
        later.disabled = false;
        update.disabled = false;
      } finally {
        busy = false;
      }
    };
    document.body.appendChild(scrim);
    dialog.focus();
  });
}
