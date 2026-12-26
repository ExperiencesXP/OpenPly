import type { AppSource, EngineInstallProgress, EngineStatus, StockfishRelease } from '../data/appTypes';
import { formatDecimal, t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { escapeHtml } from './icons';

/** `compact` offers the newest release first (engine setup); `full` lists every release (Settings). */
export type InstallerLayout = 'compact' | 'full';

function progressText(progress: EngineInstallProgress, version: string): string {
  if (progress.phase === 'verifying') return escapeHtml(tr('engineInstall.verifyingChecksums'));
  if (progress.phase === 'probing') return escapeHtml(tr('engineInstall.checkingUci'));
  if (!progress.downloaded) return escapeHtml(tr('engineInstall.connectingGithub'));
  return progress.total
    ? escapeHtml(tr('engineInstall.downloadingPct', { version, pct: Math.floor(100 * progress.downloaded / progress.total) }))
    : escapeHtml(tr('engineInstall.downloadingMib', { version, mib: formatDecimal(progress.downloaded / 1048576, 1) }));
}

/** One operation shared by Library, Settings and the engine popover, including across navigation. */
export class EngineInstaller {
  private releases: StockfishRelease[] = [];
  private pending: { release: StockfishRelease; progress: EngineInstallProgress } | null = null;
  private error = '';
  private checking = false;
  private checkResult: 'engineInstall.noneNewer' | 'engineInstall.checkFailed' | null = null;

  constructor(
    private readonly source: Pick<AppSource, 'stockfishReleases' | 'installStockfish'>,
    private readonly changed: () => void,
    /** The engine in use, to tell it apart from other installed releases. */
    private readonly activePath: () => string | null | undefined = () => null,
  ) {}

  async load(check = false): Promise<void> {
    if (!this.source.stockfishReleases || !this.source.installStockfish || this.checking) return;
    if (check) {
      this.checking = true;
      this.checkResult = null;
      this.changed();
    }
    try {
      const latest = this.releases[0]?.version;
      const releases = await this.source.stockfishReleases(check);
      this.releases = releases.filter((release) => release.builds.length > 0);
      if (check && latest === this.releases[0]?.version) this.checkResult = 'engineInstall.noneNewer';
    } catch {
      if (check) this.checkResult = 'engineInstall.checkFailed';
    } finally {
      this.checking = false;
      this.changed();
    }
  }

  /** Install a release (the newest by default), or switch to it if it is already installed. */
  async install(version?: string): Promise<EngineStatus | null> {
    const release = version ? this.releases.find((r) => r.version === version) : this.releases[0];
    const build = release?.builds[0];
    if (!release || !build || !this.source.installStockfish || this.pending || this.checking) return null;
    this.error = '';
    this.pending = { release, progress: { phase: release.installed ? 'verifying' : 'downloading', downloaded: 0, total: null } };
    this.changed();
    try {
      const status = await this.source.installStockfish(release.version, build.id, (event) => {
        if (!this.pending) return;
        this.pending = { release, progress: event };
        this.changed();
      });
      if (!status.path) throw new Error(tr('engineInstall.noActiveEngine'));
      release.installed = status.path;
      return status;
    } catch (error) {
      this.error = localizeError(error);
      return null;
    } finally {
      this.pending = null;
      this.changed();
      void this.load();
    }
  }

  private row(release: StockfishRelease, latest: boolean): string {
    const busy = this.pending || this.checking ? ' disabled' : '';
    const v = escapeHtml(release.version);
    const active = !!release.installed && release.installed === this.activePath();
    const notes = [
      latest ? tr('engineInstall.latest') : '',
      release.pinned ? '' : tr('engineInstall.newRelease'),
      !active && release.installed ? tr('engineInstall.installed') : '',
    ].filter(Boolean).join(' · ');
    const action = active
      ? `<span class="engine-version-state">${escapeHtml(tr('engineInstall.inUse'))}</span>`
      : `<button type="button" class="chip-btn" data-install-stockfish data-version="${v}"${busy}>${escapeHtml(release.installed ? tr('engineInstall.switch') : tr('engineInstall.install'))}</button>`;
    return `<li class="engine-version" title="${escapeHtml(release.builds[0]!.url)}"${active ? ' data-active' : ''}>
      <span><b>Stockfish ${v}</b>${notes ? `<small>${escapeHtml(notes)}</small>` : ''}</span>${action}</li>`;
  }

  private list(releases: StockfishRelease[], offset: number): string {
    return `<ul class="engine-versions" aria-label="${escapeHtml(tr('engineInstall.versions'))}">${releases
      .map((release, index) => this.row(release, index + offset === 0))
      .join('')}</ul>`;
  }

  html(layout: InstallerLayout = 'compact'): string {
    const latest = this.releases[0];
    if (!latest) return '';
    const p = this.pending;
    const value = p?.progress.phase === 'downloading' && p.progress.total ? ` max="${p.progress.total}" value="${p.progress.downloaded}"` : '';
    const status = p
      ? `<div role="status">${progressText(p.progress, p.release.version)}<progress aria-label="${escapeHtml(tr('engineInstall.installation'))}"${value}></progress>
          <small class="engine-source">${escapeHtml(p.release.builds[0]!.url)}</small></div>`
      : '';
    const error = this.error
      ? `<div role="alert">${escapeHtml(tr('engineInstall.failed', { error: this.error }))}</div>`
      : '';
    if (layout === 'full') {
      return `<div class="engine-install">
        <div><button type="button" class="chip-btn" data-check-stockfish${p || this.checking ? ' disabled' : ''}>${escapeHtml(tr(this.checking ? 'engineInstall.checking' : 'engineInstall.check'))}</button>
          <small role="status">${this.checkResult ? escapeHtml(tr(this.checkResult)) : ''}</small></div>
        ${this.list(this.releases, 0)}
        <small>${escapeHtml(tr('engineInstall.officialReleases'))}</small>
        ${status}${error}
      </div>`;
    }
    const v = escapeHtml(latest.version);
    const others = this.releases.slice(1);
    return `<div class="engine-install">
      <button type="button" class="chip-btn" data-primary data-install-stockfish data-version="${v}"${p || this.checking ? ' disabled' : ''}>${escapeHtml(latest.installed ? tr('engineInstall.useStockfish', { version: latest.version }) : tr('engineInstall.installAutomatically', { version: latest.version }))}</button>
      <small>${escapeHtml(tr('engineInstall.verifiedBeforeUse', { version: latest.version }))}<br><span class="engine-source">${escapeHtml(latest.builds[0]!.url)}</span></small>
      ${status}${error}
      ${others.length ? `<details class="engine-other-versions"><summary>${escapeHtml(tr('engineInstall.otherVersions'))}</summary>${this.list(others, 1)}</details>` : ''}
    </div>`;
  }
}
