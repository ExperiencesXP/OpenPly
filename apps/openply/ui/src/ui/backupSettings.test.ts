import { describe, expect, it } from 'vitest';
import { backupSection, emptyBackupState } from './backupSettings';

describe('backupSection', () => {
  it('points to the desktop app when backups are unavailable', () => {
    const html = backupSection(emptyBackupState(), false, true);
    expect(html).toContain('Backups are available in the desktop app.');
    expect(html).not.toContain('data-action="backupArchive"');
  });

  it('offers backup and restore, and says where saved keys live', () => {
    const inKeychain = backupSection(emptyBackupState(), true, true);
    expect(inKeychain).toContain('data-action="backupArchive"');
    expect(inKeychain).toContain('data-action="restoreArchive"');
    expect(inKeychain).toContain('stay in your system keychain and are not part of a backup');
    const inArchive = backupSection(emptyBackupState(), true, false);
    expect(inArchive).toContain('saved keys and tokens are part of a backup');
  });

  it('offers a restart while a restore waits for the next start', () => {
    const state = { ...emptyBackupState(), status: { restore_pending: { schema_version: 14, games: 1 }, last_restore: null } };
    const html = backupSection(state, true, true);
    expect(html).toContain('A backup with 1 game will be restored the next time OpenPly starts.');
    expect(html).toContain('data-action="restartApp"');
    expect(html).toContain('data-action="cancelRestore"');
  });

  it('reports the last restore until it is dismissed, escaping what the shell sent', () => {
    const restored = backupSection({
      ...emptyBackupState(),
      status: {
        restore_pending: null,
        last_restore: { ok: true, at_ms: 1, games: 12, safety_copy: '/data/openply-before-restore-1.sqlite', error: null },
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
      },
    }, true, true);
    expect(failed).toContain('your archive was not changed: &lt;b&gt;disk full&lt;/b&gt;');
    expect(failed).not.toContain('<b>disk full</b>');
  });

  it('disables every action while one runs', () => {
    const html = backupSection({ ...emptyBackupState(), busy: 'backup' }, true, true);
    expect(html).toMatch(/data-action="backupArchive" disabled/);
    expect(html).toMatch(/data-action="restoreArchive" disabled/);
    expect(html).toContain('an-spin');
  });
});
