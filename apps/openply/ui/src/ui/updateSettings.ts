import type {
  BranchPrerequisites,
  RemoteBranch,
  UpdateCheckResult,
  UpdateInstallKind,
  UpdatePhase,
  UpdaterStatus,
} from '../data/appTypes';
import type { ReviewSettings, UpdateMode } from '../data/types';
import { escapeHtml as esc, icons } from './icons';
import { formatDateTime, formatMediumDate } from '../i18n';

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
  if (!branch) return { ok: false, message: 'Enter a branch name (for example, main).' };
  if (branch.length > 200) return { ok: false, message: 'Branch name is too long.' };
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
    return { ok: false, message: `“${branch}” is not a valid git branch name.` };
  }
  return { ok: true, branch };
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function formatInstallKind(kind: UpdateInstallKind): string {
  switch (kind) {
    case 'nsis':
      return 'Windows installer (NSIS)';
    case 'msi':
      return 'Windows installer (MSI)';
    case 'appimage':
      return 'Linux AppImage';
    case 'deb':
      return 'Debian package (.deb)';
    case 'dmg':
      return 'macOS disk image (.dmg)';
    case 'portable':
      return 'Portable build';
  }
}

function formatDate(iso: string | null | undefined): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return formatMediumDate(d.getTime());
}

