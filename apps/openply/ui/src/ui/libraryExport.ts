import type {
  AppSource,
  LibraryPgnExportOptions,
  LibraryPgnExportResult,
} from '../data/appTypes';
import { MOVE_CLASSES, type MoveClass, type ReviewSettings } from '../data/types';
import { onLocaleChange, t as tr, tn } from '../i18n';
import { localizeError } from '../i18n/errors';
import { KEY_EXPORT_CLASSES } from '../logic/pgnExport';
import { captureDialogOpener, focusDialog, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { classLabel } from './format';
import { escapeHtml, icons } from './icons';
import { replaceHtml } from './replaceHtml';

export interface LibraryExportDeps {
  getSettings(): ReviewSettings;
  titleOf(id: string): string;
  onToast(message: string): void;
  onBusy(busy: boolean): void;
}

/** The result lines shown after an export, also used by unit tests. */
export function libraryExportResultLines(result: LibraryPgnExportResult): string[] {
  if (result.cancelled) return [tr('libraryExport.cancelled')];
  const lines: string[] = [];
  if (result.exported > 0) {
    lines.push(tn('libraryExport.exported', result.exported));
    if (result.plain > 0) lines.push(tn('libraryExport.exportedPlain', result.plain));
  } else {
    lines.push(tr('libraryExport.noneExported'));
  }
  return lines;
}

/** The options a batch export shares with the single-game annotated export dialog. */
export class LibraryExportDialog {
  private ids: string[] = [];
  private includeGrades = true;
  private selectedClasses = new Set<MoveClass>(KEY_EXPORT_CLASSES);
  private includeEvals = true;
  private includeClocks = true;
  private includeCoachNotes = false;
  private busy = false;
  private cancelling = false;
  private progress = { done: 0, total: 0 };
  private result: LibraryPgnExportResult | null = null;
  private error: string | null = null;
  private abort: AbortController | null = null;
  private opener: HTMLElement | null = null;

  constructor(
    readonly dialog: HTMLDialogElement,
    private readonly source: AppSource,
    private readonly deps: LibraryExportDeps,
  ) {
    onLocaleChange(() => {
      if (dialog.open) this.render();
    });
    dialog.addEventListener('keydown', (e) => {
      if (!dialog.open) return;
      // No shortcut of the Library behind the dialog (Esc would also clear the selection).
      e.stopPropagation();
      trapDialogTab(dialog, e);
    });
    dialog.addEventListener('cancel', (e) => {
      if (this.busy) {
        e.preventDefault();
        this.cancelExport();
      }
    });
    dialog.addEventListener('close', () => {
      // Navigating away from the Library closes the dialog and stops an unfinished export.
      this.abort?.abort();
      const opener = this.opener;
      this.opener = null;
      restoreDialogOpener(opener);
    });
    dialog.addEventListener('click', (e) => {
      const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button');
      if (!btn || btn.disabled) return;
      const action = btn.dataset['libExport'];
      if (action === 'close') {
        if (!this.busy) this.dialog.close();
      } else if (action === 'keyClasses') {
        this.selectedClasses = new Set(KEY_EXPORT_CLASSES);
        this.render();
      } else if (action === 'allClasses') {
        this.selectedClasses = new Set(MOVE_CLASSES);
        this.render();
      } else if (action === 'export') {
        void this.exportGames();
      } else if (action === 'cancelExport') {
        this.cancelExport();
      }
    });
    dialog.addEventListener('change', (e) => {
      const input = e.target as HTMLInputElement;
      const name = input.name;
      if (name === 'includeGrades') this.includeGrades = input.checked;
      else if (name === 'includeEvals') this.includeEvals = input.checked;
      else if (name === 'includeClocks') this.includeClocks = input.checked;
      else if (name === 'includeCoachNotes') this.includeCoachNotes = input.checked;
      else if (name === 'cls') {
        const cls = input.value as MoveClass;
        if (input.checked) this.selectedClasses.add(cls);
        else this.selectedClasses.delete(cls);
      }
      this.render();
    });
  }

  get isBusy(): boolean {
    return this.busy;
  }

  open(ids: readonly string[]): void {
    if (this.busy || ids.length === 0) return;
    this.opener = captureDialogOpener();
    this.ids = [...ids];
    this.progress = { done: 0, total: this.ids.length };
    this.result = null;
    this.error = null;
    this.cancelling = false;
    this.render();
    if (!this.dialog.open) this.dialog.showModal();
    focusDialog(this.dialog);
  }

  close(): void {
    if (this.dialog.open) this.dialog.close();
  }

  /** The options sent for the selected games. */
  buildOptions(): LibraryPgnExportOptions {
    return {
      include_grades: this.includeGrades,
      selected_classes: [...this.selectedClasses],
      include_evals: this.includeEvals,
      include_clocks: this.includeClocks,
      include_coach_notes: this.includeCoachNotes,
    };
  }

  private cancelExport(): void {
    if (!this.busy || this.cancelling) return;
    this.cancelling = true;
    this.abort?.abort();
    this.render();
  }

  private async exportGames(): Promise<void> {
    if (this.busy || this.ids.length === 0) return;
    const run = this.source.exportLibraryPgn;
    if (!run) return;
    this.busy = true;
    this.cancelling = false;
    this.error = null;
    this.result = null;
    this.progress = { done: 0, total: this.ids.length };
    this.abort = new AbortController();
    this.deps.onBusy(true);
    this.render();
    try {
      const result = await run.call(this.source, {
        ids: [...this.ids],
        options: this.buildOptions(),
        filename: 'openply-selected-games.pgn',
      }, (done, total) => {
        this.progress = { done, total };
        this.paintProgress();
      }, this.abort.signal);
      this.result = result;
      if (result.cancelled) {
        this.deps.onToast(tr('libraryExport.cancelled'));
      } else if (result.exported === 0) {
        this.deps.onToast(tr('libraryExport.noneExported'));
      } else if (result.failed.length > 0) {
        this.deps.onToast(tn('libraryExport.exportedWithErrors', result.failed.length));
      } else {
        this.deps.onToast(
          tn('libraryExport.exported', result.exported) +
          (result.plain > 0 ? ` ${tn('libraryExport.exportedPlain', result.plain)}` : ''),
        );
      }
    } catch (e) {
      this.error = localizeError(e);
      this.deps.onToast(this.error);
    } finally {
      this.busy = false;
      this.cancelling = false;
      this.abort = null;
      this.deps.onBusy(false);
      this.render();
    }
  }

  private paintProgress(): void {
    const text = this.dialog.querySelector<HTMLElement>('.le-progress-text');
    if (text) {
      text.textContent = this.cancelling
        ? tr('libraryExport.cancelling')
        : tr('libraryExport.exporting', { done: this.progress.done, total: this.progress.total });
    }
    const bar = this.dialog.querySelector<HTMLElement>('.le-bar');
    if (bar) {
      const total = this.progress.total;
      const done = this.progress.done;
      bar.setAttribute('aria-valuenow', String(done));
      bar.setAttribute('aria-valuemax', String(total));
      const fill = bar.querySelector<HTMLElement>('i');
      if (fill) fill.style.width = `${total > 0 ? Math.round((done / total) * 100) : 0}%`;
    }
  }

  private focusedControl(): { name: string | null; value: string | null; action: string | null } | null {
    const active = document.activeElement as HTMLElement | null;
    if (!active || !this.dialog.contains(active)) return null;
    return {
      name: active.getAttribute('name'),
      value: active.getAttribute('value'),
      action: active.getAttribute('data-lib-export'),
    };
  }

  private restoreFocus(previous: { name: string | null; value: string | null; action: string | null } | null): void {
    if (!this.dialog.open) return;
    let target: HTMLElement | null = null;
    if (previous?.name) {
      target = [...this.dialog.querySelectorAll<HTMLInputElement>('input[name]')].find(
        (el) => el.getAttribute('name') === previous.name && el.getAttribute('value') === previous.value,
      ) ?? null;
    } else if (previous?.action) {
      target = this.dialog.querySelector<HTMLElement>(`[data-lib-export="${previous.action}"]:not(:disabled)`);
      if (!target && previous.action === 'export') {
        target = this.dialog.querySelector<HTMLElement>('[data-lib-export="cancelExport"]:not(:disabled)');
      } else if (!target && previous.action === 'cancelExport') {
        target = this.dialog.querySelector<HTMLElement>('[data-lib-export="export"]:not(:disabled)');
      }
    }
    if (target instanceof HTMLButtonElement || target instanceof HTMLInputElement) {
      if (target.disabled) target = null;
    }
    if (target) target.focus({ preventScroll: true });
    if (!target || !this.dialog.contains(document.activeElement)) {
      focusDialog(
        this.dialog,
        this.busy
          ? '[data-lib-export="cancelExport"]:not(:disabled)'
          : '[data-lib-export="export"]:not(:disabled)',
      );
    }
  }

  private render(): void {
    const previous = this.focusedControl();
    const settings = this.deps.getSettings();
    const resultLines = this.result ? libraryExportResultLines(this.result) : [];
    const progressHtml = this.busy
      ? `<div class="le-progress">
          <p class="le-progress-text">${escapeHtml(
            this.cancelling
              ? tr('libraryExport.cancelling')
              : tr('libraryExport.exporting', { done: this.progress.done, total: this.progress.total }),
          )}</p>
          <div class="lq-bar le-bar" role="progressbar" aria-label="${escapeHtml(tr('libraryExport.progressLabel'))}" aria-valuemin="0" aria-valuemax="${this.progress.total}" aria-valuenow="${this.progress.done}">
            <i style="width:${this.progress.total > 0 ? Math.round((this.progress.done / this.progress.total) * 100) : 0}%"></i>
          </div>
        </div>`
      : '';
    const resultHtml = !this.busy && this.result
      ? `<div class="le-result" role="status">
          ${resultLines.map((line) => `<p>${escapeHtml(line)}</p>`).join('')}
          ${!this.result.cancelled && this.result.failed.length > 0
            ? `<div class="le-failures-wrap">
                <p>${escapeHtml(tn('libraryExport.failedTitle', this.result.failed.length))}</p>
                <ul class="le-failures">
                  ${this.result.failed.map((failure) => {
                    const title = this.deps.titleOf(failure.game_id) || failure.game_id;
                    return `<li><b>${escapeHtml(title)}</b><span>${escapeHtml(localizeError(failure.error))}</span></li>`;
                  }).join('')}
                </ul>
              </div>`
            : ''}
        </div>`
      : '';
    const errorHtml = !this.busy && this.error
      ? `<p class="modal-err" role="alert">${escapeHtml(this.error)}</p>`
      : '';
    this.dialog.setAttribute('aria-busy', this.busy ? 'true' : 'false');
    replaceHtml(this.dialog, `
      <header class="le-head">
        <h2 id="libExportTitle">${icons.download(18)} ${escapeHtml(tr('libraryExport.title'))}</h2>
        <button type="button" class="chip-btn" data-lib-export="close" ${this.busy ? 'disabled' : ''}>${escapeHtml(tr('exportPgn.close'))}</button>
      </header>
      <p class="muted le-desc">${escapeHtml(tn('libraryExport.selected', this.ids.length))} ${escapeHtml(tr('libraryExport.plainNote'))}</p>
      <div class="le-options">
        <fieldset ${this.busy ? 'disabled' : ''}>
          <legend>${escapeHtml(tr('exportPgn.gradesAndAnnotations'))}</legend>
          <label><input type="checkbox" name="includeGrades" ${this.includeGrades ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.includeGrades'))}</label>
          <div class="ep-class-presets">
            <button type="button" class="link" data-lib-export="keyClasses">${escapeHtml(tr('exportPgn.keyAndErrors'))}</button>
            <button type="button" class="link" data-lib-export="allClasses">${escapeHtml(tr('exportPgn.allClasses'))}</button>
          </div>
          <div class="ep-classes">
            ${MOVE_CLASSES.map((cls) => `<label><input type="checkbox" name="cls" value="${cls}" ${this.selectedClasses.has(cls) ? 'checked' : ''} ${!this.includeGrades ? 'disabled' : ''}> ${escapeHtml(classLabel(settings, cls))}</label>`).join('')}
          </div>
        </fieldset>
        <fieldset ${this.busy ? 'disabled' : ''}>
          <legend>${escapeHtml(tr('exportPgn.commentsAndVariations'))}</legend>
          <label><input type="checkbox" name="includeEvals" ${this.includeEvals ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.engineEvals'))}</label>
          <label><input type="checkbox" name="includeClocks" ${this.includeClocks ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.clocks'))}</label>
          <label><input type="checkbox" name="includeCoachNotes" ${this.includeCoachNotes ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.coachNotes'))}</label>
        </fieldset>
      </div>
      ${progressHtml}
      ${resultHtml}
      ${errorHtml}
      <footer class="le-actions">
        ${this.busy
          ? `<button type="button" class="chip-btn" data-lib-export="cancelExport" ${this.cancelling ? 'disabled' : ''}>${escapeHtml(tr('modal.cancel'))}</button>`
          : `<button type="button" class="chip-btn" data-primary data-lib-export="export">${escapeHtml(tr('libraryView.library.exportPGN'))}</button>`}
      </footer>`);
    this.restoreFocus(previous);
  }
}
