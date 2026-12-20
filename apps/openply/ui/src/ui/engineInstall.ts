import type { AppSource, EngineInstallProgress, EngineStatus, StockfishRelease } from '../data/appTypes';
import { escapeHtml } from './icons';

/** `compact` offers the newest release first (engine setup); `full` lists every release (Settings). */
export type InstallerLayout = 'compact' | 'full';

function progressText(progress: EngineInstallProgress, version: string): string {
  if (progress.phase === 'verifying') return 'Verifying SHA-256 checksums…';
  if (progress.phase === 'probing') return 'Checking the UCI connection…';
  if (!progress.downloaded) return 'Connecting to GitHub…';
  return progress.total
    ? `Downloading Stockfish ${escapeHtml(version)} · ${Math.floor(100 * progress.downloaded / progress.total)}%`
    : `Downloading Stockfish ${escapeHtml(version)} · ${(progress.downloaded / 1048576).toFixed(1)} MiB`;
}

/** One operation shared by Library, Settings and the engine popover, including across navigation. */
export class EngineInstaller {
  private releases: StockfishRelease[] = [];
  private pending: { release: StockfishRelease; progress: EngineInstallProgress } | null = null;
  private error = '';

  constructor(
    private readonly source: Pick<AppSource, 'stockfishReleases' | 'installStockfish'>,
    private readonly changed: () => void,
    /** The engine in use, to tell it apart from other installed releases. */
    private readonly activePath: () => string | null | undefined = () => null,
  ) {}

  async load(): Promise<void> {
    if (!this.source.stockfishReleases || !this.source.installStockfish) return;
    try {
      // The desktop lists releases newest first, each with its fastest compatible build first.
      this.releases = (await this.source.stockfishReleases()).filter((release) => release.builds.length > 0);
      this.changed();
    } catch {
      // Older desktop shells only support manual configuration.
    }
  }

  /** Install a release (the newest by default), or switch to it if it is already installed. */
  async install(version?: string): Promise<EngineStatus | null> {
    const release = version ? this.releases.find((r) => r.version === version) : this.releases[0];
    const build = release?.builds[0];
    if (!release || !build || !this.source.installStockfish || this.pending) return null;
    this.error = '';
    this.pending = { release, progress: { phase: release.installed ? 'verifying' : 'downloading', downloaded: 0, total: null } };
    this.changed();
    try {
      const status = await this.source.installStockfish(release.version, build.id, (event) => {
        if (!this.pending) return;
        this.pending = { release, progress: event };
        this.changed();
      });
      if (!status.path) throw new Error('No active engine was reported.');
      release.installed = status.path;
      return status;
    } catch (error) {
      this.error = error instanceof Error ? error.message : String(error);
      return null;
    } finally {
      this.pending = null;
      this.changed();
      void this.load();
    }
  }

  private row(release: StockfishRelease, latest: boolean): string {
    const busy = this.pending ? ' disabled' : '';
    const v = escapeHtml(release.version);
    const active = !!release.installed && release.installed === this.activePath();
    const notes = [
      latest ? 'Latest' : '',
      release.pinned ? '' : 'New release · checked against GitHub’s SHA-256',
      !active && release.installed ? 'Installed' : '',
    ].filter(Boolean).join(' · ');
    const action = active
      ? '<span class="engine-version-state">In use</span>'
      : `<button type="button" class="chip-btn" data-install-stockfish data-version="${v}"${busy}>${release.installed ? 'Switch' : 'Install'}</button>`;
    return `<li class="engine-version" title="${escapeHtml(release.builds[0]!.url)}"${active ? ' data-active' : ''}>
      <span><b>Stockfish ${v}</b>${notes ? `<small>${notes}</small>` : ''}</span>${action}</li>`;
  }

  private list(releases: StockfishRelease[], offset: number): string {
    return `<ul class="engine-versions" aria-label="Stockfish versions">${releases
      .map((release, index) => this.row(release, index + offset === 0))
      .join('')}</ul>`;
  }

  html(layout: InstallerLayout = 'compact'): string {
    const latest = this.releases[0];
    if (!latest) return '';
    const p = this.pending;
    const value = p?.progress.phase === 'downloading' && p.progress.total ? ` max="${p.progress.total}" value="${p.progress.downloaded}"` : '';
    const status = p
      ? `<div role="status">${progressText(p.progress, p.release.version)}<progress aria-label="Stockfish installation"${value}></progress>
          <small class="engine-source">${escapeHtml(p.release.builds[0]!.url)}</small></div>`
      : '';
    const error = this.error
      ? `<div role="alert">Installation failed. ${escapeHtml(this.error)} Try again or choose an engine file.</div>`
      : '';
    if (layout === 'full') {
      return `<div class="engine-install">
        ${this.list(this.releases, 0)}
        <small>Official GitHub releases · SHA-256 verified before use</small>
        ${status}${error}
      </div>`;
    }
    const v = escapeHtml(latest.version);
    const others = this.releases.slice(1);
    return `<div class="engine-install">
      <button type="button" class="chip-btn" data-primary data-install-stockfish data-version="${v}"${p ? ' disabled' : ''}>${latest.installed ? `Use Stockfish ${v}` : `Install Stockfish ${v} automatically`}</button>
      <small>Stockfish ${v} · SHA-256 verified before use<br><span class="engine-source">${escapeHtml(latest.builds[0]!.url)}</span></small>
      ${status}${error}
      ${others.length ? `<details class="engine-other-versions"><summary>Other versions</summary>${this.list(others, 1)}</details>` : ''}
    </div>`;
  }
}
