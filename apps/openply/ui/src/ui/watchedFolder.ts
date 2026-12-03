import type { AppSource, Unsubscribe, WatchedPgnStatus } from '../data/appTypes';

export function mountWatchedFolder(host: HTMLElement, source: AppSource): () => void {
  if (!source.watchedPgnStatus || !source.setWatchedPgnFolder || !source.onWatchedPgnUpdate) {
    host.hidden = true;
    return () => undefined;
  }
  host.innerHTML = `
    <h2>Watched folder</h2>
    <p class="muted">OpenPly imports stable PGN files in this folder while the app runs. Subfolders are skipped and files stay where they are.</p>
    <form>
      <label class="field"><span>Folder path</span><input type="text" name="folder" placeholder="Absolute folder path" spellcheck="false" required /></label>
      <div class="imp-row">
        <button type="submit" class="chip-btn" data-primary>Start watching</button>
        <button type="button" class="chip-btn" data-stop-watch disabled>Stop watching</button>
      </div>
    </form>
    <p class="muted" role="status">Reading folder settings…</p>
    <p class="muted" role="alert" hidden></p>`;
  const form = host.querySelector('form')!;
  const input = form.elements.namedItem('folder') as HTMLInputElement;
  const submit = form.querySelector<HTMLButtonElement>('[type="submit"]')!;
  const stop = form.querySelector<HTMLButtonElement>('[data-stop-watch]')!;
  const message = host.querySelector<HTMLElement>('[role="status"]')!;
  const error = host.querySelector<HTMLElement>('[role="alert"]')!;
  let current: WatchedPgnStatus | undefined;
  let disposed = false;
  let saving = false;
  let unlisten: Unsubscribe | undefined;

  const showError = (reason: unknown) => {
    error.textContent = reason instanceof Error ? reason.message : String(reason ?? '');
    error.hidden = !error.textContent;
  };

  const paint = (status: WatchedPgnStatus, writeInput: boolean) => {
    if (disposed || (current && status.generation < current.generation)) return;
    if (writeInput || current?.folder !== status.folder) input.value = status.folder ?? '';
    current = status;
    submit.textContent = status.watching ? 'Save folder' : 'Start watching';
    stop.disabled = saving || !status.watching;
    const run = status.last_import;
    message.textContent = status.watching
      ? run
        ? `${run.file} · ${run.inserted} added · ${run.updated} updated · ${run.duplicates} duplicates${run.errors ? ` · ${run.errors} errors` : ''}`
        : `Watching ${status.folder}`
      : 'Folder watching is off.';
    showError(status.error ?? run?.first_error);
  };

  const save = async (folder: string | null) => {
    if (saving || !source.setWatchedPgnFolder) return;
    saving = true;
    submit.disabled = true;
    stop.disabled = true;
    try {
      paint(await source.setWatchedPgnFolder(folder), true);
    } catch (reason) {
      if (!disposed) showError(reason);
    } finally {
      saving = false;
      submit.disabled = false;
      stop.disabled = !current?.watching;
    }
  };

  const onSubmit = (event: Event) => {
    event.preventDefault();
    const folder = input.value.trim();
    if (folder) void save(folder);
    else showError('Enter an absolute folder path.');
  };
  const onStop = () => void save(null);
  form.addEventListener('submit', onSubmit);
  stop.addEventListener('click', onStop);
  void source.onWatchedPgnUpdate(({ status }) => paint(status, false)).then((cleanup) => {
    if (disposed) cleanup();
    else unlisten = cleanup;
  }).catch((reason) => { if (!disposed) showError(reason); });
  void source.watchedPgnStatus().then((status) => {
    if (!current) paint(status, true);
  }).catch((reason) => { if (!disposed) showError(reason); });

  return () => {
    disposed = true;
    unlisten?.();
    form.removeEventListener('submit', onSubmit);
    stop.removeEventListener('click', onStop);
  };
}
