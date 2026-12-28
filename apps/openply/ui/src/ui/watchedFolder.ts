import { bindLabels, label } from '../i18n/labels';
import { t as tr } from '../i18n';
import type { AppSource, Unsubscribe, WatchedPgnStatus } from '../data/appTypes';

export function mountWatchedFolder(host: HTMLElement, source: AppSource): () => void {
  if (!source.watchedPgnStatus || !source.setWatchedPgnFolder || !source.onWatchedPgnUpdate) {
    host.hidden = true;
    return () => undefined;
  }
  const browseButton = source.pickWatchedPgnFolder
    ? `<button type="button" class="chip-btn" data-browse-folder ${label('engineInstall.browse')}></button>`
    : '';
  host.innerHTML = `
    <h2 ${label('libraryView.watchedFolder.watchedFolder')}></h2>
    <p class="muted" ${label('libraryView.watchedFolder.openplyImportsStablePGNFilesIn')}></p>
    <form>
      <div class="inline-form">
        <label class="field"><span ${label('libraryView.watchedFolder.folderPath')}></span><input type="text" name="folder" ${label('libraryView.watchedFolder.absoluteFolderPath', 'placeholder')} spellcheck="false" required /></label>
        ${browseButton}
      </div>
      <div class="imp-row">
        <button type="submit" class="chip-btn" data-primary ${label('libraryView.watchedFolder.startWatching')}></button>
        <button type="button" class="chip-btn" data-stop-watch disabled ${label('libraryView.watchedFolder.stopWatching')}></button>
      </div>
    </form>
    <p class="muted" role="status" ${label('libraryView.watchedFolder.readingFolderSettings')}></p>
    <p class="muted" role="alert" hidden></p>`;
  const form = host.querySelector('form')!;
  const input = form.elements.namedItem('folder') as HTMLInputElement;
  const browse = form.querySelector<HTMLButtonElement>('[data-browse-folder]');
  const submit = form.querySelector<HTMLButtonElement>('[type="submit"]')!;
  const stop = form.querySelector<HTMLButtonElement>('[data-stop-watch]')!;
  const message = host.querySelector<HTMLElement>('[role="status"]')!;
  const error = host.querySelector<HTMLElement>('[role="alert"]')!;
  let current: WatchedPgnStatus | undefined;
  let disposed = false;
  let saving = false;
  let picking = false;
  let unlisten: Unsubscribe | undefined;

  const showError = (reason: unknown) => {
    error.textContent = reason instanceof Error ? reason.message : String(reason ?? '');
    error.hidden = !error.textContent;
  };

  const paint = (status: WatchedPgnStatus, writeInput: boolean) => {
    if (disposed || (current && status.generation < current.generation)) return;
    if (writeInput || current?.folder !== status.folder) input.value = status.folder ?? '';
    current = status;
    submit.textContent = status.watching ? tr('libraryView.watchedFolder.saveFolder') : tr('libraryView.watchedFolder.startWatching');
    stop.disabled = saving || !status.watching;
    if (browse) browse.disabled = saving || picking;
    const run = status.last_import;
    message.textContent = status.watching
      ? run
        ? tr('libraryView.watchedFolder.addedUpdatedDuplicates', { value: run.file, value2: run.inserted, value3: run.updated, value4: run.duplicates, value5: run.errors ? ` ${tr('libraryView.watchedFolder.errors', { value: run.errors })}` : '' })
        : tr('libraryView.watchedFolder.watching', { value: status.folder ?? '' })
      : tr('libraryView.watchedFolder.folderWatchingIsOff');
    showError(status.error ?? run?.first_error);
  };

  const unbind = bindLabels(host, () => {
    if (current) paint(current, false);
  });

  const save = async (folder: string | null) => {
    if (saving || !source.setWatchedPgnFolder) return;
    saving = true;
    submit.disabled = true;
    stop.disabled = true;
    if (browse) browse.disabled = true;
    try {
      paint(await source.setWatchedPgnFolder(folder), true);
    } catch (reason) {
      if (!disposed) showError(reason);
    } finally {
      saving = false;
      submit.disabled = false;
      stop.disabled = !current?.watching;
      if (browse) browse.disabled = saving || picking;
    }
  };

  const onSubmit = (event: Event) => {
    event.preventDefault();
    const folder = input.value.trim();
    if (folder) void save(folder);
    else showError(tr('libraryView.watchedFolder.enterAnAbsoluteFolderPath'));
  };
  const onStop = () => void save(null);
  const onBrowse = async () => {
    if (saving || picking || !source.pickWatchedPgnFolder) return;
    picking = true;
    if (browse) browse.disabled = true;
    try {
      const folder = await source.pickWatchedPgnFolder();
      if (disposed || !folder) return;
      input.value = folder;
      showError('');
      input.focus();
    } catch {
      if (!disposed) showError(tr('settings.folderPickerFailed'));
    } finally {
      picking = false;
      if (!disposed && browse) browse.disabled = saving;
    }
  };
  form.addEventListener('submit', onSubmit);
  stop.addEventListener('click', onStop);
  browse?.addEventListener('click', onBrowse);
  void source.onWatchedPgnUpdate(({ status }) => paint(status, false)).then((cleanup) => {
    if (disposed) cleanup();
    else unlisten = cleanup;
  }).catch((reason) => { if (!disposed) showError(reason); });
  void source.watchedPgnStatus().then((status) => {
    if (!current) paint(status, true);
  }).catch((reason) => { if (!disposed) showError(reason); });

  return () => {
    disposed = true;
    unbind();
    unlisten?.();
    form.removeEventListener('submit', onSubmit);
    stop.removeEventListener('click', onStop);
    browse?.removeEventListener('click', onBrowse);
  };
}
