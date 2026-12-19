import type { AppSource, EngineInstallProgress, EngineStatus, ManagedEngineBuild } from '../data/appTypes';
import { escapeHtml } from './icons';

function progressText(progress: EngineInstallProgress): string {
  if (progress.phase === 'verifying') return 'Verifying SHA-256 checksums…';
  if (progress.phase === 'probing') return 'Checking the UCI connection…';
  if (!progress.downloaded) return 'Connecting to GitHub…';
  return progress.total
    ? `Downloading Stockfish · ${Math.floor(100 * progress.downloaded / progress.total)}%`
    : `Downloading Stockfish · ${(progress.downloaded / 1048576).toFixed(1)} MiB`;
}

/** One operation shared by Library, Settings and the engine popover, including across navigation. */
export class EngineInstaller {
  private build?: ManagedEngineBuild;
  private progress: EngineInstallProgress | null = null;
  private error = '';

  constructor(
    private readonly source: Pick<AppSource, 'managedEngineBuilds' | 'installStockfish'>,
    private readonly changed: () => void,
  ) {}

  async load(): Promise<void> {
    if (!this.source.managedEngineBuilds || !this.source.installStockfish) return;
    try {
      // The desktop catalog puts the fastest compatible build first.
      this.build = (await this.source.managedEngineBuilds())[0];
      this.changed();
    } catch {
      // Older desktop shells only support manual configuration.
    }
  }

  async install(): Promise<EngineStatus | null> {
    if (!this.build || !this.source.installStockfish || this.progress) return null;
    this.error = '';
    this.progress = { phase: 'downloading', downloaded: 0, total: null };
    this.changed();
    try {
      const status = await this.source.installStockfish(this.build.id, (event) => {
        if (!this.progress) return;
        this.progress = event;
        this.changed();
      });
      if (!status.path) throw new Error('No active engine was reported.');
      return status;
    } catch (error) {
      this.error = error instanceof Error ? error.message : String(error);
      return null;
    } finally {
      this.progress = null;
      this.changed();
    }
  }

  html(): string {
    if (!this.build) return '';
    const p = this.progress;
    const value = p?.phase === 'downloading' && p.total ? ` max="${p.total}" value="${p.downloaded}"` : '';
    return `<div class="engine-install">
      <button type="button" class="chip-btn" data-primary data-install-stockfish${p ? ' disabled' : ''}>Install Stockfish automatically</button>
      <small>Stockfish 18 · SHA-256 verified before use<br><span class="engine-source">${escapeHtml(this.build.url)}</span></small>
      ${p ? `<div role="status">${progressText(p)}<progress aria-label="Stockfish installation"${value}></progress></div>` : ''}
      ${this.error ? `<div role="alert">Installation failed. ${escapeHtml(this.error)} Try again or choose an engine file.</div>` : ''}
    </div>`;
  }
}
