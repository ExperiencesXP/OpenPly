import type { AppSource, GradingStatus } from '../data/appTypes';
import { regradeAll, type RegradeSummary } from '../logic/gradingUpdate';
import { formatDecimal, formatNumber, t, type MessageKey } from '../i18n';
import { escapeHtml } from './icons';

export type GradingNoticeResult = 'updated' | 'later';

/** The complete post-update recap, including partial updates and every changed move class. */
export function gradingSummaryLines(s: RegradeSummary): string[] {
  const lines = [
    t('grading.updated', { count: s.updated, seconds: formatDecimal(s.elapsedMs / 1000, 1) }),
  ];
  if (s.brilliantDelta > 0) lines.push(t('grading.brilliantsGained', { count: s.brilliantDelta }));
  if (s.brilliantDelta < 0) lines.push(t('grading.brilliantsLost', { count: -s.brilliantDelta }));
  for (const [cls, delta] of Object.entries(s.classDeltas).sort(([a], [b]) => a.localeCompare(b))) {
    if (cls === 'brilliant' || delta === 0) continue;
    lines.push(`${delta > 0 ? '+' : ''}${formatNumber(delta)} ${t(`class.${cls}` as MessageKey)}`);
  }
  if (s.changedPlies > 0) lines.push(t('grading.changedMoves', { count: s.changedPlies }));
  if (s.skipped > 0) lines.push(t('grading.needsReanalysis', { count: s.skipped }));
  if (s.failed > 0) lines.push(t('grading.failed', { count: s.failed }));
  return lines;
}

/**
 * The one-time "Grading updated" dialog: a structured changelog, then either regrade every game
 * with saved evals or leave it for later. Games without evals are identified as needing fresh
 * engine analysis instead of being promised an impossible local update.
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
    const notes = status.notes
      .map(
        (note) => `<section class="gu-note"><h3>${escapeHtml(note.title)} <small>${escapeHtml(note.version)}</small></h3><ul>${note.highlights.map((h) => `<li>${escapeHtml(h)}</li>`).join('')}</ul></section>`,
      )
      .join('');
    const noRegradable = status.regradable_count === 0;
    scrim.innerHTML = `
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="guTitle" aria-describedby="guBody" tabindex="-1">
        <header class="modal-head"><h2 id="guTitle">${escapeHtml(t('grading.title'))}</h2></header>
        <div class="modal-text" id="guBody">
          <p>${escapeHtml(t('grading.intro'))}</p>
          ${notes}
          <progress id="guBar" max="${status.regradable_count}" value="0" aria-label="${escapeHtml(t('grading.title'))}" hidden></progress>
          <p id="guStatus" role="status" aria-live="polite"></p>
        </div>
        <footer class="modal-foot">
          <button class="chip-btn" id="guLater" type="button">${escapeHtml(t(noRegradable ? 'grading.close' : 'grading.later'))}</button>
          <button class="btn-primary" id="guUpdate" type="button" ${noRegradable ? 'hidden' : ''}>${escapeHtml(t('grading.update', { count: status.regradable_count }))}</button>
        </footer>
      </div>`;
    const q = <T extends HTMLElement>(sel: string) => scrim.querySelector<T>(sel) as T;
    const dialog = q('.modal');
    const later = q<HTMLButtonElement>('#guLater');
    const update = q<HTMLButtonElement>('#guUpdate');
    const bar = q<HTMLProgressElement>('#guBar');
    const statusEl = q('#guStatus');
    const needsAnalysis = status.stale_count - status.regradable_count;
    if (needsAnalysis > 0) statusEl.textContent = t('grading.needsReanalysis', { count: needsAnalysis });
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
        const summary = await regradeAll(source, status.regradable_count, (done, total) => {
          bar.value = done;
          statusEl.textContent = t('grading.progress', { done, total });
        });
        await dismiss();
        hooks.updated();
        bar.hidden = true;
        statusEl.textContent = gradingSummaryLines(summary).join(' · ');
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
        bar.hidden = true;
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
