import { localizeError } from '../i18n/errors';
import { bindLabels, label } from '../i18n/labels';
import { t as tr } from '../i18n';
import type { AppSource } from '../data/appTypes';
import type { GameResult, OwnerSide } from '../data/types';
import type { AnalysisTree } from '../logic/analysisTree';
import {
  buildAnalysisGamePgn,
  defaultUserSide,
  detectBoardResult,
  parseOptionalRating,
  todayDateInput,
} from '../logic/analysisGame';
import { captureDialogOpener, restoreDialogOpener, trapDialogTab } from './dialogFocus';

export interface SaveGameOpenOptions {
  tree: AnalysisTree;
  localOnly: boolean;
  provenance: Promise<boolean>;
  ownNames: ReadonlySet<string>;
}

/**
 * Dialog for saving moves entered by hand on the Analysis board into the Library through the
 * existing `importPgn` path. Reuses `.lib-pgn-dialog.lib-organization-dialog` and `dialogFocus`.
 */
export class SaveGameDialog {
  private readonly dialog = document.createElement('dialog');
  private readonly form: HTMLFormElement;
  private readonly whiteInput: HTMLInputElement;
  private readonly blackInput: HTMLInputElement;
  private readonly resultSelect: HTMLSelectElement;
  private readonly dateInput: HTMLInputElement;
  private readonly userSideSelect: HTMLSelectElement;
  private readonly optionalDetails: HTMLDetailsElement;
  private readonly whiteEloInput: HTMLInputElement;
  private readonly blackEloInput: HTMLInputElement;
  private readonly eventInput: HTMLInputElement;
  private readonly timeControlInput: HTMLInputElement;
  private readonly localOnlyNote: HTMLElement;
  private readonly status: HTMLElement;
  private readonly error: HTMLElement;
  private readonly saveButton: HTMLButtonElement;
  private readonly openButton: HTMLButtonElement;
  private readonly closeButton: HTMLButtonElement;
  private current: SaveGameOpenOptions | null = null;
  private savedGameId: string | null = null;
  private saving = false;
  private userSideTouched = false;
  private opener: HTMLElement | null = null;

