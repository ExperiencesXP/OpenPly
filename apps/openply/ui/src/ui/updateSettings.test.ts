import { describe, expect, it } from 'vitest';
import type { UpdaterStatus } from '../data/appTypes';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import {
  formatBytes,
  isUpdateJobActive,
  updaterSection,
  validateBranchName,
  type UpdateSectionState,
} from './updateSettings';

function baseStatus(overrides: Partial<UpdaterStatus> = {}): UpdaterStatus {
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
    default_build_dir: 'C:\\Users\\me\\AppData\\Roaming\\OpenPly\\OpenPly\\data\\updater\\repo',
    effective_build_dir: 'C:\\Users\\me\\AppData\\Roaming\\OpenPly\\OpenPly\\data\\updater\\repo',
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
        { name: 'git', available: true, version: '2.47', path: 'git' },
        { name: 'node', available: true, version: '24.0', path: 'node' },
        { name: 'npm', available: true, version: '11.0', path: 'npm' },
        { name: 'cargo', available: true, version: '1.99.1', path: 'cargo' },
      ],
      missing: [],
    },
    ...overrides,
  };
}

function baseState(overrides: Partial<UpdateSectionState> = {}): UpdateSectionState {
  return {
    status: baseStatus(),
    branches: [],
    checking: false,
    loadingBranches: false,
    error: null,
    msg: null,
    advancedOpen: false,
    ...overrides,
  };
}

function settings(patch: Partial<ReviewSettings> = {}): ReviewSettings {
  return { ...DEFAULT_SETTINGS, ...patch };
}

