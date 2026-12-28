import { describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { backupSection, emptyBackupState } from './backupSettings';
import { showUpgradeNotice, upgradeNoticeHtml } from './upgradeNotice';

const noCopies = { upgrade_copies: [], upgrade_notice: null };
const copy = {
  name: 'openply-before-upgrade-v16-20261220-153005.sqlite',
  path: '/data/<i>/openply-before-upgrade-v16-20261220-153005.sqlite',
  bytes: 409 * 1024 * 1024,
  made_ms: Date.UTC(2026, 11, 20, 15, 30, 5),
  schema_version: 16,
};

describe('backupSection', () => {
  it('points to the desktop app when backups are unavailable', () => {
    const html = backupSection(emptyBackupState(), false, true);
    expect(html).toContain('Backups are available in the desktop app.');
    expect(html).not.toContain('data-action="backupArchive"');
  });

  it('offers backup and restore, preferences and says keys are never included', () => {
    const inKeychain = backupSection(emptyBackupState(), true, true);
    expect(inKeychain).toContain('data-action="backupArchive"');
    expect(inKeychain).toContain('data-action="restoreArchive"');
    expect(inKeychain).toContain('data-backup-prefs checked');
    expect(inKeychain).toContain('Include my preferences');
    expect(inKeychain).toContain('never included in backups');
    expect(inKeychain).toContain('Copies made before an upgrade may still contain keys');
    const inArchive = backupSection(emptyBackupState(), true, false);
    expect(inArchive).toContain('never included in backups, even without a system keychain');
    const without = backupSection({ ...emptyBackupState(), includePreferences: false }, true, true);
    expect(without).not.toContain('data-backup-prefs checked');
  });

  it('offers a restart while a restore waits for the next start and says what happens to preferences', () => {
    const state = {
      ...emptyBackupState(),
      status: {
        restore_pending: { schema_version: 14, games: 1, has_preferences: true },
        restore_preferences: true,
        last_restore: null,
        ...noCopies,
      },
    };
    const html = backupSection(state, true, true);
    expect(html).toContain('A backup with 1 game will be restored the next time OpenPly starts.');
    expect(html).toContain('The preferences in the backup will be used.');
    expect(html).toContain('data-action="restartApp"');
    expect(html).toContain('data-action="cancelRestore"');
    const kept = backupSection({ ...state, status: { ...state.status, restore_preferences: false } }, true, true);
    expect(kept).toContain('Your current preferences will be kept.');
  });

  it('reports whether the restored backup preferences were used and whether an engine must be chosen', () => {
    const html = backupSection({
      ...emptyBackupState(),
      status: {
        restore_pending: null,
        last_restore: {
          ok: true, at_ms: 1, games: 3, safety_copy: null, error: null,
          preferences: true, engine_choice_needed: true,
        },
        ...noCopies,
      },
    }, true, true);
    expect(html).toContain('The preferences from the backup were used.');
    expect(html).toContain('The backup’s engine program was not enabled.');
    const kept = backupSection({
      ...emptyBackupState(),
      status: {
        restore_pending: null,
        last_restore: { ok: true, at_ms: 1, games: 3, safety_copy: null, error: null, preferences: false },
        ...noCopies,
      },
    }, true, true);
    expect(kept).toContain('Your current preferences were kept.');
    expect(kept).not.toContain('engine program was not enabled');
  });

  it('reports the last restore until it is dismissed, escaping what the shell sent', () => {
    const restored = backupSection({
      ...emptyBackupState(),
      status: {
        restore_pending: null,
        last_restore: { ok: true, at_ms: 1, games: 12, safety_copy: '/data/openply-before-restore-1.sqlite', error: null },
        ...noCopies,
      },
    }, true, true);
    expect(restored).toContain('Restored a backup with 12 games.');
    expect(restored).toContain('/data/openply-before-restore-1.sqlite');
    expect(restored).toContain('data-action="dismissRestoreResult"');

    const failed = backupSection({
      ...emptyBackupState(),
      status: {
        restore_pending: null,
        last_restore: { ok: false, at_ms: 1, games: null, safety_copy: null, error: '<b>disk full</b>' },
        ...noCopies,
      },
    }, true, true);
    expect(failed).toContain('your archive was not changed: &lt;b&gt;disk full&lt;/b&gt;');
    expect(failed).not.toContain('<b>disk full</b>');
  });

  it('does not claim that an interrupted restore left the archive unchanged', () => {
    const html = backupSection({
      ...emptyBackupState(),
      status: {
        restore_pending: null,
        last_restore: { ok: false, at_ms: 1, games: null, safety_copy: null, error: null },
        ...noCopies,
      },
    }, true, true);
    expect(html).toContain('The backup may already have been applied.');
    expect(html).not.toContain('your archive was not changed');
  });

  it('disables every action while one runs', () => {
    const html = backupSection({ ...emptyBackupState(), busy: 'backup' }, true, true);
    expect(html).toMatch(/data-action="backupArchive" disabled/);
    expect(html).toMatch(/data-action="restoreArchive" disabled/);
    expect(html).toContain('an-spin');
  });

  it('lists the copies from before an update, how to go back, and how to delete them', () => {
    const status = { restore_pending: null, last_restore: null, upgrade_copies: [copy], upgrade_notice: null };
    const html = backupSection({ ...emptyBackupState(), status }, true, true);
    expect(html).toContain('409.0 MB');
    expect(html).toContain('/data/&lt;i&gt;/openply-before-upgrade-v16-20261220-153005.sqlite');
    expect(html).toContain('In /data/&lt;i&gt;, move openply.sqlite');
    expect(html).toContain(`data-action="deleteUpgradeCopy" data-name="${copy.name}"`);
    expect(backupSection({ ...emptyBackupState(), status: { ...status, upgrade_copies: [] } }, true, true)).not.toContain('deleteUpgradeCopy');
  });
});

describe('the notice after an upgrade', () => {
  it('names the copy, the way back and where to delete it, and escapes the path', () => {
    const html = upgradeNoticeHtml(copy);
    expect(html).toContain('A copy of your archive was kept');
    expect(html).toContain(`<b>/data/&lt;i&gt;/${copy.name}</b>`);
    expect(html).toContain('openply.sqlite-wal');
    expect(html).toContain('until you delete it in Settings → Backup and restore');
    expect(html).not.toContain('<i>/');
  });

  it('stays away when there is nothing new to say', async () => {
    const open = vi.fn();
    await showUpgradeNotice({} as AppSource, open);
    await showUpgradeNotice({ archiveBackupStatus: async () => ({ restore_pending: null, restore_preferences: null, last_restore: null, upgrade_copies: [copy], upgrade_notice: null }) } as unknown as AppSource, open);
    expect(open).not.toHaveBeenCalled();
  });
});
