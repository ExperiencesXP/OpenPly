import type {
  BranchPrerequisites,
  RemoteBranch,
  UpdateCheckResult,
  UpdateInstallKind,
  UpdatePhase,
  UpdaterStatus,
} from '../data/appTypes';
import type { ReviewSettings, UpdateMode } from '../data/types';
import { OWN_PAGES } from './aboutSection';
import { escapeHtml as esc, icons } from './icons';
import { formatDateTime, formatDecimal, formatMediumDate, t as tr } from '../i18n';

export interface UpdateSectionState {
  status: UpdaterStatus | null;
  branches: RemoteBranch[];
  checking: boolean;
  loadingBranches: boolean;
  error: string | null;
  msg: { ok: boolean; text: string } | null;
  advancedOpen: boolean;
}

export function isUpdateJobActive(phase: UpdatePhase | null | undefined): boolean {
  return (
    phase === 'checking' ||
    phase === 'downloading' ||
    phase === 'verifying' ||
    phase === 'fetching' ||
    phase === 'installing_deps' ||
    phase === 'building_ui' ||
    phase === 'building_app' ||
    phase === 'launching'
  );
}

/** Client-side check matching `updater::validate_branch_name` in the desktop shell. */
export function validateBranchName(raw: string): { ok: true; branch: string } | { ok: false; message: string } {
  const branch = raw.trim();
  if (!branch) return { ok: false, message: tr('updateSettings.branchRequired') };
  if (branch.length > 200) return { ok: false, message: tr('updateSettings.branchNameIsTooLong') };
  if (
    branch.startsWith('-') ||
    branch.startsWith('.') ||
    branch.startsWith('/') ||
    branch.endsWith('.') ||
    branch.endsWith('/') ||
    branch.endsWith('.lock') ||
    branch.includes('..') ||
    branch.includes('@{') ||
    branch.includes('//') ||
    branch.includes('\\') ||
    /[\s~^:?*[\x00-\x1f\x7f]/.test(branch)
  ) {
    return { ok: false, message: tr('updateSettings.isNotAValidGit', { branch }) };
  }
  return { ok: true, branch };
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${formatDecimal(bytes / 1024, 1)} KB`;
  return `${formatDecimal(bytes / (1024 * 1024), 1)} MB`;
}

export function formatInstallKind(kind: UpdateInstallKind): string {
  switch (kind) {
    case 'nsis':
      return tr('updateSettings.windowsInstallerNSIS');
    case 'msi':
      return tr('updateSettings.windowsInstallerMSI');
    case 'appimage':
      return tr('updateSettings.linuxAppImage');
    case 'deb':
      return tr('updateSettings.debianPackageDeb');
    case 'dmg':
      return 'macOS disk image (.dmg)';
    case 'portable':
      return tr('updateSettings.portableBuild');
  }
}

function formatDate(iso: string | null | undefined): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return formatMediumDate(d.getTime());
}

function effectiveMode(s: ReviewSettings): UpdateMode {
  return s.update_mode === 'branch' ? 'branch' : 'releases';
}

function effectiveBranch(s: ReviewSettings): string {
  return s.update_branch?.trim() || 'main';
}

function checkMatchesSelection(check: UpdateCheckResult | null, mode: UpdateMode, branch: string): boolean {
  if (!check || check.mode !== mode) return false;
  if (mode === 'branch') return check.branch_info?.branch === branch;
  return true;
}

// Active jobs must remain visible and cancellable even if the selection changes.
function selectedJob(status: UpdaterStatus | null, mode: UpdateMode, branch: string, channel: ReviewSettings['update_channel']): UpdaterStatus['job'] | null {
  if (!status) return null;
  const { job, last_check: check } = status;
  if (isUpdateJobActive(job.phase)) return job;
  if (job.mode !== mode) return null;
  if (mode === 'releases' && (job.channel ?? 'stable') !== channel) return null;
  const target = job.target_label;
  if (mode === 'branch' && target && target !== branch && !target.startsWith(`${branch} @ `)) return null;
  if (mode === 'releases' && job.phase === 'ready_to_install' && check?.mode === mode &&
      check.status === 'update_available' && check.release?.tag !== target) return null;
  return job;
}

const phaseLabels: Partial<Record<UpdatePhase, string>> = {
  get checking() { return tr('updateSettings.checkingStatus'); },
  get downloading() { return tr('updateSettings.downloading'); },
  get verifying() { return tr('updateSettings.verifying'); },
  get fetching() { return tr('updateSettings.fetchingBranch'); },
  get installing_deps() { return tr('updateSettings.installingDependencies'); },
  get building_ui() { return tr('updateSettings.buildingUI'); },
  get building_app() { return tr('updateSettings.buildingApp'); },
  get launching() { return tr('updateSettings.launching'); },
};

function buildCardHtml(status: UpdaterStatus | null, checking: boolean, mode: UpdateMode, branch: string, error: string | null, channel: ReviewSettings['update_channel']): string {
  if (!status) {
    return `<p class="muted" role="status">${tr('updateSettings.readingInstalledVersion')}</p>`;
  }
  const b = status.build;
  const phase = selectedJob(status, mode, branch, channel)?.phase;
  const active = checking || isUpdateJobActive(phase);
  const check = checkMatchesSelection(status.last_check, mode, branch) ? status.last_check : null;

  let health = 'ready';
  let badge = tr('updateSettings.installed');
  if (active) {
    health = 'busy';
    badge = checking ? tr('updateSettings.checkingStatus') : phaseLabels[phase ?? 'idle'] ?? tr('updateSettings.updating');
  } else if (phase === 'ready_to_install') {
    health = 'ready';
    badge = tr('updateSettings.readyToInstall');
  } else if (error || phase === 'failed') {
    health = 'missing';
    badge = tr('updateSettings.failed');
  } else if (check?.status === 'asset_unavailable') {
    health = 'missing';
    badge = tr('updateSettings.installerUnavailable');
  } else if (check?.status === 'update_available') {
    health = 'available';
    badge = tr('nav.updateAvailable');
  } else if (check?.status === 'up_to_date') {
    health = 'ready';
    badge = tr('updateSettings.upToDate');
  } else if (check?.status === 'no_releases') {
    health = 'idle';
    badge = tr('updateSettings.noReleasesYet');
  }

  const refBits = [
    b.git_branch,
    b.git_short_sha,
    b.git_dirty ? 'modified' : null,
  ].filter(Boolean);
  const titleSuffix = refBits.length > 0 ? ` <span class="upd-ref">${esc(refBits.join(' · '))}</span>` : '';
  const builtDate = formatDate(b.git_commit_date);
  const subtitleBits = [status.repo, formatInstallKind(b.install_kind), builtDate ? tr('updateSettings.commit', { builtDate }) : null].filter(Boolean);

  return `<div class="eng-card upd-card is-${health}">
    <span class="eng-dot" aria-hidden="true"></span>
    <div class="eng-main"><b>${tr('updateSettings.openplyV', { version: esc(b.version), titleSuffix })}</b><span class="eng-path">${esc(subtitleBits.join(' · '))}</span></div>
    <span class="eng-state">${esc(badge)}</span>
  </div>`;
}

function prereqsHtml(prereqs: BranchPrerequisites | null): string {
  if (!prereqs) return '';
  if (prereqs.ready) {
    const names = prereqs.tools.filter((t) => t.available).map((t) => t.name).join(', ');
    return `<p class="set-hint pad upd-prereq-ok">${tr('updateSettings.buildToolsReady', { names: esc(names) })}</p>`;
  }
  const missing = prereqs.missing.join(', ');
  return `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${tr('updateSettings.missingBuildTools')} <code>${esc(missing)}</code>${tr('updateSettings.installThemAndRestartOpenPly')}</span></p>`;
}

/** An installer does not update a portable copy, so the new version has to be downloaded by hand. */
function needsManualDownload(status: UpdaterStatus | null, check: UpdateCheckResult | null): boolean {
  return status?.build.install_kind === 'portable' && check?.mode === 'releases' && check.status === 'update_available';
}

function checkSummaryHtml(check: UpdateCheckResult | null, mode: UpdateMode, branch: string, manual: boolean): string {
  if (!checkMatchesSelection(check, mode, branch) || !check) return '';
  if (check.status === 'no_releases') {
    return `<div class="set-msg upd-msg" role="status">${icons.info(15)}<div class="upd-msg-body">
      <span>${esc(check.summary)}</span>
      <div class="upd-msg-actions"><button class="chip-btn" type="button" data-action="setUpdateMode" data-value="branch">${tr('updateSettings.switchToBranchMode')}</button></div>
    </div></div>`;
  }
  if (check.status === 'asset_unavailable') {
    return `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(check.summary)}</span></p>`;
  }
  const cls = check.status === 'up_to_date' ? 'is-ok' : 'is-avail';
  const icon = check.status === 'up_to_date' ? icons.check(15) : icons.download(15);
  const details: string[] = [];
  if (check.release) {
    const r = check.release;
    const meta = [
      r.tag,
      r.prerelease ? tr('updateSettings.prerelease') : null,
      formatDate(r.published_at),
      r.asset_name ? `${r.asset_name}${r.asset_size ? ` (${formatBytes(r.asset_size)})` : ''}` : null,
      r.checksum_url ? tr('updateSettings.sha256ChecksumAvailable') : null,
    ].filter(Boolean);
    if (meta.length > 0) details.push(meta.join(' · '));
  }
  if (check.branch_info) {
    const bi = check.branch_info;
    const meta = [
      `${bi.branch} @ ${bi.remote_short_sha}`,
      bi.commit_author,
      formatDate(bi.commit_date),
    ].filter(Boolean);
    if (meta.length > 0) details.push(meta.join(' · '));
    if (bi.commit_message) details.push(bi.commit_message);
  }
  const notes = check.release?.body?.trim();
  return `<div class="set-msg ${cls} upd-msg" role="status">${icon}<div class="upd-msg-body">
    <span>${manual ? tr('updateSettings.portableUpdate', { tag: esc(check.release?.tag ?? '') }) : esc(check.summary)}</span>
    ${details.map((line) => `<span class="upd-sub">${esc(line)}</span>`).join('')}
    ${notes ? `<details><summary>${tr('updateSettings.releaseNotes')}</summary><div class="upd-sub">${esc(notes).replace(/\r?\n/g, '<br>')}</div></details>` : ''}
  </div></div>`;
}

function jobHtml(job: UpdaterStatus['job'] | null): string {
  if (!job || job.phase === 'idle') return '';
  const active = isUpdateJobActive(job.phase);
  const pct = job.phase === 'downloading' && job.total_bytes > 0
    ? Math.min(100, Math.floor((job.downloaded_bytes / job.total_bytes) * 100))
    : null;
  const logs = job.logs.length > 0
    ? `<pre class="upd-log" aria-label="${tr('updateSettings.updateLog')}">${esc(job.logs.join('\n'))}</pre>`
    : '';

  if (active) {
    const stepText = job.step || tr('updateSettings.working');
    const progressText = pct != null
      ? tr('update.progress', { value: formatBytes(job.downloaded_bytes), value2: formatBytes(job.total_bytes), pct })
      : job.phase === 'downloading' ? tr('updateSettings.downloaded', { value: formatBytes(job.downloaded_bytes) }) : '';
    const track = pct != null
      ? `<div class="ap-track" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}" aria-label="${tr('updateSettings.updateProgress')}"><i style="width:${pct}%"></i></div>`
      : `<div class="ap-track is-indeterminate" role="progressbar" aria-label="${tr('updateSettings.updateProgress')}"><i></i></div>`;
    return `<div class="upd-job" role="status">
      <div class="upd-job-head"><strong>${esc(job.target_label ? tr('updateSettings.updatingTo', { target_label: job.target_label }) : tr('updateSettings.updatingOpenPly'))}</strong><span>${esc(stepText)}${progressText ? ` · ${esc(progressText)}` : ''}</span></div>
      ${track}
      ${logs}
    </div>`;
  }

  if (job.phase === 'ready_to_install') {
    return `<div class="set-msg is-ok upd-msg" role="status">${icons.check(15)}<div class="upd-msg-body">
      <span><strong>${tr('updateSettings.updateReady', { value: job.target_label ? ` (${esc(job.target_label)})` : '' })}</strong> ${tr(job.installer_kind === 'deb' ? 'updateSettings.debWarning' : 'updateSettings.installerWarning', { value: job.mode === 'releases' ? tr('update.verified') : '' })}</span>
      ${job.installer_path ? `<span class="upd-sub"><code>${esc(job.installer_path)}</code></span>` : ''}
    </div></div>`;
  }

  if (job.phase === 'failed') {
    return `<div class="upd-fail">
      <p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(job.error || tr('updateSettings.updateFailed'))}</span></p>
      ${logs}
    </div>`;
  }

  if (job.phase === 'cancelled') {
    return `<p class="set-msg" role="status">${icons.info(15)}<span>${tr('updateSettings.updateCancelled')}</span></p>`;
  }

  return '';
}

