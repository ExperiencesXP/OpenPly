import { bindLabels, label } from '../i18n/labels';
import { t as tr } from '../i18n';
import type { AppSource, EditablePgn, PgnEditOutcome } from '../data/appTypes';
import { captureDialogOpener, restoreDialogOpener, trapDialogTab } from './dialogFocus';

/**
 * How long a download's blob URL stays valid. WebKit webviews (macOS, Linux) read the blob after
 * the click returns, so revoking it at once can fail the download; a minute is plenty.
 */
export const BLOB_URL_LIFETIME_MS = 60_000;

/** Save `pgn` through the webview's download, keeping the blob URL alive until it has been read. */
export function downloadPgnFile(pgn: string, filename: string, type = 'application/x-chess-pgn;charset=utf-8'): void {
  const blob = new Blob([pgn], { type });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), BLOB_URL_LIFETIME_MS);
}

export class PgnEditDialog {
  private readonly dialog = document.createElement('dialog');
  private readonly title: HTMLElement;
  private readonly text: HTMLTextAreaElement;
  private readonly status: HTMLElement;
  private readonly error: HTMLElement;
  private readonly download: HTMLButtonElement;
  private readonly original: HTMLButtonElement;
  private readonly cancel: HTMLButtonElement;
  private readonly save: HTMLButtonElement;
  private game: { id: string; data: EditablePgn | null } | null = null;
  private baseline = '';
  private saving = false;
  private opener: HTMLElement | null = null;

