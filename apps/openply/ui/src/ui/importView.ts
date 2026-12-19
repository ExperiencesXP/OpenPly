import type { AppSource, ImportOutcome, Platform } from '../data/appTypes';
import { formatCount } from '../logic/library';
import { countGames, formatBytes } from '../logic/pgn';
import type { Route } from '../logic/router';
import { pgnBatches } from '../logic/pgnStream';
import type { AccountsModel } from '../state/accounts';
import { bindImagePaste, isBoardImage, pickBoardImage } from './imageImport';
import { AccountsPanel } from './accounts';
import { escapeHtml, icons } from './icons';
import { mountWatchedFolder } from './watchedFolder';
import { scrollBehavior } from './motion';

interface Deps {
  source: AppSource;
  accounts: AccountsModel;
  go(route: Route): void;
  /** Games were stored; the library should reload. */
  gamesChanged(): void;
  toast(message: string): void;
}

function emptyOutcome(): ImportOutcome {
  return { parsed: 0, inserted: 0, updated: 0, duplicates: 0, errors: [] };
}

function addOutcome(total: ImportOutcome, batch: ImportOutcome): void {
  total.parsed += batch.parsed;
  total.inserted += batch.inserted;
  total.updated += batch.updated;
  total.duplicates += batch.duplicates;
  total.errors.push(...batch.errors.slice(0, Math.max(0, 100 - total.errors.length)));
}

