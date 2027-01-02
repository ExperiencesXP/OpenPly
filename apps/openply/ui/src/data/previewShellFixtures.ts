import type {
  ArchiveCopyFailure,
  EngineStatus,
  GradingStatus,
  LinkBrowserId,
  LinkBrowserStatus,
  LinkHostReport,
  RemoteBranch,
  StockfishRelease,
  UpdateCheckResult,
  UpdaterStatus,
} from './appTypes';
import { LINK_BROWSERS } from '../logic/linkBrowsers';
import type { ReviewSettings, UpdateMode } from './types';
import type { WebPreferences } from './webPrefs';
import { PREVIEW_MAX_THREADS, previewParam } from './previewArchive';

export const PREVIEW_LINK_LABELS: Record<LinkBrowserId, string> = {
  firefox: 'Firefox',
  chrome: 'Google Chrome',
  edge: 'Microsoft Edge',
  brave: 'Brave',
  chromium: 'Chromium',
};

export const PREVIEW_BACKUP_KEY = 'openply.preview.backup.v1';
export const PREVIEW_RESTORE_KEY = 'openply.preview.restore.v1';
export const PREVIEW_RESTORE_RESULT_KEY = 'openply.preview.restore-result.v1';
export const PREVIEW_RESTORED_WEB_KEY = 'openply.preview.restored-web.v1';

/** Browser preview: the allow-listed part of a backup's preference block (no secrets or paths). */
export function previewPortableSettings(settings: ReviewSettings): Record<string, unknown> {
  const excluded = new Set([
    'engine_path', 'engine_compare_path', 'engine_syzygy_path', 'update_build_dir', 'update_allow_unprotected', 'coach_ai_ollama_url', 'coach_ai_base_url',
    'coach_ai_api_key', 'update_github_token', 'lichess_explorer_token', 'lichess_sync_token', 'has_lichess_sync_token', 'secrets_in_keychain',
  ]);
  return Object.fromEntries(Object.entries(settings).filter(([key]) => !excluded.has(key)));
}

export interface PreviewBackup {
  include: boolean;
  settings: Record<string, unknown>;
  web: WebPreferences;
}

export interface PreviewPendingRestore {
  backup: PreviewBackup;
  usePreferences: boolean | null;
}

export function previewEngineStatus(
  st: ReviewSettings,
  runningId: string | null,
  queuedCount: number,
  continuousActive = false,
): EngineStatus {
  const threads = st.engine_threads ?? 2;
  const configured = st.engine_path?.trim() || null;
  if (previewParam('engine') === 'missing' && !configured) {
    return {
      path: null,
      name: null,
      running: false,
      candidates: [],
      threads,
      max_threads: PREVIEW_MAX_THREADS,
      hash_mb: 512,
      syzygy_supported: false,
      syzygy_status: st.engine_syzygy_path?.trim() ? { state: 'missing' } : { state: 'unset' },
      uci_options: [],
      queued: queuedCount,
      active: null,
    };
  }
  const syzygy = st.engine_syzygy_path?.trim() || '';
  const syzygy_status = !syzygy
    ? { state: 'unset' as const }
    : /empty/i.test(syzygy)
      ? { state: 'empty' as const }
      : /missing/i.test(syzygy)
        ? { state: 'missing' as const }
        : { state: 'ready' as const, wdl_files: 145, dtz_files: 145 };
  return {
    path: configured ?? 'C:\\Chess\\stockfish\\stockfish-windows-x86-64-universal.exe',
    name: configured ? 'Stockfish (configured)' : 'Stockfish 19 (preview, not running)',
    // Like the real engine: the process stays up between games.
    running: true,
    candidates: [
      { path: 'C:\\Chess\\stockfish\\stockfish-windows-x86-64-universal.exe', name: 'Stockfish 19' },
      { path: 'C:\\Program Files\\Lichess\\stockfish.exe', name: 'Stockfish 18' },
    ],
    threads,
    max_threads: PREVIEW_MAX_THREADS,
    hash_mb: 512,
    syzygy_supported: true,
    syzygy_status,
    uci_options: [
      { kind: 'spin', name: 'SyzygyProbeDepth', default: 1, min: 1, max: 100, affects_eval: true },
      { kind: 'spin', name: 'SyzygyProbeLimit', default: 7, min: 0, max: 7, affects_eval: true },
      { kind: 'check', name: 'Syzygy50MoveRule', default: true, affects_eval: true },
      { kind: 'spin', name: 'Move Overhead', default: 10, min: 0, max: 5000, affects_eval: false },
    ],
    queued: queuedCount,
    active: runningId,
    continuous_active: continuousActive,
  };
}