export function updaterSection(settings: ReviewSettings, view: UpdateSectionState, canBrowseBuildDir = false): string {
  const mode = effectiveMode(settings);
  const branch = effectiveBranch(settings);
  const channel = settings.update_channel ?? 'stable';
  const previous = view.status?.last_check;
  // Only surface a check made for this selection. A staged installer also retains
  // its original channel even when a later check replaces last_check.
  const status = view.status && previous?.mode === 'releases' && (previous.channel ?? 'stable') !== channel
    ? { ...view.status, last_check: null } : view.status;
  const prereleases = channel === 'prerelease';
  const job = selectedJob(status, mode, branch, channel);
  const jobPhase = job?.phase ?? 'idle';
  const active = view.checking || isUpdateJobActive(jobPhase);
  const check = status?.last_check ?? null;
  const matchedCheck = checkMatchesSelection(check, mode, branch) ? check : null;
  const startupOn = settings.update_check_on_startup === true;
  const unprotectedOn = settings.update_allow_unprotected === true;
  const hasToken = Boolean(settings.update_github_token?.trim());

  const modeSeg = `<div class="seg" role="group" aria-label="${tr('updateSettings.updateSource')}">
    <button type="button" data-action="setUpdateMode" data-value="releases" aria-pressed="${mode === 'releases'}" ${active ? 'disabled' : ''}>${tr('updateSettings.releases')}</button>
    <button type="button" data-action="setUpdateMode" data-value="branch" aria-pressed="${mode === 'branch'}" ${active ? 'disabled' : ''}>${tr('updateSettings.branch')}</button>
  </div>`;

  const modeHint = mode === 'releases'
    ? tr('updateSettings.followsPublishedGitHubReleasesDownloads')
    : tr('updateSettings.followsAnyBranchOnGitHub');

  const knownBranches = new Map<string, RemoteBranch>();
  for (const b of view.branches) knownBranches.set(b.name, b);
  const datalistOptions = [...new Set(['main', branch, ...knownBranches.keys()])]
    .map((name) => `<option value="${esc(name)}"></option>`)
    .join('');

  const branchDropdown = view.branches.length > 0
    ? `<select class="voice-select upd-branch-select" data-update-branch-select aria-label="${tr('updateSettings.remoteBranches')}" ${active ? 'disabled' : ''}>
        <option value="">${tr('updateSettings.pickARemoteBranch', { length: view.branches.length })}</option>
        ${view.branches.map((b) => `<option value="${esc(b.name)}" ${b.name === branch ? 'selected' : ''}>${esc(b.name)} (${esc(b.short_sha)})</option>`).join('')}
      </select>`
    : '';

  const branchControls = mode === 'branch'
    ? `<div class="set-row is-stack">
        <div class="set-text"><span class="set-label">${tr('updateSettings.branch')}</span><span class="set-hint">${tr('updateSettings.defaultIs')} <code>main</code>${tr('updateSettings.branchHelp')}</span></div>
        <form class="inline-form" data-form="updateBranch">
          <label class="field"><span class="sr-only">${tr('updateSettings.branchName')}</span><input name="branch" type="text" list="updBranchList" value="${esc(branch)}" placeholder="main" spellcheck="false" autocomplete="off" aria-label="${tr('updateSettings.branchName')}" ${active ? 'disabled' : ''} /></label>
          <datalist id="updBranchList">${datalistOptions}</datalist>
          <button class="chip-btn" type="submit" ${active ? 'disabled' : ''}>${tr('updateSettings.useBranch')}</button>
          <button class="chip-btn" type="button" data-action="listUpdateBranches" ${active || view.loadingBranches ? 'disabled' : ''}>${view.loadingBranches ? '<i class="an-spin"></i>' : icons.gitBranch(14)}<span>${view.loadingBranches ? tr('updateSettings.loading') : tr('updateSettings.listBranches')}</span></button>
        </form>
        ${branchDropdown}
      </div>
      <div class="set-row">
        <div class="set-text"><span class="set-label">${tr('updateSettings.allowUnprotectedBranches')}</span><span class="set-hint">${tr('updateSettings.allowUnprotectedHelp')}</span></div>
        <button class="switch" role="switch" aria-checked="${unprotectedOn}" aria-label="${tr('updateSettings.allowUnprotectedBranches')}" data-action="toggleSetting" data-key="update_allow_unprotected" ${active ? 'disabled' : ''}><span class="switch-track"><span class="switch-thumb"></span></span></button>
      </div>
      ${prereqsHtml(status?.prerequisites ?? null)}`
    : '';

  let primaryBtn = '';
  if (!active && jobPhase === 'ready_to_install') {
    primaryBtn = `<button class="chip-btn" type="button" data-action="installUpdate" data-primary>${icons.download(14)}<span>${tr('updateSettings.installAmpCloseOpenPly')}</span></button>`;
  } else if (!active) {
    if (mode === 'releases') {
      if (needsManualDownload(status, matchedCheck)) {
        primaryBtn = `<a class="chip-btn" href="${OWN_PAGES.releases}" target="_blank" rel="noopener noreferrer" data-primary>${icons.download(14)}<span>${tr('updateSettings.openReleasesPage')}</span></a>`;
      } else if (matchedCheck?.status === 'update_available' && matchedCheck.release?.asset_url) {
        primaryBtn = `<button class="chip-btn" type="button" data-action="startUpdate" data-primary>${icons.download(14)}<span>${tr('updateSettings.download', { tag: esc(matchedCheck.release.tag) })}</span></button>`;
      }
    } else {
      const prereqsBlocked = status?.prerequisites?.ready === false;
      const isAvail = matchedCheck?.status === 'update_available';
      const label = isAvail ? tr('update.prepare', { branch }) : tr('updateSettings.build', { branch });
      primaryBtn = `<button class="chip-btn" type="button" data-action="startUpdate" ${isAvail ? 'data-primary' : ''} ${prereqsBlocked ? 'disabled' : ''}>${icons.download(14)}<span>${esc(label)}</span></button>`;
    }
  }

  const cancelBtn = isUpdateJobActive(jobPhase) && jobPhase !== 'launching'
    ? `<button class="chip-btn" type="button" data-action="cancelUpdate">${tr('coach.cancel')}</button>`
    : '';

  const checkBtn = `<button class="chip-btn" type="button" data-action="checkUpdates" ${active ? 'disabled' : ''}>${view.checking ? '<i class="an-spin"></i>' : icons.retry(14)}<span>${view.checking ? tr('updateSettings.checking') : tr('updateSettings.checkForUpdates')}</span></button>`;

  const errHtml = view.error
    ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(view.error)}</span></p>`
    : '';
  const msgHtml = view.msg
    ? `<p class="set-msg ${view.msg.ok ? 'is-ok' : 'is-warn'}" role="${view.msg.ok ? 'status' : 'alert'}">${view.msg.ok ? icons.check(15) : icons.warn(15)}<span>${esc(view.msg.text)}</span></p>`
    : '';

  const effectiveDir = status?.effective_build_dir ?? settings.update_build_dir ?? '';

  return `<section>
    <h3>${tr('settings.updates')}</h3>
    <p class="set-hint pad">${tr('updateSettings.updateOpenPlyWithoutManuallyReinstalling')}</p>
    ${buildCardHtml(status, view.checking, mode, branch, view.error, channel)}
    <div class="set-row is-stack">
      <div class="set-text"><span class="set-label">${tr('updateSettings.updateSource')}</span><span class="set-hint">${esc(modeHint)}</span></div>
      ${modeSeg}
    </div>
    ${mode === 'releases' ? `<div class="set-row">
      <div class="set-text"><span class="set-label">${tr('updateSettings.includePrereleases')}</span><span class="set-hint">${tr('updateSettings.prereleaseHelp')}</span></div>
      <button class="switch" role="switch" aria-checked="${prereleases}" aria-label="${tr('updateSettings.includePrereleases')}" data-action="togglePrereleases" ${active ? 'disabled' : ''}><span class="switch-track"><span class="switch-thumb"></span></span></button>
    </div>` : ''}
    ${branchControls}
    ${matchedCheck?.hidden_prerelease && !prereleases ? `<p class="set-hint pad" role="status">${tr('updateSettings.hiddenPrerelease', { tag: esc(matchedCheck.hidden_prerelease) })}</p>` : ''}
    ${matchedCheck ? `<p class="set-hint pad">${tr('updateSettings.lastChecked', { value: esc(formatDateTime(matchedCheck.checked_at_ms)) })}</p>` : ''}
    ${!active && jobPhase !== 'ready_to_install' ? checkSummaryHtml(check, mode, branch, needsManualDownload(status, check)) : ''}
    ${!job && status?.job.phase === 'ready_to_install' ? `<p class="set-hint pad">${tr('updateSettings.aDifferentInstallerIsReady', { value: esc(status.job.target_label ?? tr('updateSettings.previousUpdate')) })}</p>` : ''}
    ${jobHtml(job)}
    ${errHtml}
    ${msgHtml}
    <div class="btn-row upd-actions">${checkBtn}${primaryBtn}${cancelBtn}</div>
    <div class="set-row">
      <div class="set-text"><span class="set-label">${tr('updateSettings.checkForUpdatesOnStartup')}</span><span class="set-hint">${tr('updateSettings.startupHelp')}</span></div>
      <button class="switch" role="switch" aria-checked="${startupOn}" aria-label="${tr('updateSettings.checkForUpdatesOnStartup')}" data-action="toggleSetting" data-key="update_check_on_startup"><span class="switch-track"><span class="switch-thumb"></span></span></button>
    </div>
    <details class="upd-adv" ${view.advancedOpen ? 'open' : ''}>
      <summary>${tr('updateSettings.buildFolderAmpGitHubToken')}</summary>
      <div class="set-row is-stack">
        <div class="set-text"><span class="set-label">${tr('updateSettings.managedBuildFolder')}</span><span class="set-hint">${tr('updateSettings.branchModeKeepsAClean')}</span></div>
        <form class="inline-form" data-form="updateBuildDir">
          <label class="field"><span class="sr-only">${tr('updateSettings.buildFolder')}</span><input name="build_dir" type="text" value="${esc(settings.update_build_dir ?? '')}" placeholder="${esc(status?.default_build_dir || tr('updateSettings.defaultAppDataFolder'))}" spellcheck="false" autocomplete="off" aria-label="${tr('updateSettings.buildFolder')}" ${active ? 'disabled' : ''} /></label>
          ${canBrowseBuildDir ? `<button class="chip-btn" type="button" data-action="pickUpdateBuildDir" ${active ? 'disabled' : ''}>${esc(tr('engineInstall.browse'))}</button>` : ''}
          <button class="chip-btn" type="submit" ${active ? 'disabled' : ''}>${tr('updateSettings.useThisFolder')}</button>
          <button class="chip-btn" type="button" data-action="clearUpdateBuildDir" ${!settings.update_build_dir || active ? 'disabled' : ''}>${tr('updateSettings.useDefault')}</button>
        </form>
        ${effectiveDir ? `<span class="set-hint">${tr('updateSettings.currentFolder')} <code>${esc(effectiveDir)}</code></span>` : ''}
      </div>
      <div class="set-row is-stack">
        <div class="set-text"><span class="set-label">${tr('updateSettings.githubTokenOptional')}</span><span class="set-hint">${tr('updateSettings.tokenHelp')}</span></div>
        <form class="inline-form" data-form="updateToken">
          <label class="field"><span class="sr-only">${tr('updateSettings.githubToken')}</span><input name="token" type="password" value="" placeholder="${hasToken ? tr('updateSettings.tokenSavedEnterANew') : tr('updateSettings.ghpOrGithubPat')}" spellcheck="false" autocomplete="off" aria-label="${tr('updateSettings.githubToken')}" /></label>
          <button class="chip-btn" type="submit">${tr('updateSettings.saveToken')}</button>
          <button class="chip-btn" type="button" data-action="clearUpdateToken" ${hasToken ? '' : 'disabled'}>${tr('settings.clear')}</button>
        </form>
      </div>
    </details>
  </section>`;
}