/** Paste PGN, drop or choose .pgn files, and link accounts. */
export class ImportView {
  private files: File[] = [];
  private busy = false;
  private result: { outcome: ImportOutcome; elapsedMs: number } | { error: string } | null = null;
  private note = '';
  private progress = '';
  private panel: AccountsPanel;
  private els!: {
    text: HTMLTextAreaElement;
    drop: HTMLElement;
    chips: HTMLElement;
    meta: HTMLElement;
    go: HTMLButtonElement;
    hint: HTMLSelectElement;
    result: HTMLElement;
    notice: HTMLElement;
    file: HTMLInputElement;
    remote: HTMLInputElement;
    remoteGo: HTMLButtonElement;
  };

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: Deps,
  ) {
    host.setAttribute('aria-labelledby', 'impTitle');
    host.innerHTML = `
      <header class="view-head"><div class="vh-title"><h1 id="impTitle" tabindex="-1">Import</h1></div></header>
      <div class="view-body">
        <div class="imp-grid">
          <section class="card imp-pgn" aria-labelledby="impPgnH">
            <div class="card-head"><h2 id="impPgnH">Paste or drop a PGN</h2><p class="muted">One game or a whole file. Games already in the archive are recognised and skipped.</p></div>
            <div class="imp-notice" id="impNotice" role="status" hidden></div>
            <div class="dropzone" id="impDrop">
              <textarea id="impText" spellcheck="false" autocomplete="off" aria-label="PGN text" placeholder="[Event &quot;Rated blitz game&quot;]&#10;[White &quot;you&quot;]&#10;[Black &quot;opponent&quot;]&#10;&#10;1. e4 e5 2. Nf3 Nc6 ..."></textarea>
              <div class="dz-hint" aria-hidden="true">${icons.file(26)}<b>Drop a .pgn file here</b><span>or paste text above</span></div>
            </div>
            <div class="imp-chips" id="impChips" role="group" aria-label="Files to import"></div>
            <div class="imp-row">
              <label class="sel sel-inline"><span class="sr-only">Where the games were played</span><select id="impHint" aria-label="Where the games were played"><option value="">Detect the platform</option><option value="chesscom">chess.com</option><option value="lichess">Lichess</option><option value="otb">Over the board</option><option value="unknown">Other</option></select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
              <button class="chip-btn" id="impPick" type="button">${icons.file(14)}<span>Choose files</span></button>
              <input type="file" id="impFile" accept=".pgn,.txt,text/plain,application/x-chess-pgn" multiple hidden />
              <span class="imp-meta" id="impMeta" aria-live="polite"></span>
              <button class="btn-primary" id="impGo" type="button">${icons.importIcon(15)}<span>Import games</span></button>
            </div>
            <div id="impResult" aria-live="polite"></div>
            <div ${deps.source.importPgnUrl ? '' : 'hidden'}>
              <h3>Import from a link</h3>
              <form id="impRemoteForm" class="imp-row">
                <label for="impRemote">Public PGN or Lichess study URL</label>
                <input id="impRemote" type="url" required placeholder="https://…" />
                <button class="chip-btn" id="impRemoteGo" type="submit">Import link</button>
              </form>
            </div>
            <div>
              <h3>Import a board</h3>
              <p class="muted">Drop a PNG or JPEG, or press Ctrl+V. Images stay on this device.</p>
              <button type="button" class="chip-btn" id="impBoard">From screenshot / paste image</button>
            </div>
            <div id="impWatch"></div>
          </section>
          <section class="card imp-acct" aria-labelledby="impAcctH">
            <div class="card-head"><h2 id="impAcctH">Link an account</h2><p class="muted">Pulls your public games from chess.com or Lichess. OpenPly only ever reads them; it never signs in.</p></div>
            <div id="impAcct"></div>
          </section>
        </div>
      </div>`;
    const q = <T extends HTMLElement>(id: string) => host.querySelector<T>(`#${id}`) as T;
    this.els = {
      text: q('impText'),
      drop: q('impDrop'),
      chips: q('impChips'),
      meta: q('impMeta'),
      go: q('impGo'),
      hint: q('impHint'),
      result: q('impResult'),
      notice: q('impNotice'),
      file: q('impFile'),
      remote: q('impRemote'),
      remoteGo: q('impRemoteGo'),
    };
    this.panel = new AccountsPanel(q('impAcct'), deps.accounts, { goLibrary: () => deps.go({ name: 'library' }) });
    mountWatchedFolder(q('impWatch'), deps.source);
    this.bind();
    this.renderMeta();
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#impTitle')?.focus({ preventScroll: true });
  }

  /** Deep link or navigation: pre-fill, never start anything. */
  apply(route: Extract<Route, { name: 'import' }>): void {
    if (route.pgn !== undefined) {
      this.els.text.value = route.pgn;
      this.note = 'Pre-filled from a link. Check the games, then import them.';
      this.result = null;
      this.render();
      this.renderMeta();
    }
    if (route.source || route.user) {
      this.panel.prefill(route.source, route.user);
      this.note = `Opened for ${route.user ? `${route.user} on ` : ''}${route.source === 'lichess' ? 'Lichess' : route.source === 'chesscom' ? 'chess.com' : 'an account'}. Press Link and sync to continue.`;
      this.render();
    }
  }

  private bind(): void {
    const { text, drop, file, go } = this.els;
    text.addEventListener('input', () => this.renderMeta());
    this.host.querySelector('#impPick')?.addEventListener('click', () => file.click());
    file.addEventListener('change', () => {
      this.addFiles([...(file.files ?? [])]);
      file.value = '';
    });
    go.addEventListener('click', () => void this.run());
    this.host.querySelector<HTMLFormElement>('#impRemoteForm')?.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.runRemote();
    });
    this.els.chips.addEventListener('click', (e) => {
      const b = (e.target as HTMLElement).closest<HTMLElement>('[data-remove]');
      if (!b || this.busy) return;
      this.files.splice(Number(b.dataset['remove']), 1);
      this.render();
      this.renderMeta();
    });
    this.els.result.addEventListener('click', (e) => {
      const b = (e.target as HTMLElement).closest<HTMLElement>('[data-act]');
      if (!b) return;
      if (b.dataset['act'] === 'library') this.deps.go({ name: 'library' });
      if (b.dataset['act'] === 'again') {
        this.result = null;
        this.render();
        text.focus();
      }
    });
    const receive = (image: File) => this.deps.go({ name: 'analysis', image });
    bindImagePaste(this.host, receive);
    this.host.querySelector('#impBoard')?.addEventListener('click', () => pickBoardImage(receive));
    let depth = 0;
    const over = (on: boolean) => drop.classList.toggle('is-over', on);
    this.host.addEventListener('dragenter', (e) => {
      if (!e.dataTransfer?.types.includes('Files')) return;
      depth++;
      over(true);
    });
    this.host.addEventListener('dragover', (e) => {
      if (e.dataTransfer?.types.includes('Files')) e.preventDefault();
    });
    this.host.addEventListener('dragleave', () => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) over(false);
    });
    this.host.addEventListener('drop', (e) => {
      depth = 0;
      over(false);
      const dropped = [...(e.dataTransfer?.files ?? [])];
      if (dropped.length === 0) return;
      e.preventDefault();
      const image = dropped.find(isBoardImage);
      const games = dropped.filter(file => !isBoardImage(file));
      if (games.length) this.addFiles(games);
      if (image) receive(image);
    });
  }

  private addFiles(list: File[]): void {
    if (this.busy) return;
    const rejected: string[] = [];
    for (const file of list) {
      if (!/\.(pgn|txt)$/i.test(file.name) && file.type && !file.type.startsWith('text/') && file.type !== 'application/x-chess-pgn') {
        rejected.push(`${file.name} is not a PGN file`);
      } else if (file.size === 0) {
        rejected.push(`${file.name} is empty`);
      } else {
        this.files.push(file);
      }
    }
    this.result = null;
    this.note = rejected.length ? rejected.join('. ') + '.' : '';
    this.render();
    this.renderMeta();
  }

  private renderMeta(): void {
    const pasted = countGames(this.els.text.value);
    const files = this.files.length;
    this.els.meta.textContent = [
      pasted ? `${formatCount(pasted)} pasted ${pasted === 1 ? 'game' : 'games'}` : '',
      files ? `${formatCount(files)} ${files === 1 ? 'file' : 'files'}` : '',
    ].filter(Boolean).join(' · ') || 'Nothing to import yet';
    this.els.go.disabled = this.busy || (!pasted && !files);
  }

  private render(): void {
    const { chips, result, notice, go } = this.els;
    chips.innerHTML = this.files
      .map(
        (f, i) =>
          `<span class="fchip is-file">${icons.file(13)}<span>${escapeHtml(f.name)}</span><small>${formatBytes(f.size)}</small><button type="button" data-remove="${i}" aria-label="Remove ${escapeHtml(f.name)}">${icons.close(12)}</button></span>`,
      )
      .join('');
    notice.hidden = !this.note;
    notice.textContent = this.note;
    notice.classList.toggle('is-warn', /not|larger|could not|does not/.test(this.note));
    go.disabled = this.busy;
    this.els.remoteGo.disabled = this.busy;
    go.innerHTML = this.busy ? `<i class="an-spin on-primary"></i><span>Importing\u2026</span>` : `${icons.importIcon(15)}<span>Import games</span>`;
    result.innerHTML = this.resultHtml();
    this.host.classList.toggle('is-busy', this.busy);
  }

  private resultHtml(): string {
    const r = this.result;
    if (this.busy) {
      return `<div class="imp-progress" role="status"><span class="pn-bar is-indeterminate"><i></i></span><span>${escapeHtml(this.progress || 'Parsing and storing games…')}</span></div>`;
    }
    if (!r) return '';
    if ('error' in r) {
      return `<div class="imp-result is-warn" role="alert"><div class="ir-head">${icons.warn(18)}<h3>Nothing was imported</h3></div><p>${escapeHtml(r.error)}</p></div>`;
    }
    const o = r.outcome;
    const tile = (n: number, label: string, tone = '') => `<div class="ir-tile ${tone}"><b>${formatCount(n)}</b><span>${label}</span></div>`;
    const failed = Math.max(0, o.parsed - o.inserted - o.updated - o.duplicates);
    const errors = o.errors.length
      ? `<details class="ir-errors"><summary>${formatCount(failed)} game${failed === 1 ? '' : 's'} could not be imported</summary><ul>${o.errors
          .slice(0, 25)
          .map((e) => `<li>${escapeHtml(e)}</li>`)
          .join('')}${failed > 25 ? `<li class="muted">and ${failed - 25} more</li>` : ''}</ul></details>`
      : '';
    const stored = o.inserted + o.updated;
    const head =
      stored > 0
        ? `Imported ${formatCount(o.inserted)} new game${o.inserted === 1 ? '' : 's'}`
        : o.duplicates > 0 && o.errors.length === 0
          ? 'Everything was already in the archive'
          : 'No games were imported';
    return `<div class="imp-result ${stored > 0 ? 'is-ok' : o.errors.length ? 'is-warn' : ''}" role="status">
      <div class="ir-head">${stored > 0 ? icons.check(18) : icons.info(18)}<h3>${head}</h3><span class="muted">${(r.elapsedMs / 1000).toFixed(1)} s</span></div>
      <div class="ir-tiles">${tile(o.parsed, 'found')}${tile(o.inserted, 'new', o.inserted ? 'is-good' : '')}${tile(o.updated, 'updated')}${tile(o.duplicates, 'duplicates')}${tile(failed, 'failed', failed ? 'is-bad' : '')}</div>
      ${errors}
      <div class="ir-actions">${stored > 0 ? `<button class="chip-btn" data-act="library" data-primary>${icons.library(14)}<span>View in the library</span></button>` : ''}<button class="chip-btn" data-act="again">Import more</button></div>
    </div>`;
  }

  private async run(): Promise<void> {
    const pasted = this.els.text.value.trim();
    const files = [...this.files];
    if (this.busy || (!pasted && files.length === 0)) return;
    const hint = (this.els.hint.value || null) as Platform | null;
    await this.importWithProgress(async (outcome) => {
      const sources = [
        ...(pasted ? [{ label: 'Pasted games', file: new Blob([pasted]) }] : []),
        ...files.map((file) => ({ label: file.name, file })),
      ];
      for (const { label, file } of sources) {
        this.updateProgress(`Importing ${label} · ${formatCount(outcome.parsed)} games processed`);
        for await (const batch of pgnBatches(file)) {
          if ('error' in batch) {
            outcome.parsed++;
            if (outcome.errors.length < 100) outcome.errors.push(`${label}: ${batch.error}`);
          } else {
            addOutcome(outcome, await this.deps.source.importPgn(batch.text, hint));
          }
          this.updateProgress(`Importing ${label} · ${formatCount(outcome.parsed)} games processed`);
        }
      }
      if (outcome.parsed === 0) throw new Error('No PGN games found in the selected files.');
      this.els.text.value = '';
      this.files = [];
    });
  }

  private async runRemote(): Promise<void> {
    const source = this.deps.source;
    const url = this.els.remote.value.trim();
    if (this.busy || !source.importPgnUrl || !url) return;
    await this.importWithProgress(async (outcome) => {
      this.updateProgress('Downloading and importing PGN…');
      addOutcome(outcome, await source.importPgnUrl!(url));
      if (outcome.parsed === 0) throw new Error('The link did not contain any PGN games.');
      this.els.remote.value = '';
    });
  }

  private updateProgress(message: string): void {
    this.progress = message;
    this.els.result.innerHTML = this.resultHtml();
  }

  private async importWithProgress(run: (outcome: ImportOutcome) => Promise<void>): Promise<void> {
    this.busy = true;
    this.result = null;
    this.note = '';
    this.progress = '';
    this.render();
    const started = performance.now();
    const outcome = emptyOutcome();
    try {
      await run(outcome);
      this.result = { outcome, elapsedMs: performance.now() - started };
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (outcome.parsed > 0) {
        this.result = { outcome, elapsedMs: performance.now() - started };
        this.note = `Import stopped: ${message}`;
      } else {
        this.result = { error: message };
      }
    } finally {
      if (outcome.inserted + outcome.updated > 0) this.deps.gamesChanged();
      this.busy = false;
      this.render();
      this.renderMeta();
      this.els.result.querySelector<HTMLElement>('.imp-result')?.scrollIntoView({ block: 'nearest', behavior: scrollBehavior() });
    }
  }
}