function effectiveMode(s: ReviewSettings): UpdateMode {
  return s.update_mode === 'releases' ? 'releases' : 'branch';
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
function selectedJob(status: UpdaterStatus | null, mode: UpdateMode, branch: string): UpdaterStatus['job'] | null {
  if (!status) return null;
  const { job, last_check: check } = status;
  if (isUpdateJobActive(job.phase)) return job;
  if (job.mode !== mode) return null;
  const target = job.target_label;
  if (mode === 'branch' && target && target !== branch && !target.startsWith(`${branch} @ `)) return null;
  if (mode === 'releases' && job.phase === 'ready_to_install' && check?.mode === mode &&
      check.status === 'update_available' && check.release?.tag !== target) return null;
  return job;
}

const phaseLabels: Partial<Record<UpdatePhase, string>> = {
  checking: 'Checking',
  downloading: 'Downloading',
  verifying: 'Verifying',
  fetching: 'Fetching branch',
  installing_deps: 'Installing dependencies',
  building_ui: 'Building UI',
  building_app: 'Building app',
  launching: 'Launching',
};

function buildCardHtml(status: UpdaterStatus | null, checking: boolean, mode: UpdateMode, branch: string, error: string | null): string {
  if (!status) {
    return `<p class="muted" role="status">Reading installed version…</p>`;
  }
  const b = status.build;
  const phase = selectedJob(status, mode, branch)?.phase;
  const active = checking || isUpdateJobActive(phase);
  const check = checkMatchesSelection(status.last_check, mode, branch) ? status.last_check : null;

  let health = 'ready';
  let badge = 'Installed';
  if (active) {
    health = 'busy';
    badge = checking ? 'Checking' : phaseLabels[phase ?? 'idle'] ?? 'Updating';
  } else if (phase === 'ready_to_install') {
    health = 'ready';
    badge = 'Ready to install';
  } else if (error || phase === 'failed') {
    health = 'missing';
    badge = 'Failed';
  } else if (check?.status === 'asset_unavailable') {
    health = 'missing';
    badge = 'Installer unavailable';
  } else if (check?.status === 'update_available') {
    health = 'available';
    badge = 'Update available';
  } else if (check?.status === 'up_to_date') {
    health = 'ready';
    badge = 'Up to date';
  } else if (check?.status === 'no_releases') {
    health = 'idle';
    badge = 'No releases yet';
  }

  const refBits = [
    b.git_branch,
    b.git_short_sha,
    b.git_dirty ? 'modified' : null,
  ].filter(Boolean);
  const titleSuffix = refBits.length > 0 ? ` <span class="upd-ref">${esc(refBits.join(' · '))}</span>` : '';
  const builtDate = formatDate(b.git_commit_date);
  const subtitleBits = [status.repo, formatInstallKind(b.install_kind), builtDate ? `commit ${builtDate}` : null].filter(Boolean);

  return `<div class="eng-card upd-card is-${health}">
    <span class="eng-dot" aria-hidden="true"></span>
    <div class="eng-main"><b>OpenPly v${esc(b.version)}${titleSuffix}</b><span class="eng-path">${esc(subtitleBits.join(' · '))}</span></div>
    <span class="eng-state">${esc(badge)}</span>
  </div>`;
}

function prereqsHtml(prereqs: BranchPrerequisites | null): string {
  if (!prereqs) return '';
  if (prereqs.ready) {
    const names = prereqs.tools.filter((t) => t.available).map((t) => t.name).join(', ');
    return `<p class="set-hint pad upd-prereq-ok">Build tools ready: ${esc(names)}.</p>`;
  }
  const missing = prereqs.missing.join(', ');
  return `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>Missing build tools required for Branch mode: <code>${esc(missing)}</code>. Install them and restart OpenPly to build from a branch.</span></p>`;
}

function checkSummaryHtml(check: UpdateCheckResult | null, mode: UpdateMode, branch: string): string {
  if (!checkMatchesSelection(check, mode, branch) || !check) return '';
  if (check.status === 'no_releases') {
    return `<div class="set-msg upd-msg" role="status">${icons.info(15)}<div class="upd-msg-body">
      <span>${esc(check.summary)}</span>
      <div class="upd-msg-actions"><button class="chip-btn" type="button" data-action="setUpdateMode" data-value="branch">Switch to Branch mode</button></div>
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
      formatDate(r.published_at),
      r.asset_name ? `${r.asset_name}${r.asset_size ? ` (${formatBytes(r.asset_size)})` : ''}` : null,
      r.checksum_url ? 'SHA-256 checksum available' : null,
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
    <span>${esc(check.summary)}</span>
    ${details.map((line) => `<span class="upd-sub">${esc(line)}</span>`).join('')}
    ${notes ? `<details><summary>Release notes</summary><div class="upd-sub">${esc(notes).replace(/\r?\n/g, '<br>')}</div></details>` : ''}
  </div></div>`;
}

function jobHtml(job: UpdaterStatus['job'] | null): string {
  if (!job || job.phase === 'idle') return '';
  const active = isUpdateJobActive(job.phase);
  const pct = job.phase === 'downloading' && job.total_bytes > 0
    ? Math.min(100, Math.floor((job.downloaded_bytes / job.total_bytes) * 100))
    : null;
  const logs = job.logs.length > 0
    ? `<pre class="upd-log" aria-label="Update log">${esc(job.logs.join('\n'))}</pre>`
    : '';

  if (active) {
    const stepText = job.step || 'Working…';
    const progressText = pct != null
      ? `${formatBytes(job.downloaded_bytes)} of ${formatBytes(job.total_bytes)} (${pct}%)`
      : job.phase === 'downloading' ? `${formatBytes(job.downloaded_bytes)} downloaded` : '';
    const track = pct != null
      ? `<div class="ap-track" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}" aria-label="Update progress"><i style="width:${pct}%"></i></div>`
      : `<div class="ap-track is-indeterminate" role="progressbar" aria-label="Update progress"><i></i></div>`;
    return `<div class="upd-job" role="status">
      <div class="upd-job-head"><strong>${esc(job.target_label ? `Updating to ${job.target_label}` : 'Updating OpenPly')}</strong><span>${esc(stepText)}${progressText ? ` · ${esc(progressText)}` : ''}</span></div>
      ${track}
      ${logs}
    </div>`;
  }

  if (job.phase === 'ready_to_install') {
    return `<div class="set-msg is-ok upd-msg" role="status">${icons.check(15)}<div class="upd-msg-body">
      <span><strong>Update ready${job.target_label ? ` (${esc(job.target_label)})` : ''}.</strong> ${job.mode === 'releases' ? 'SHA-256 verified. ' : ''}OpenPly will close so the installer can apply the update.</span>
      ${job.installer_path ? `<span class="upd-sub"><code>${esc(job.installer_path)}</code></span>` : ''}
    </div></div>`;
  }

  if (job.phase === 'failed') {
    return `<div class="upd-fail">
      <p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(job.error || 'Update failed.')}</span></p>
      ${logs}
    </div>`;
  }

  if (job.phase === 'cancelled') {
    return `<p class="set-msg" role="status">${icons.info(15)}<span>Update cancelled.</span></p>`;
  }

  return '';
}

export function updaterSection(settings: ReviewSettings, view: UpdateSectionState): string {
  const mode = effectiveMode(settings);
  const branch = effectiveBranch(settings);
  const status = view.status;
  const job = selectedJob(status, mode, branch);
  const jobPhase = job?.phase ?? 'idle';
  const active = view.checking || isUpdateJobActive(jobPhase);
  const check = status?.last_check ?? null;
  const matchedCheck = checkMatchesSelection(check, mode, branch) ? check : null;
  const startupOn = settings.update_check_on_startup === true;
  const hasToken = Boolean(settings.update_github_token?.trim());

  const modeSeg = `<div class="seg" role="group" aria-label="Update source">
    <button type="button" data-action="setUpdateMode" data-value="releases" aria-pressed="${mode === 'releases'}" ${active ? 'disabled' : ''}>Releases</button>
    <button type="button" data-action="setUpdateMode" data-value="branch" aria-pressed="${mode === 'branch'}" ${active ? 'disabled' : ''}>Branch</button>
  </div>`;

  const modeHint = mode === 'releases'
    ? 'Follows published GitHub Releases. Downloads the installer for this platform and checks its SHA-256 checksum.'
    : 'Follows any branch on GitHub (main by default). Fetches the branch, builds OpenPly locally, and prepares an installer for your approval.';

  const knownBranches = new Map<string, RemoteBranch>();
  for (const b of view.branches) knownBranches.set(b.name, b);
  const datalistOptions = [...new Set(['main', branch, ...knownBranches.keys()])]
    .map((name) => `<option value="${esc(name)}"></option>`)
    .join('');

  const branchDropdown = view.branches.length > 0
    ? `<select class="voice-select upd-branch-select" data-update-branch-select aria-label="Remote branches" ${active ? 'disabled' : ''}>
        <option value="">Pick a remote branch (${view.branches.length})…</option>
        ${view.branches.map((b) => `<option value="${esc(b.name)}" ${b.name === branch ? 'selected' : ''}>${esc(b.name)} (${esc(b.short_sha)})</option>`).join('')}
      </select>`
    : '';

  const branchControls = mode === 'branch'
    ? `<div class="set-row is-stack">
        <div class="set-text"><span class="set-label">Branch</span><span class="set-hint">Default is <code>main</code>. Type any branch name or fetch the list from GitHub.</span></div>
        <form class="inline-form" data-form="updateBranch">
          <label class="field"><span class="sr-only">Branch name</span><input name="branch" type="text" list="updBranchList" value="${esc(branch)}" placeholder="main" spellcheck="false" autocomplete="off" aria-label="Branch name" ${active ? 'disabled' : ''} /></label>
          <datalist id="updBranchList">${datalistOptions}</datalist>
          <button class="chip-btn" type="submit" ${active ? 'disabled' : ''}>Use branch</button>
          <button class="chip-btn" type="button" data-action="listUpdateBranches" ${active || view.loadingBranches ? 'disabled' : ''}>${view.loadingBranches ? '<i class="an-spin"></i>' : icons.gitBranch(14)}<span>${view.loadingBranches ? 'Loading…' : 'List branches'}</span></button>
        </form>
        ${branchDropdown}
      </div>
      ${prereqsHtml(status?.prerequisites ?? null)}`
    : '';

  let primaryBtn = '';
  if (!active && jobPhase === 'ready_to_install') {
    primaryBtn = `<button class="chip-btn" type="button" data-action="installUpdate" data-primary>${icons.download(14)}<span>Install &amp; close OpenPly</span></button>`;
  } else if (!active) {
    if (mode === 'releases') {
      if (matchedCheck?.status === 'update_available' && matchedCheck.release?.asset_url) {
        primaryBtn = `<button class="chip-btn" type="button" data-action="startUpdate" data-primary>${icons.download(14)}<span>Download ${esc(matchedCheck.release.tag)}</span></button>`;
      }
    } else {
      const prereqsBlocked = status?.prerequisites?.ready === false;
      const isAvail = matchedCheck?.status === 'update_available';
      const label = isAvail ? `Build & prepare ${branch}` : `Build ${branch}`;
      primaryBtn = `<button class="chip-btn" type="button" data-action="startUpdate" ${isAvail ? 'data-primary' : ''} ${prereqsBlocked ? 'disabled' : ''}>${icons.download(14)}<span>${esc(label)}</span></button>`;
    }
  }

  const cancelBtn = isUpdateJobActive(jobPhase) && jobPhase !== 'launching'
    ? `<button class="chip-btn" type="button" data-action="cancelUpdate">Cancel</button>`
    : '';

  const checkBtn = `<button class="chip-btn" type="button" data-action="checkUpdates" ${active ? 'disabled' : ''}>${view.checking ? '<i class="an-spin"></i>' : icons.retry(14)}<span>${view.checking ? 'Checking…' : 'Check for updates'}</span></button>`;

  const errHtml = view.error
    ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(view.error)}</span></p>`
    : '';
  const msgHtml = view.msg
    ? `<p class="set-msg ${view.msg.ok ? 'is-ok' : 'is-warn'}" role="${view.msg.ok ? 'status' : 'alert'}">${view.msg.ok ? icons.check(15) : icons.warn(15)}<span>${esc(view.msg.text)}</span></p>`
    : '';

  const effectiveDir = status?.effective_build_dir ?? settings.update_build_dir ?? '';

  return `<section>
    <h3>Updates</h3>
    <p class="set-hint pad">Update OpenPly without manually reinstalling. Choose a release or build from a branch. You decide when to install and close OpenPly.</p>
    ${buildCardHtml(status, view.checking, mode, branch, view.error)}
    <div class="set-row is-stack">
      <div class="set-text"><span class="set-label">Update source</span><span class="set-hint">${esc(modeHint)}</span></div>
      ${modeSeg}
    </div>
    ${branchControls}
    ${matchedCheck ? `<p class="set-hint pad">Last checked ${esc(formatDateTime(matchedCheck.checked_at_ms))}</p>` : ''}
    ${!active && jobPhase !== 'ready_to_install' ? checkSummaryHtml(check, mode, branch) : ''}
    ${!job && status?.job.phase === 'ready_to_install' ? `<p class="set-hint pad">A different installer is ready (${esc(status.job.target_label ?? 'previous update')}). Starting another update will replace it.</p>` : ''}
    ${jobHtml(job)}
    ${errHtml}
    ${msgHtml}
    <div class="btn-row upd-actions">${checkBtn}${primaryBtn}${cancelBtn}</div>
    <div class="set-row">
      <div class="set-text"><span class="set-label">Check for updates on startup</span><span class="set-hint">Off by default. When on, OpenPly checks your chosen source once on launch and marks Settings if an update is available. Nothing is downloaded or built until you start it.</span></div>
      <button class="switch" role="switch" aria-checked="${startupOn}" aria-label="Check for updates on startup" data-action="toggleSetting" data-key="update_check_on_startup"><span class="switch-track"><span class="switch-thumb"></span></span></button>
    </div>
    <details class="upd-adv" ${view.advancedOpen ? 'open' : ''}>
      <summary>Build folder &amp; GitHub token</summary>
      <div class="set-row is-stack">
        <div class="set-text"><span class="set-label">Managed build folder</span><span class="set-hint">Branch mode keeps a clean shallow checkout and incremental Cargo/npm cache here so updates rebuild faster. Leave empty for OpenPly’s data folder.</span></div>
        <form class="inline-form" data-form="updateBuildDir">
          <label class="field"><span class="sr-only">Build folder</span><input name="build_dir" type="text" value="${esc(settings.update_build_dir ?? '')}" placeholder="${esc(status?.default_build_dir || 'Default app data folder')}" spellcheck="false" autocomplete="off" aria-label="Build folder" ${active ? 'disabled' : ''} /></label>
          <button class="chip-btn" type="submit" ${active ? 'disabled' : ''}>Use this folder</button>
          <button class="chip-btn" type="button" data-action="clearUpdateBuildDir" ${!settings.update_build_dir || active ? 'disabled' : ''}>Use default</button>
        </form>
        ${effectiveDir ? `<span class="set-hint">Current folder: <code>${esc(effectiveDir)}</code></span>` : ''}
      </div>
      <div class="set-row is-stack">
        <div class="set-text"><span class="set-label">GitHub token (optional)</span><span class="set-hint">Only needed to check or download GitHub Releases from a private repository (or show commit messages in Branch mode on a private repo). Branch mode itself uses your local git credentials.</span></div>
        <form class="inline-form" data-form="updateToken">
          <label class="field"><span class="sr-only">GitHub token</span><input name="token" type="password" value="" placeholder="${hasToken ? 'Token saved (enter a new one to replace)' : 'ghp_… or github_pat_…'}" spellcheck="false" autocomplete="off" aria-label="GitHub token" /></label>
          <button class="chip-btn" type="submit">Save token</button>
          <button class="chip-btn" type="button" data-action="clearUpdateToken" ${hasToken ? '' : 'disabled'}>Clear</button>
        </form>
      </div>
    </details>
  </section>`;
}
