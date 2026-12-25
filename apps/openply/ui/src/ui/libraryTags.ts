import { bindLabels, label } from '../i18n/labels';
import { t as tr } from '../i18n';
import type { AppSource } from '../data/appTypes';
import { formatLibraryCount, libraryTagKey } from '../logic/library';
import { captureDialogOpener, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { escapeHtml, icons } from './icons';

type Selection = { ids: readonly string[]; single: boolean; tags: string[] };

export class LibraryTagsDialog {
  private readonly dialog = document.createElement('dialog');
  private readonly controls: HTMLFieldSetElement;
  private readonly input: HTMLInputElement;
  private readonly current: HTMLElement;
  private readonly status: HTMLElement;
  private readonly error: HTMLElement;
  private readonly closeButton: HTMLButtonElement;
  private selection: Selection | null = null;
  private saving = false;
  private opener: HTMLElement | null = null;

  constructor(
    private readonly source: AppSource,
    private readonly onChanged: () => void,
    onFocusLost: () => void,
  ) {
    this.dialog.className = 'lib-pgn-dialog lib-organization-dialog';
    this.dialog.setAttribute('aria-labelledby', 'libraryTagsTitle');
    this.dialog.innerHTML = `
      <form>
        <h2 id="libraryTagsTitle"></h2>
        <div class="lib-tag-list" ${label('libraryView.libraryTags.currentTags', 'aria-label')}></div>
        <fieldset>
          <label for="libraryTagName" ${label('libraryView.libraryTags.tagName')}></label>
          <input id="libraryTagName" list="libraryTagOptions" type="text" autocomplete="off" required />
          <datalist id="libraryTagOptions"></datalist>
          <button type="submit" class="chip-btn" value="add" ${label('libraryView.libraryTags.addTag')}></button>
          <button type="submit" class="chip-btn" value="remove" ${label('libraryView.libraryTags.removeTag')}></button>
        </fieldset>
        <p class="muted" role="status" hidden></p>
        <p class="modal-err" role="alert" hidden></p>
        <footer><button type="button" class="chip-btn" data-close ${label('coach.done')}></button></footer>
      </form>`;
    bindLabels(this.dialog);
    this.controls = this.dialog.querySelector('fieldset')!;
    this.input = this.dialog.querySelector('#libraryTagName')!;
    this.current = this.dialog.querySelector('.lib-tag-list')!;
    this.status = this.dialog.querySelector('[role="status"]')!;
    this.error = this.dialog.querySelector('[role="alert"]')!;
    this.closeButton = this.dialog.querySelector('[data-close]')!;
    document.body.append(this.dialog);

    this.dialog.addEventListener('submit', (event) => {
      event.preventDefault();
      const action = (event.submitter as HTMLButtonElement | null)?.value;
      void this.changeTag(this.input.value, action !== 'remove');
    });
    this.current.addEventListener('click', (event) => {
      const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-remove-tag]');
      if (button) void this.changeTag(button.dataset['removeTag'] ?? '', false);
    });
    this.closeButton.addEventListener('click', () => this.close());
    this.dialog.addEventListener('keydown', (event) => {
      if (this.dialog.open) trapDialogTab(this.dialog, event);
    });
    this.dialog.addEventListener('cancel', (event) => {
      if (this.saving) event.preventDefault();
    });
    this.dialog.addEventListener('close', () => {
      if (this.dialog.open) return;
      this.selection = null;
      const opener = this.opener;
      this.opener = null;
      restoreDialogOpener(opener);
      if (document.activeElement === document.body) onFocusLost();
    });
  }

  async open(ids: readonly string[], title: string | null, tags: readonly string[]): Promise<void> {
    if (this.dialog.open || ids.length === 0) return;
    this.opener = captureDialogOpener();
    const selection: Selection = { ids, single: title != null, tags: [] };
    this.selection = selection;
    this.dialog.querySelector('h2')!.textContent = title == null
      ? tr('libraryView.libraryTags.tag', { value: formatLibraryCount(ids.length) })
      : tr('libraryView.libraryTags.tags', { value: title });
    this.controls.querySelector<HTMLButtonElement>('[value="remove"]')!.hidden = selection.single;
    const options = this.dialog.querySelector('datalist')!;
    options.replaceChildren(...tags.map((tag) => {
      const option = document.createElement('option');
      option.value = tag;
      return option;
    }));
    this.input.value = '';
    this.show(this.error, '');
    this.show(this.status, selection.single ? tr('libraryView.libraryTags.loadingTags') : '');
    this.controls.disabled = selection.single;
    this.current.replaceChildren();
    this.dialog.showModal();
    if (!selection.single) return;
    try {
      const game = await this.source.getGame(ids[0]!);
      if (this.selection !== selection || !this.dialog.open) return;
      selection.tags = (game.tags ?? []).filter((tag) => libraryTagKey(tag) !== 'practice');
      this.controls.disabled = false;
      this.show(this.status, '');
      this.renderTags(selection);
      this.input.focus();
    } catch (error) {
      if (this.selection !== selection || !this.dialog.open) return;
      this.show(this.status, '');
      this.show(this.error, error instanceof Error ? error.message : String(error));
    }
  }

  close(): void {
    if (this.dialog.open && !this.saving) this.dialog.close();
  }

  private renderTags(selection: Selection): void {
    this.current.innerHTML = selection.tags.length === 0
      ? `<span class="muted">${tr('libraryView.libraryTags.noTags')}</span>`
      : selection.tags.map((tag) => `<button type="button" class="fchip" data-remove-tag="${escapeHtml(tag)}" aria-label="${tr('libraryView.libraryTags.removeTagMore', { value: escapeHtml(tag) })}"><span>${escapeHtml(tag)}</span>${icons.close(12)}</button>`).join('');
  }

  private show(element: HTMLElement, message: string): void {
    element.textContent = message;
    element.hidden = !message;
  }

  private async changeTag(raw: string, add: boolean): Promise<void> {
    const selection = this.selection;
    if (!selection || !this.source.editLibraryTag || this.saving) return;
    const tag = add ? raw.trim() : raw;
    this.saving = true;
    this.controls.disabled = true;
    this.closeButton.disabled = true;
    this.current.querySelectorAll('button').forEach((button) => { button.disabled = true; });
    this.show(this.error, '');
    this.show(this.status, tr('libraryView.libraryTags.savingTags'));
    try {
      await this.source.editLibraryTag(selection.ids, tag, add);
      const key = libraryTagKey(tag);
      if (selection.single) {
        const exists = selection.tags.some((name) => libraryTagKey(name) === key);
        if (add && !exists) selection.tags.push(tag);
        if (!add) selection.tags = selection.tags.filter((name) => libraryTagKey(name) !== key);
        this.renderTags(selection);
      }
      this.input.value = '';
      this.show(this.status, add ? tr('libraryView.libraryTags.tagAdded') : tr('libraryView.libraryTags.tagRemoved'));
      this.onChanged();
    } catch (error) {
      this.show(this.status, '');
      this.show(this.error, error instanceof Error ? error.message : String(error));
    } finally {
      this.saving = false;
      this.controls.disabled = false;
      this.closeButton.disabled = false;
      this.current.querySelectorAll('button').forEach((button) => { button.disabled = false; });
      this.input.focus();
    }
  }
}