describe('updateSettings', () => {
  it('defaults to Releases mode with startup check off', () => {
    const html = updaterSection(settings(), baseState());
    expect(html).toContain('OpenPly v0.1.0');
    expect(html).toContain('main · 5b8b12a');
    expect(html).toContain('data-action="setUpdateMode" data-value="releases" aria-pressed="true"');
    expect(html).toContain('data-action="setUpdateMode" data-value="branch" aria-pressed="false"');
    expect(html).not.toContain('data-form="updateBranch"');
    expect(html).toContain('aria-checked="false" aria-label="Check for updates on startup"');
    expect(html).not.toContain('data-key="update_allow_unprotected"');
  });

  it('shows hidden candidates only on the matching channel and escapes release tags', () => {
    const status = baseStatus({ last_check: {
      mode: 'releases', channel: 'stable', hidden_prerelease: 'v0.2.0-1<test>',
      checked_at_ms: 1700000000000, status: 'up_to_date', summary: 'Stable result',
      release: null, branch_info: null,
    } });
    const stable = updaterSection(settings(), baseState({ status }));
    expect(stable).toContain('aria-checked="false" aria-label="Include pre-releases"');
    expect(stable).toContain('v0.2.0-1&lt;test&gt;');
    const optedIn = updaterSection(settings({ update_channel: 'prerelease' }), baseState({ status }));
    expect(optedIn).toContain('aria-checked="true" aria-label="Include pre-releases"');
    expect(optedIn).not.toContain('Stable result');
    expect(optedIn).not.toContain('v0.2.0-1');
    expect(updaterSection(settings({ update_mode: 'branch' }), baseState({ status }))).not.toContain('togglePrereleases');
    status.job = { ...status.job, mode: 'releases', channel: 'prerelease', phase: 'ready_to_install', target_label: 'v0.2.0-1' };
    expect(updaterSection(settings(), baseState({ status }))).not.toContain('data-action="installUpdate"');
  });

  it('offers the unprotected-branch switch only in Branch mode, off by default', () => {
    const off = updaterSection(settings({ update_mode: 'branch' }), baseState());
    expect(off).toContain('aria-checked="false" aria-label="Allow unprotected branches" data-action="toggleSetting" data-key="update_allow_unprotected"');
    const on = updaterSection(settings({ update_mode: 'branch', update_allow_unprotected: true }), baseState());
    expect(on).toContain('aria-checked="true" aria-label="Allow unprotected branches"');
  });

  it('shows a helpful message and quick switch when no GitHub Releases exist yet', () => {
    const status = baseStatus({
      last_check: {
        mode: 'releases',
        checked_at_ms: 1700000000000,
        status: 'no_releases',
        summary: 'No releases have been published yet.',
        release: null,
        branch_info: null,
      },
    });
    const html = updaterSection(settings({ update_mode: 'releases' }), baseState({ status }));
    expect(html).toContain('No releases yet');
    expect(html).toContain('No releases have been published yet.');
    expect(html).toContain('Switch to Branch mode');
    expect(html).not.toContain('data-action="startUpdate"');
  });

  it('offers Download when a newer GitHub Release asset is available', () => {
    const status = baseStatus({
      last_check: {
        mode: 'releases',
        checked_at_ms: 1700000000000,
        status: 'update_available',
        summary: 'OpenPly v0.2.0 is available (installed: v0.1.0).',
        release: {
          tag: 'v0.2.0',
          version: '0.2.0',
          name: 'OpenPly v0.2.0',
          published_at: '2026-12-01T18:00:00Z',
          html_url: 'https://github.com/ExperiencesXP/OpenPly/releases/tag/v0.2.0',
          body: 'First release\n<fix>',
          prerelease: false,
          asset_name: 'OpenPly_0.2.0_x64-setup.exe',
          asset_url: 'https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/OpenPly_0.2.0_x64-setup.exe',
          asset_size: 42 * 1024 * 1024,
          checksum_url: 'https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/SHA256SUMS.txt',
        },
        branch_info: null,
      },
    });
    const html = updaterSection(settings({ update_mode: 'releases' }), baseState({ status }));
    expect(html).toContain('Update available');
    expect(html).toContain('OpenPly_0.2.0_x64-setup.exe (42.0 MB)');
    expect(html).toContain('Last checked');
    expect(html).toContain('Release notes');
    expect(html).toContain('First release<br>&lt;fix&gt;');
    expect(html).toContain('SHA-256 checksum available');
    expect(html).not.toContain('SHA-256 verified');
    expect(html).toContain('Download v0.2.0');

    status.job = { ...status.job, phase: 'ready_to_install', mode: 'releases', target_label: 'v0.1.5' };
    const newer = updaterSection(settings({ update_mode: 'releases' }), baseState({ status }));
    expect(newer).toContain('Download v0.2.0');
    expect(newer).not.toContain('data-action="installUpdate"');

    // No installer updates a portable copy: it gets a link to the releases instead.
    status.build.install_kind = 'portable';
    const portable = updaterSection(settings({ update_mode: 'releases' }), baseState({ status }));
    expect(portable).toContain('v0.2.0 is available. This is a portable copy');
    expect(portable).toContain('href="https://github.com/ExperiencesXP/OpenPly/releases" target="_blank"');
    expect(portable).not.toContain('data-action="startUpdate"');
  });

  it('explains unavailable installers without offering a download', () => {
    const status = baseStatus({
      last_check: {
        mode: 'releases', checked_at_ms: 1700000000000, status: 'asset_unavailable',
        summary: 'Missing checksum.', release: null, branch_info: null,
      },
    });
    const html = updaterSection(settings({ update_mode: 'releases' }), baseState({ status }));
    expect(html).toContain('Installer unavailable');
    expect(html).toContain('Missing checksum.');
    expect(html).not.toContain('data-action="startUpdate"');
  });

  it('lists remote branches and warns when build prerequisites are missing in Branch mode', () => {
    const status = baseStatus({
      prerequisites: {
        ready: false,
        tools: [
          { name: 'git', available: true, version: '2.47', path: 'git' },
          { name: 'cargo', available: false, version: null, path: null },
        ],
        missing: ['cargo'],
      },
    });
    const html = updaterSection(
      settings({ update_mode: 'branch', update_branch: 'feature/updater' }),
      baseState({
        status,
        branches: [
          { name: 'main', sha: '1'.repeat(40), short_sha: '1111111' },
          { name: 'feature/updater', sha: '2'.repeat(40), short_sha: '2222222' },
        ],
      }),
    );
    expect(html).toContain('data-update-branch-select');
    expect(html).toContain('feature/updater (2222222)');
    expect(html).toContain('Missing build tools required for Branch mode: <code>cargo</code>');
    expect(html).toMatch(/data-action="startUpdate"[^>]*disabled/);
  });

  it('renders determinate download progress and indeterminate build logs with Cancel', () => {
    const dlStatus = baseStatus({
      job: {
        phase: 'downloading',
        mode: 'releases',
        target_label: 'v0.2.0',
        step: 'Downloading OpenPly_0.2.0_x64-setup.exe',
        downloaded_bytes: 5 * 1024 * 1024,
        total_bytes: 20 * 1024 * 1024,
        installer_path: null,
        installer_kind: 'nsis',
        logs: [],
        error: null,
      },
    });
    const dlHtml = updaterSection(settings({ update_mode: 'releases' }), baseState({ status: dlStatus }));
    expect(dlHtml).toContain('aria-valuenow="25"');
    expect(dlHtml).toContain('5.0 MB of 20.0 MB (25%)');
    expect(dlHtml).toContain('data-action="cancelUpdate"');

    dlStatus.job.total_bytes = 0;
    const unknown = updaterSection(settings(), baseState({ status: dlStatus }));
    expect(unknown).toContain('5.0 MB downloaded');
    expect(unknown).toContain('is-indeterminate');
    expect(unknown).toContain('data-action="cancelUpdate"');

    const buildStatus = baseStatus({
      job: {
        phase: 'building_app',
        mode: 'branch',
        target_label: 'main @ abc1234',
        step: 'Building Windows installer…',
        downloaded_bytes: 0,
        total_bytes: 0,
        installer_path: null,
        installer_kind: 'nsis',
        logs: ['Compiling openply-app v0.1.0', 'Bundling NSIS installer'],
        error: null,
      },
    });
    const buildHtml = updaterSection(settings({ update_mode: 'branch' }), baseState({ status: buildStatus }));
    expect(buildHtml).toContain('Building app');
    expect(buildHtml).toContain('is-indeterminate');
    expect(buildHtml).toContain('Compiling openply-app v0.1.0');
    expect(buildHtml).toContain('data-action="cancelUpdate"');
  });

  it('shows Install & close OpenPly once the installer is staged', () => {
    const status = baseStatus({
      job: {
        phase: 'ready_to_install',
        mode: 'releases',
        target_label: 'v0.2.0',
        step: 'Ready to install.',
        downloaded_bytes: 0,
        total_bytes: 0,
        installer_path: 'C:\\Users\\me\\AppData\\Roaming\\OpenPly\\OpenPly\\data\\updater\\staged\\OpenPly_0.2.0_x64-setup.exe',
        installer_kind: 'nsis',
        logs: [],
        error: null,
      },
    });
    const html = updaterSection(settings(), baseState({ status }));
    expect(html).toContain('Ready to install');
    expect(html).toContain('data-action="installUpdate" data-primary');
    expect(html).toContain('OpenPly_0.2.0_x64-setup.exe');
    expect(html).toContain('the installer can apply the update');
  });

  it('says that a .deb package is installed by hand', () => {
    const status = baseStatus({
      job: { ...baseStatus({}).job, phase: 'ready_to_install', mode: 'releases', installer_path: '/tmp/openply.deb', installer_kind: 'deb' },
    });
    const html = updaterSection(settings(), baseState({ status }));
    expect(html).toContain('open the folder with the package');
    expect(html).not.toContain('the installer can apply the update');
  });

  it('only offers the staged installer for the selected source and branch', () => {
    const status = baseStatus();
    status.job = { ...status.job, phase: 'ready_to_install', mode: 'branch', target_label: 'main @ abc1234' };
    const view = baseState({ status });
    const other = updaterSection(settings({ update_mode: 'branch', update_branch: 'dev' }), view);
    expect(other).not.toContain('data-action="installUpdate"');
    expect(other).toContain('Build dev');
    const releases = settings({ update_mode: 'releases' });
    expect(updaterSection(releases, view)).not.toContain('data-action="installUpdate"');
    status.job = { ...status.job, mode: 'releases', target_label: 'v0.2.0' };
    expect(updaterSection(releases, view)).toContain('SHA-256 verified');
    expect(updaterSection(releases, { ...view, checking: true })).not.toContain('data-action="installUpdate"');
  });

  it('validates git branch names safely', () => {
    expect(validateBranchName('main')).toEqual({ ok: true, branch: 'main' });
    expect(validateBranchName('  coach/explain-pins  ')).toEqual({ ok: true, branch: 'coach/explain-pins' });
    expect(validateBranchName('').ok).toBe(false);
    expect(validateBranchName('--upload-pack=bad').ok).toBe(false);
    expect(validateBranchName('a..b').ok).toBe(false);
    expect(validateBranchName('bad branch').ok).toBe(false);
    expect(validateBranchName('foo@{1}').ok).toBe(false);
    expect(validateBranchName('foo.lock').ok).toBe(false);
  });

  it('shows the build folder Browse button only on desktop and disables it while updating', () => {
    const preview = updaterSection(settings(), baseState());
    expect(preview).not.toContain('data-action="pickUpdateBuildDir"');

    const desktop = updaterSection(settings(), baseState(), true);
    expect(desktop).toContain('data-action="pickUpdateBuildDir"');
    expect(desktop).toContain('Browse…');
    expect(desktop).not.toMatch(/data-action="pickUpdateBuildDir"[^>]*disabled/);

    const busy = updaterSection(settings(), baseState({ checking: true }), true);
    expect(busy).toMatch(/data-action="pickUpdateBuildDir"[^>]*disabled/);
  });

  it('formats byte sizes and identifies active phases', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1536)).toBe('1.5 KB');
    expect(formatBytes(3.5 * 1024 * 1024)).toBe('3.5 MB');
    expect(isUpdateJobActive('building_app')).toBe(true);
    expect(isUpdateJobActive('downloading')).toBe(true);
    expect(isUpdateJobActive('ready_to_install')).toBe(false);
    expect(isUpdateJobActive('idle')).toBe(false);
  });
});
