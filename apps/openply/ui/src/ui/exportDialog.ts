import type { AnnotatedPgnExport, AppSource, ExportPgnOptions } from '../data/appTypes';
import { readReviewBookmarks, reviewBookmarksReady, type ReviewBookmark } from '../data/reviewBookmarks';
import { MOVE_CLASSES, type MoveClass, type ReviewBundle } from '../data/types';
import { bookmarksToExportPayload, branchFromBundleBestLine, markPgnLocalOnly, renderAnnotatedPgn } from '../logic/pgnExport';
import { onLocaleChange, t as tr, tn } from '../i18n';
import { localizeError } from '../i18n/errors';
import { captureDialogOpener, focusDialog, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { classLabel } from './format';
import { escapeHtml, icons } from './icons';
import { downloadPgnFile } from './pgnEditDialog';

export class ExportPgnDialog {
  private bundle: ReviewBundle | null = null;
  private bookmarks: ReviewBookmark[] = [];
  private includeGrades = true;
  private selectedClasses = new Set<MoveClass>(['brilliant', 'great', 'inaccuracy', 'mistake', 'miss', 'blunder']);
  private includeEvals = true;
  private includeClocks = true;
  private includeCoachNotes = false;
  private includePositionNotes = true;
  private includeBranchNotes = true;
  private includeBestLines = false;
  private selectedBranches = new Set<string>();
  private lastExport: AnnotatedPgnExport | null = null;
  private status = '';
  private opener: HTMLElement | null = null;

  constructor(
    readonly dialog: HTMLDialogElement,
    private readonly source: AppSource,
    private readonly onClose: () => void,
    private readonly onToast: (msg: string) => void,
  ) {
    onLocaleChange(() => {
      if (this.dialog.open) this.render();
    });
    dialog.addEventListener('keydown', (e) => {
      if (dialog.open) trapDialogTab(dialog, e);
    });
    dialog.addEventListener('close', () => {
      const opener = this.opener;
      this.opener = null;
      this.onClose();
      restoreDialogOpener(opener);
    });
    dialog.addEventListener('click', (e) => {
      const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button');
      if (!btn) return;
      const act = btn.dataset['exportAction'];
      if (act === 'close') {
        dialog.close();
      } else if (act === 'copy') {
        void this.copyPgn();
      } else if (act === 'download') {
        this.downloadPgn();
      } else if (act === 'reimport') {
        void this.testReimport();
      } else if (act === 'allClasses') {
        this.selectedClasses = new Set(MOVE_CLASSES);
        void this.refreshPreview();
      } else if (act === 'keyClasses') {
        this.selectedClasses = new Set(['brilliant', 'great', 'inaccuracy', 'mistake', 'miss', 'blunder']);
        void this.refreshPreview();
      }
    });
    dialog.addEventListener('change', (e) => {
      const input = e.target as HTMLInputElement;
      const name = input.name;
      if (name === 'includeGrades') this.includeGrades = input.checked;
      else if (name === 'includeEvals') this.includeEvals = input.checked;
      else if (name === 'includeClocks') this.includeClocks = input.checked;
      else if (name === 'includeCoachNotes') this.includeCoachNotes = input.checked;
      else if (name === 'includePositionNotes') this.includePositionNotes = input.checked;
      else if (name === 'includeBranchNotes') this.includeBranchNotes = input.checked;
      else if (name === 'includeBestLines') this.includeBestLines = input.checked;
      else if (name === 'cls') {
        const cls = input.value as MoveClass;
        if (input.checked) this.selectedClasses.add(cls);
        else this.selectedClasses.delete(cls);
      } else if (name === 'branch') {
        if (input.checked) this.selectedBranches.add(input.value);
        else this.selectedBranches.delete(input.value);
      }
      void this.refreshPreview();
    });
  }

  private opening = false;

  open(bundle: ReviewBundle): void {
    if (this.opening) return;
    this.opener = captureDialogOpener();
    this.opening = true;
    void reviewBookmarksReady().then(() => {
      this.opening = false;
      this.show(bundle);
    });
  }

  private show(bundle: ReviewBundle): void {
    this.bundle = bundle;
    this.status = '';
    try {
      this.bookmarks = readReviewBookmarks().filter((bm) => bm.gameId === bundle.game.id);
    } catch {
      this.bookmarks = [];
    }
    this.selectedBranches = new Set(
      this.bookmarks.flatMap((bm) => (bm.branches ?? []).map((b) => b.id)),
    );
    this.render();
    if (!this.dialog.open) this.dialog.showModal();
    focusDialog(this.dialog);
    void this.refreshPreview();
  }

  private buildOptions(): ExportPgnOptions | null {
    if (!this.bundle) return null;
    const { variations, notes } = bookmarksToExportPayload(
      this.bookmarks,
      this.bundle.game.id,
      this.selectedBranches,
      this.includePositionNotes,
      this.includeBranchNotes,
    );
    if (this.includeBestLines) {
      for (const p of this.bundle.analysis.plies) {
        if (p.class === 'inaccuracy' || p.class === 'mistake' || p.class === 'miss' || p.class === 'blunder') {
          const v = branchFromBundleBestLine(this.bundle, p.ply);
          if (v) variations.push(v);
        }
      }
    }
    return {
      game_id: this.bundle.game.id,
      include_grades: this.includeGrades,
      selected_classes: [...this.selectedClasses],
      include_evals: this.includeEvals,
      include_clocks: this.includeClocks,
      include_coach_notes: this.includeCoachNotes,
      variations,
      notes,
    };
  }

  private async refreshPreview(): Promise<void> {
    const bundle = this.bundle;
    const opts = this.buildOptions();
    if (!bundle || !opts) return;
    try {
      this.lastExport = this.source.exportAnnotatedPgn
        ? await this.source.exportAnnotatedPgn(opts)
        : renderAnnotatedPgn(bundle, opts);
    } catch {
      const exported = renderAnnotatedPgn(bundle, opts);
      // Unreadable provenance counts as local-only, as everywhere else.
      const local = await Promise.resolve(this.source.gameIsLocalOnly?.(bundle.game.id) ?? false).catch(() => true);
      this.lastExport = local ? { ...exported, pgn: markPgnLocalOnly(exported.pgn) } : exported;
    }
    this.render();
  }

  private async copyPgn(): Promise<void> {
    if (!this.lastExport) return;
    try {
      await navigator.clipboard?.writeText(this.lastExport.pgn);
      this.status = tr('exportPgn.copied');
      this.onToast(tr('exportPgn.copiedToast'));
    } catch {
      this.status = tr('exportPgn.copyFailed');
    }
    this.render();
  }

  private downloadPgn(): void {
    if (!this.lastExport || !this.bundle) return;
    downloadPgnFile(this.lastExport.pgn, `${this.bundle.game.id.replace(/[^a-z0-9_-]+/gi, '_')}-annotated.pgn`);
    this.status = tr('exportPgn.downloaded');
    this.render();
  }

  private async testReimport(): Promise<void> {
    if (!this.lastExport) return;
    try {
      const outcome = await this.source.importPgn(this.lastExport.pgn);
      this.status = outcome.errors.length === 0
        ? tr('exportPgn.reimportVerified', { parsed: outcome.parsed, duplicates: outcome.duplicates, inserted: outcome.inserted })
        : tr('exportPgn.reimportErrors', { errors: outcome.errors.join('; ') });
    } catch (e) {
      this.status = localizeError(e);
    }
    this.render();
  }

  private render(): void {
    const bundle = this.bundle;
    if (!bundle) return;
    const active = document.activeElement instanceof HTMLElement && this.dialog.contains(document.activeElement)
      ? document.activeElement
      : null;
    const keep = active?.dataset['exportAction']
      ? `[data-export-action="${active.dataset['exportAction']}"]`
      : active instanceof HTMLInputElement && active.name
        ? active.value && active.name !== 'includeGrades' && active.name !== 'includeEvals' && active.name !== 'includeClocks' && active.name !== 'includeCoachNotes' && active.name !== 'includePositionNotes' && active.name !== 'includeBranchNotes' && active.name !== 'includeBestLines'
          ? `input[name="${active.name}"][value="${CSS.escape(active.value)}"]`
          : `input[name="${active.name}"]`
        : undefined;
    const branches = this.bookmarks.flatMap((bm) =>
      (bm.branches ?? []).map((b) => ({ ply: bm.ply, branch: b })),
    );
    const exp = this.lastExport;
    const verifyHtml = exp
      ? `<span class="ep-verify ${exp.verified ? 'is-ok' : 'is-warn'}">${exp.verified ? icons.check(14) : icons.warn(14)} ${exp.verified ? escapeHtml(tn('exportPgn.verifiedReimportable', exp.reimported_plies)) : escapeHtml(exp.warning ?? tr('exportPgn.reimportFailed'))}</span>`
      : '';

    this.dialog.innerHTML = `
      <header class="ep-head">
        <h2 id="exportPgnTitle">${icons.download(18)} ${escapeHtml(tr('exportPgn.title'))}</h2>
        <button class="chip-btn" data-export-action="close">${escapeHtml(tr('exportPgn.close'))}</button>
      </header>
      <div class="ep-grid">
        <div class="ep-options">
          <fieldset>
            <legend>${escapeHtml(tr('exportPgn.gradesAndAnnotations'))}</legend>
            <label><input type="checkbox" name="includeGrades" ${this.includeGrades ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.includeGrades'))}</label>
            <div class="ep-class-presets">
              <button type="button" class="link" data-export-action="keyClasses">${escapeHtml(tr('exportPgn.keyAndErrors'))}</button>
              <button type="button" class="link" data-export-action="allClasses">${escapeHtml(tr('exportPgn.allClasses'))}</button>
            </div>
            <div class="ep-classes">
              ${MOVE_CLASSES.map((cls) => `<label><input type="checkbox" name="cls" value="${cls}" ${this.selectedClasses.has(cls) ? 'checked' : ''} ${!this.includeGrades ? 'disabled' : ''}> ${escapeHtml(classLabel(bundle.game ? { class_labels: {} } as never : { class_labels: {} } as never, cls))}</label>`).join('')}
            </div>
          </fieldset>
          <fieldset>
            <legend>${escapeHtml(tr('exportPgn.commentsAndVariations'))}</legend>
            <label><input type="checkbox" name="includeEvals" ${this.includeEvals ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.engineEvals'))}</label>
            <label><input type="checkbox" name="includeClocks" ${this.includeClocks ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.clocks'))}</label>
            <label><input type="checkbox" name="includeCoachNotes" ${this.includeCoachNotes ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.coachNotes'))}</label>
            <label><input type="checkbox" name="includePositionNotes" ${this.includePositionNotes ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.savedPositionNotes'))}</label>
            <label><input type="checkbox" name="includeBranchNotes" ${this.includeBranchNotes ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.perMoveNotes'))}</label>
            <label><input type="checkbox" name="includeBestLines" ${this.includeBestLines ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.engineBestLines'))}</label>
          </fieldset>
          ${branches.length > 0 ? `<fieldset>
            <legend>${escapeHtml(tr('exportPgn.savedBranches', { count: branches.length }))}</legend>
            ${branches.map(({ ply, branch }) => `<label><input type="checkbox" name="branch" value="${escapeHtml(branch.id)}" ${this.selectedBranches.has(branch.id) ? 'checked' : ''}> ${escapeHtml(tr('exportPgn.plyBranch', { ply, name: branch.name }))}</label>`).join('')}
          </fieldset>` : ''}
        </div>
        <div class="ep-preview">
          <div class="ep-verify-row">${verifyHtml}</div>
          <textarea readonly aria-label="${escapeHtml(tr('exportPgn.previewLabel'))}">${escapeHtml(exp?.pgn ?? tr('exportPgn.generating'))}</textarea>
          <p class="ep-status" role="status">${escapeHtml(this.status)}</p>
          <footer class="ep-actions">
            <button class="chip-btn" data-primary data-export-action="copy">${escapeHtml(tr('exportPgn.copyPgn'))}</button>
            <button class="chip-btn" data-export-action="download">${escapeHtml(tr('exportPgn.downloadPgn'))}</button>
            <button class="chip-btn" data-export-action="reimport">${escapeHtml(tr('exportPgn.verifyImporter'))}</button>
          </footer>
        </div>
      </div>`;
    if (this.dialog.open) focusDialog(this.dialog, keep);
  }
}