  constructor(
    private readonly source: Pick<AppSource, 'getEditablePgn' | 'saveGamePgn'>,
    private readonly onSaved: (id: string, analysisInvalidated: boolean) => void,
    onFocusLost: () => void,
  ) {
    this.dialog.className = 'lib-pgn-dialog';
    this.dialog.setAttribute('aria-labelledby', 'libPgnTitle');
    this.dialog.innerHTML = `
      <form>
        <h2 id="libPgnTitle"></h2>
        <p class="muted" id="libPgnHelp" ${label('libraryView.pgnEditDialog.changingMovesClocksTimeControlsOr')}></p>
        <textarea spellcheck="false" autocapitalize="off" autocomplete="off" ${label('libraryView.import.pgnText', 'aria-label')} aria-describedby="libPgnHelp"></textarea>
        <p class="muted" role="status" hidden></p>
        <p class="modal-err" role="alert" hidden></p>
        <footer>
          <button type="button" class="chip-btn" data-pgn="original" hidden ${label('libraryView.pgnEditDialog.downloadOriginal')}></button>
          <button type="button" class="chip-btn" data-pgn="download" disabled ${label('libraryView.pgnEditDialog.downloadPGN')}></button>
          <button type="button" class="chip-btn" data-pgn="close" ${label('settings.close')}></button>
          <button type="submit" class="btn-primary" ${label('libraryView.pgnEditDialog.savePGN')}></button>
        </footer>
      </form>`;
    bindLabels(this.dialog);
    this.title = this.dialog.querySelector('#libPgnTitle')!;
    this.text = this.dialog.querySelector('textarea')!;
    this.status = this.dialog.querySelector('[role="status"]')!;
    this.error = this.dialog.querySelector('[role="alert"]')!;
    this.download = this.dialog.querySelector('[data-pgn="download"]')!;
    this.original = this.dialog.querySelector('[data-pgn="original"]')!;
    this.cancel = this.dialog.querySelector('[data-pgn="close"]')!;
    this.save = this.dialog.querySelector('[type="submit"]')!;
    document.body.append(this.dialog);

    this.dialog.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.savePgn();
    });
    this.dialog.addEventListener('keydown', (event) => {
      if (this.dialog.open) trapDialogTab(this.dialog, event);
    });
    this.dialog.addEventListener('cancel', (event) => {
      if (this.saving) event.preventDefault();
    });
    this.dialog.addEventListener('close', () => {
      if (this.dialog.open) return;
      this.game = null;
      const opener = this.opener;
      this.opener = null;
      restoreDialogOpener(opener);
      if (document.activeElement === document.body) onFocusLost();
    });
    this.text.addEventListener('input', () => this.renderControls());
    this.download.addEventListener('click', () => this.downloadPgn(false));
    this.original.addEventListener('click', () => this.downloadPgn(true));
    this.cancel.addEventListener('click', () => this.close());
  }

  async open(id: string, title: string): Promise<void> {
    if (this.dialog.open) return;
    this.opener = captureDialogOpener();
    const game: { id: string; data: EditablePgn | null } = { id, data: null };
    this.game = game;
    this.title.textContent = tr('libraryView.pgnEditDialog.editPGN', { value: title });
    this.text.value = '';
    this.show(this.status, tr('libraryView.pgnEditDialog.loadingPGN'));
    this.show(this.error, '');
    this.renderControls();
    this.dialog.showModal();
    try {
      const data = await this.source.getEditablePgn(id);
      if (this.game !== game || !this.dialog.open) return;
      game.data = data;
      this.text.value = data.pgn;
      this.baseline = this.text.value;
      this.show(this.status, '');
      this.renderControls();
      this.text.focus();
    } catch (error) {
      if (this.game !== game || !this.dialog.open) return;
      this.show(this.status, '');
      this.show(this.error, error instanceof Error ? error.message : String(error));
    }
  }

  close(): void {
    if (!this.saving && this.dialog.open) this.dialog.close();
  }

  private renderControls(): void {
    const data = this.game?.data;
    this.text.readOnly = this.saving || !data;
    this.download.disabled = !data || this.saving || this.text.value !== this.baseline;
    this.original.hidden = !data?.original_pgn;
    this.cancel.disabled = this.saving;
    this.save.disabled = this.saving || !data || !this.text.value.trim() || this.text.value === this.baseline;
  }

  private show(element: HTMLElement, message: string): void {
    element.textContent = message;
    element.hidden = !message;
  }

  private async savePgn(): Promise<void> {
    const game = this.game;
    if (!game?.data || this.save.disabled) return;
    const expected = game.data.pgn;
    const pgn = this.text.value;
    this.saving = true;
    this.renderControls();
    this.show(this.error, '');
    this.show(this.status, tr('libraryView.pgnEditDialog.savingPGN'));
    try {
      const outcome = await this.source.saveGamePgn(game.id, expected, pgn);
      game.data = { pgn, original_pgn: outcome.original_pgn };
      this.text.value = game.data.pgn;
      this.baseline = this.text.value;
      this.show(this.status, savedMessage(outcome));
      this.onSaved(game.id, outcome.analysis_invalidated);
    } catch (error) {
      this.show(this.status, '');
      this.show(this.error, error instanceof Error ? error.message : String(error));
    } finally {
      this.saving = false;
      this.renderControls();
    }
  }

  private downloadPgn(original: boolean): void {
    const game = this.game;
    if (!game?.data) return;
    const pgn = original ? game.data.original_pgn : game.data.pgn;
    if (!pgn) return;
    const basename = game.id.replace(/[^a-z0-9_-]+/gi, '_');
    downloadPgnFile(pgn, `${basename}${original ? '-original' : ''}.pgn`);
  }
}

/** The status line after a save: what happened to the game's review. */
export function savedMessage(outcome: PgnEditOutcome): string {
  if (outcome.analysis_regraded) return tr('libraryView.pgnEditDialog.pgnSavedTheReviewWasRegraded');
  if (!outcome.analysis_invalidated) return tr('libraryView.pgnEditDialog.pgnSaved');
  const kept = Math.floor((outcome.preserved_plies ?? 0) / 2);
  return kept > 0
    ? kept === 1 ? tr('libraryView.pgnEditDialog.keptFirst') : tr('libraryView.pgnEditDialog.keptMoves', { count: kept })
    : tr('libraryView.pgnEditDialog.pgnSavedAnalyseTheGameAgain');
}