export function previewStockfishReleases(): StockfishRelease[] {
  if (previewParam('engine') !== 'missing') return [];
  const build = (version: string) => ({
    version,
    id: `stockfish-windows-x86-64-avx2-${version}`,
    url: `https://github.com/official-stockfish/Stockfish/releases/download/sf_${version}/stockfish-windows-x86-64-avx2.zip`,
    member: 'stockfish/stockfish-windows-x86-64-avx2.exe',
    archive_sha256: '0'.repeat(64),
    binary_sha256: '0'.repeat(64),
  });
  return [
    { version: '17.1', pinned: true, builds: [build('17.1')], installed: null },
    { version: '17', pinned: true, builds: [build('17')], installed: null },
  ];
}

export function previewStartStatus(): ArchiveCopyFailure | null {
  const mode = previewParam('start');
  if (mode !== 'disk_full' && mode !== 'not_writable' && mode !== 'open_error') return null;
  return {
    reason: mode === 'not_writable' ? 'not_writable' : 'disk_full',
    folder: 'C:\\Users\\you\\AppData\\Roaming\\OpenPly',
    needed_bytes: mode === 'not_writable' ? null : 28_000_000,
    free_bytes: mode === 'not_writable' ? null : 12_000_000,
    missing_bytes: mode === 'not_writable' ? null : 16_000_000,
    detail: mode === 'not_writable'
      ? 'EACCES: permission denied creating backup file (preview)'
      : 'ENOSPC: no space left on device (preview)',
  };
}

/** The Windows layout the desktop shell reports, with Firefox, Chrome and Edge "detected". */
export function buildPreviewLinkReport(
  linkInstalled: ReadonlyMap<LinkBrowserId, string | null>,
  pinnedExtensionId: string,
): LinkHostReport {
  const base = 'C:\\Users\\you\\AppData\\Roaming\\OpenPly\\native-messaging';
  const vendor: Record<LinkBrowserId, string> = {
    firefox: 'Mozilla',
    chrome: 'Google\\Chrome',
    edge: 'Microsoft\\Edge',
    brave: 'BraveSoftware\\Brave-Browser',
    chromium: 'Chromium',
  };
  const browsers: LinkBrowserStatus[] = LINK_BROWSERS.map((browser) => {
    const installed = linkInstalled.has(browser);
    return {
      browser,
      label: PREVIEW_LINK_LABELS[browser],
      format: browser === 'firefox' ? 'firefox' : 'chromium',
      detected: browser === 'firefox' || browser === 'chrome' || browser === 'edge',
      installed,
      manifest_path: browser === 'firefox' ? `${base}\\openply_link.json` : `${base}\\${browser}\\openply_link.json`,
      registry_key: installed ? `HKCU\\Software\\${vendor[browser]}\\NativeMessagingHosts\\openply_link` : null,
      extension_id: linkInstalled.get(browser) ?? null,
      problem: null,
    };
  });
  const firefox = browsers[0]!;
  return {
    installed: firefox.installed,
    host: 'openply_link',
    manifest_path: firefox.manifest_path,
    registry_key: firefox.registry_key,
    browsers,
    pinned_chromium_extension_id: pinnedExtensionId,
  };
}

