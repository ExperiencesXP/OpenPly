import { afterEach, describe, expect, it } from 'vitest';
import type { AppSource, ArchiveCopyFailure } from '../data/appTypes';
import { setLanguage } from '../i18n';
import { copyFailureText, passStartGate, startGateHtml } from './startGate';

const MB = 1024 * 1024;
const full: ArchiveCopyFailure = {
  reason: 'disk_full',
  folder: '/data/<b>OpenPly</b>',
  needed_bytes: 116 * MB,
  free_bytes: 30 * MB,
  missing_bytes: 86 * MB,
  detail: 'database or disk is full',
};

afterEach(() => setLanguage('auto'));

describe('the start gate', () => {
  it('says why the copy failed and how much room is missing', () => {
    const text = copyFailureText(full);
    for (const part of ['116.0 MB', '30.0 MB is free', 'at least 86.0 MB', full.folder]) expect(text).toContain(part);
    expect(copyFailureText({ ...full, missing_bytes: null })).toContain('no room left');
    expect(copyFailureText({ ...full, reason: 'not_writable' })).toContain('cannot write to');
    expect(copyFailureText({ ...full, reason: 'other' })).toContain('failed');
    setLanguage('de');
    expect(copyFailureText(full)).toContain('mindestens 86.0 MB');
  });

  it('offers to try again, go on without a copy or quit, and escapes what the shell sent', () => {
    const html = startGateHtml({ failure: full, busy: null, error: null, touched: false });
    for (const action of ['try_again', 'without_copy', 'quit']) expect(html).toContain(`data-start="${action}"`);
    expect(html).toContain('Your archive has not been changed.');
    expect(html).toContain('you cannot go back');
    expect(html).toContain('database or disk is full');
    expect(html).not.toContain('<b>OpenPly</b>');
    expect(html).not.toContain('disabled');
  });

  it('allows only quitting while it works', () => {
    const html = startGateHtml({ failure: full, busy: 'try_again', error: null, touched: false });
    expect(html).toMatch(/data-start="try_again" disabled/);
    expect(html).toMatch(/data-start="without_copy" disabled/);
    expect(html).toMatch(/data-start="quit">/);
    expect(html).toContain('Copying your archive…');
  });

  it('does not call the archive unchanged once opening it was tried', () => {
    const failed = startGateHtml({ failure: full, busy: null, error: 'puzzle <archive>', touched: true });
    expect(failed).toContain('Your archive could not be opened');
    expect(failed).toContain('puzzle &lt;archive&gt;');
    expect(failed).toContain('data-start="try_again"');
    expect(failed).toContain('role="alert"');
    for (const gone of ['has not been changed', 'without_copy', 'could not be copied']) expect(failed).not.toContain(gone);
    const again = startGateHtml({ failure: full, busy: null, error: null, touched: true });
    expect(again).toContain('you cannot go back');
    expect(again).not.toContain('has not been changed');
  });

  it('lets the app start when there is nothing to ask', async () => {
    const host = {} as HTMLElement;
    await passStartGate(host, {} as AppSource);
    await passStartGate(host, { startStatus: async () => null } as unknown as AppSource);
  });
});