  constructor(
    private readonly source: Pick<AppSource, 'importPgn' | 'setGameOwnerOverride'>,
    private readonly callbacks: {
      onGamesChanged(): void;
      onOpenGame(gameId: string): void;
      onFocusLost(): void;
    },
  ) {
    this.dialog.className = 'lib-pgn-dialog lib-organization-dialog an-save-dialog';
    this.dialog.setAttribute('aria-labelledby', 'anSaveGameTitle');
    // `novalidate`: ratings are checked below so "0" and other bad values show the inline message
    // instead of the browser silently blocking submit with its own bubble.
    this.dialog.innerHTML = `
      <form novalidate>
        <h2 id="anSaveGameTitle" ${label('boardView.analysis.saveGame.title')}></h2>
        <div class="an-save-grid">
          <div class="an-save-field">
            <label for="sgWhite" ${label('summary.white')}></label>
            <input id="sgWhite" type="text" autocomplete="off" ${label('summary.white', 'placeholder')} />
          </div>
          <div class="an-save-field">
            <label for="sgBlack" ${label('summary.black')}></label>
            <input id="sgBlack" type="text" autocomplete="off" ${label('summary.black', 'placeholder')} />
          </div>
          <div class="an-save-field">
            <label for="sgResult" ${label('boardView.analysis.result')}></label>
            <select id="sgResult">
              <option value="*" ${label('boardView.analysis.saveGame.ongoing')}></option>
              <option value="1-0" ${label('boardView.analysis.saveGame.whiteWins')}></option>
              <option value="0-1" ${label('boardView.analysis.saveGame.blackWins')}></option>
              <option value="1/2-1/2" ${label('boardView.analysis.saveGame.drawResult')}></option>
            </select>
          </div>
          <div class="an-save-field">
            <label for="sgDate" ${label('boardView.analysis.saveGame.date')}></label>
            <input id="sgDate" type="date" />
          </div>
          <div class="an-save-field an-save-wide">
            <label for="sgUserSide" ${label('boardView.analysis.saveGame.yourSide')}></label>
            <select id="sgUserSide">
              <option value="neither" ${label('boardView.analysis.saveGame.neither')}></option>
              <option value="white" ${label('summary.white')}></option>
              <option value="black" ${label('summary.black')}></option>
              <option value="both" ${label('settings.both')}></option>
            </select>
          </div>
        </div>
        <details class="an-save-optional">
          <summary ${label('boardView.analysis.saveGame.optional')}></summary>
          <div class="an-save-grid">
            <div class="an-save-field">
              <label for="sgWhiteElo" ${label('boardView.analysis.saveGame.whiteRating')}></label>
              <input id="sgWhiteElo" type="number" min="1" max="9999" step="1" inputmode="numeric" aria-describedby="sgError" />
            </div>
            <div class="an-save-field">
              <label for="sgBlackElo" ${label('boardView.analysis.saveGame.blackRating')}></label>
              <input id="sgBlackElo" type="number" min="1" max="9999" step="1" inputmode="numeric" aria-describedby="sgError" />
            </div>
            <div class="an-save-field an-save-wide">
              <label for="sgEvent" ${label('boardView.analysis.saveGame.event')}></label>
              <input id="sgEvent" type="text" autocomplete="off" ${label('boardView.analysis.saveGame.eventPlaceholder', 'placeholder')} />
            </div>
            <div class="an-save-field an-save-wide">
              <label for="sgTimeControl" ${label('insights.timeControl')}></label>
              <input id="sgTimeControl" type="text" autocomplete="off" ${label('boardView.analysis.saveGame.timeControlPlaceholder', 'placeholder')} />
            </div>
          </div>
        </details>
        <p class="an-muted" ${label('boardView.analysis.saveGame.note')}></p>
        <p class="an-muted" data-local-only hidden ${label('boardView.analysis.saveGame.localOnlyNote')}></p>
        <p class="an-muted" role="status" hidden></p>
        <p class="modal-err" id="sgError" role="alert" hidden></p>
        <footer>
          <button type="button" class="chip-btn" data-sg="close" ${label('modal.cancel')}></button>
          <button type="button" class="btn-primary" data-sg="open" hidden ${label('engine.openGame')}></button>
          <button type="submit" class="btn-primary" data-sg="save" ${label('settings.saveToLibrary')}></button>
        </footer>
      </form>`;
    bindLabels(this.dialog);
    this.form = this.dialog.querySelector('form')!;
    this.whiteInput = this.dialog.querySelector('#sgWhite')!;
    this.blackInput = this.dialog.querySelector('#sgBlack')!;
    this.resultSelect = this.dialog.querySelector('#sgResult')!;
    this.dateInput = this.dialog.querySelector('#sgDate')!;
    this.userSideSelect = this.dialog.querySelector('#sgUserSide')!;
    this.optionalDetails = this.dialog.querySelector('.an-save-optional')!;
    this.whiteEloInput = this.dialog.querySelector('#sgWhiteElo')!;
    this.blackEloInput = this.dialog.querySelector('#sgBlackElo')!;
    this.eventInput = this.dialog.querySelector('#sgEvent')!;
    this.timeControlInput = this.dialog.querySelector('#sgTimeControl')!;
    this.localOnlyNote = this.dialog.querySelector('[data-local-only]')!;
    this.status = this.dialog.querySelector('[role="status"]')!;
    this.error = this.dialog.querySelector('[role="alert"]')!;
    this.saveButton = this.dialog.querySelector('[data-sg="save"]')!;
    this.openButton = this.dialog.querySelector('[data-sg="open"]')!;
    this.closeButton = this.dialog.querySelector('[data-sg="close"]')!;
    document.body.append(this.dialog);

    const syncUserSide = () => {
      if (!this.userSideTouched && this.current) {
        this.userSideSelect.value = defaultUserSide(this.whiteInput.value, this.blackInput.value, this.current.ownNames);
      }
    };
    this.whiteInput.addEventListener('input', syncUserSide);
    this.blackInput.addEventListener('input', syncUserSide);
    this.userSideSelect.addEventListener('change', () => { this.userSideTouched = true; });
    this.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.save();
    });
    this.closeButton.addEventListener('click', () => this.close());
    this.openButton.addEventListener('click', () => {
      const id = this.savedGameId;
      if (!id) return;
      this.close();
      this.callbacks.onOpenGame(id);
    });
    this.dialog.addEventListener('click', (event) => {
      if (event.target !== this.dialog || this.saving) return;
      const rect = this.dialog.getBoundingClientRect();
      const outside = event.clientX < rect.left || event.clientX > rect.right ||
        event.clientY < rect.top || event.clientY > rect.bottom;
      if (outside) this.close();
    });
    this.dialog.addEventListener('keydown', (event) => {
      if (this.dialog.open) trapDialogTab(this.dialog, event);
    });
    this.dialog.addEventListener('cancel', (event) => {
      if (this.saving) event.preventDefault();
    });
    this.dialog.addEventListener('close', () => {
      if (this.dialog.open) return;
      this.current = null;
      this.savedGameId = null;
      const opener = this.opener;
      this.opener = null;
      restoreDialogOpener(opener);
      if (document.activeElement === document.body) this.callbacks.onFocusLost();
    });
  }

  open(options: SaveGameOpenOptions): void {
    if (this.dialog.open) return;
    this.opener = captureDialogOpener();
    this.current = options;
    this.savedGameId = null;
    this.saving = false;
    this.userSideTouched = false;

    this.whiteInput.value = '';
    this.blackInput.value = '';
    this.resultSelect.value = detectBoardResult(options.tree);
    this.dateInput.value = todayDateInput();
    this.userSideSelect.value = 'neither';
    this.optionalDetails.open = false;
    this.whiteEloInput.value = '';
    this.blackEloInput.value = '';
    this.eventInput.value = '';
    this.timeControlInput.value = '';
    this.localOnlyNote.hidden = !options.localOnly;
    if (!options.localOnly) {
      void options.provenance.then(
        (local) => {
          if (this.current === options && local) this.localOnlyNote.hidden = false;
        },
        // Unreadable provenance counts as local-only, as everywhere else.
        () => {
          if (this.current === options) this.localOnlyNote.hidden = false;
        },
      );
    }
    this.whiteEloInput.removeAttribute('aria-invalid');
    this.blackEloInput.removeAttribute('aria-invalid');

    const empty = options.tree.root.children.length === 0;
    this.show(this.status, '');
    this.show(this.error, empty ? tr('boardView.analysis.saveGame.noMoves') : '');
    this.saveButton.hidden = false;
    this.saveButton.disabled = empty;
    this.openButton.hidden = true;
    this.closeButton.textContent = tr('modal.cancel');
    this.setFieldsDisabled(empty);

    this.dialog.showModal();
    if (empty) this.closeButton.focus();
    else this.whiteInput.focus();
  }

  close(): void {
    if (!this.saving && this.dialog.open) this.dialog.close();
  }

  private setFieldsDisabled(disabled: boolean): void {
    for (const el of this.form.querySelectorAll<HTMLInputElement | HTMLSelectElement>('input, select')) {
      el.disabled = disabled;
    }
  }

  private show(element: HTMLElement, message: string): void {
    element.textContent = message;
    element.hidden = !message;
  }

  private async save(): Promise<void> {
    const current = this.current;
    if (!current || this.saving || this.savedGameId) return;
    if (!current.tree.root.children.length) {
      this.show(this.error, tr('boardView.analysis.saveGame.noMoves'));
      return;
    }
    this.whiteEloInput.removeAttribute('aria-invalid');
    this.blackEloInput.removeAttribute('aria-invalid');
    const whiteElo = parseOptionalRating(this.whiteEloInput.value);
    const blackElo = parseOptionalRating(this.blackEloInput.value);
    if (whiteElo === 'invalid' || blackElo === 'invalid') {
      this.optionalDetails.open = true;
      this.show(this.error, tr('boardView.analysis.saveGame.invalidRating'));
      if (whiteElo === 'invalid') this.whiteEloInput.setAttribute('aria-invalid', 'true');
      else this.whiteEloInput.removeAttribute('aria-invalid');
      if (blackElo === 'invalid') this.blackEloInput.setAttribute('aria-invalid', 'true');
      else this.blackEloInput.removeAttribute('aria-invalid');
      (whiteElo === 'invalid' ? this.whiteEloInput : this.blackEloInput).focus();
      return;
    }

    this.saving = true;
    this.setFieldsDisabled(true);
    this.saveButton.disabled = true;
    this.closeButton.disabled = true;
    this.show(this.error, '');
    this.show(this.status, tr('boardView.analysis.savingToYourLibrary'));

    try {
      // Wait for provenance so a screenshot-derived board stays local-only when saved.
      const local = current.localOnly || await current.provenance.catch(() => true);
      if (this.current !== current) return;
      const userSide = this.userSideSelect.value as OwnerSide;
      const pgn = buildAnalysisGamePgn(current.tree, {
        white: this.whiteInput.value.trim() || tr('summary.white'),
        black: this.blackInput.value.trim() || tr('summary.black'),
        result: this.resultSelect.value as GameResult,
        date: this.dateInput.value,
        whiteElo,
        blackElo,
        event: this.eventInput.value.trim() || tr('boardView.analysis.saveGame.eventPlaceholder'),
        timeControl: this.timeControlInput.value,
      }, local);
      const outcome = await this.source.importPgn(pgn);
      if (this.current !== current) return;
      if (outcome.inserted > 0) {
        let ownerError: unknown = null;
        if (outcome.game_id && this.source.setGameOwnerOverride) {
          try {
            await this.source.setGameOwnerOverride(outcome.game_id, userSide);
          } catch (err) {
            ownerError = err;
          }
        }
        this.callbacks.onGamesChanged();
        this.savedGameId = outcome.game_id ?? null;
        this.show(this.status, tr('boardView.analysis.savedToYourLibrary'));
        if (ownerError) this.show(this.error, localizeError(ownerError));
      } else if (outcome.duplicates + outcome.updated > 0) {
        this.callbacks.onGamesChanged();
        this.savedGameId = outcome.game_id ?? null;
        this.show(this.status, tr('boardView.analysis.alreadyInYourLibrary'));
      } else {
        throw new Error(outcome.errors[0] ?? tr('libraryView.import.noGamesWereImported'));
      }
      this.saveButton.hidden = true;
      this.closeButton.textContent = tr('settings.close');
      if (this.savedGameId) {
        this.openButton.hidden = false;
        this.openButton.focus();
      } else {
        this.closeButton.focus();
      }
    } catch (error) {
      if (this.current !== current) return;
      this.show(this.status, '');
      this.show(this.error, localizeError(error));
      this.setFieldsDisabled(false);
      this.saveButton.disabled = false;
    } finally {
      this.saving = false;
      this.closeButton.disabled = false;
    }
  }
}