export function createInitialUpdaterState(): UpdaterStatus {
  return {
    build: {
      version: '0.1.0',
      git_sha: '5b8b12a000000000000000000000000000000000',
      git_short_sha: '5b8b12a',
      git_branch: 'main',
      git_commit_date: '2026-12-01T12:00:00Z',
      git_dirty: false,
      target_os: 'windows',
      target_arch: 'x86_64',
      install_kind: 'nsis',
    },
    repo: 'ExperiencesXP/OpenPly',
    default_build_dir: '%APPDATA%\\OpenPly\\OpenPly\\data\\updater\\repo',
    effective_build_dir: '%APPDATA%\\OpenPly\\OpenPly\\data\\updater\\repo',
    last_check: null,
    job: {
      phase: 'idle',
      mode: null,
      target_label: null,
      step: null,
      downloaded_bytes: 0,
      total_bytes: 0,
      installer_path: null,
      installer_kind: null,
      logs: [],
      error: null,
    },
    prerequisites: {
      ready: true,
      tools: [
        { name: 'git', available: true, version: 'git version 2.47.0', path: 'git' },
        { name: 'node', available: true, version: 'v24.0.0', path: 'node' },
        { name: 'npm', available: true, version: '11.0.0', path: 'npm' },
        { name: 'cargo', available: true, version: 'cargo 1.99.1', path: 'cargo' },
      ],
      missing: [],
    },
  };
}

export const PREVIEW_UPDATER_BRANCHES: RemoteBranch[] = [
  { name: 'main', sha: '5b8b12a000000000000000000000000000000000', short_sha: '5b8b12a' },
  { name: 'dev', sha: '9f42c11000000000000000000000000000000000', short_sha: '9f42c11' },
];

export function previewUpdaterCheck(
  updaterState: UpdaterStatus,
  s: ReviewSettings,
  mode?: UpdateMode,
  branch?: string,
): UpdateCheckResult {
  const effectiveMode = mode ?? s.update_mode ?? 'releases';
  const effectiveBranch = (branch ?? s.update_branch ?? 'main').trim() || 'main';
  if (effectiveMode === 'releases') {
    return {
      mode: 'releases',
      channel: s.update_channel ?? 'stable',
      checked_at_ms: Date.now(),
      status: 'no_releases',
      summary: 'No releases have been published yet. Switch to Branch mode to follow main or another branch.',
      release: null,
      branch_info: null,
    };
  }
  const same = effectiveBranch === updaterState.build.git_branch;
  return {
    mode: 'branch',
    checked_at_ms: Date.now(),
    status: same ? 'up_to_date' : 'update_available',
    summary: same
      ? `Up to date with ${effectiveBranch} (${updaterState.build.git_short_sha}).`
      : `Ready to switch to ${effectiveBranch} (9f42c11).`,
    release: null,
    branch_info: {
      branch: effectiveBranch,
      remote_sha: same ? '5b8b12a000000000000000000000000000000000' : '9f42c11000000000000000000000000000000000',
      remote_short_sha: same ? '5b8b12a' : '9f42c11',
      commit_message: same ? 'Latest commit on main' : `Preview commit on ${effectiveBranch}`,
      commit_date: '2026-12-01T12:00:00Z',
      commit_author: 'ExperiencesXP',
      commit_url: null,
    },
  };
}

/** The browser preview holds no archive graded under older rules unless `?grading_notice=1` is set. */
export function previewGradingStatus(): GradingStatus {
  if (previewParam('grading_notice') === '1') {
    return {
      current_version: '17',
      stale_count: 3,
      regradable_count: 3,
      oldest_version: '16',
      notes: [
        {
          version: 'openply-grading-17',
          title: 'Sharper tactical grades',
          highlights: ['Sharper tactical move grading for Great, Brilliant and Miss moves.'],
        },
      ],
      notice_seen: false,
    };
  }
  return { current_version: 'preview', stale_count: 0, regradable_count: 0, oldest_version: null, notes: [], notice_seen: true };
}
