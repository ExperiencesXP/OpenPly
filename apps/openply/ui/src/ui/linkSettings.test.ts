import { afterEach, describe, expect, it } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { setLocale } from '../i18n';
import { emptyLinkState, linkSection, type LinkSectionState } from './linkSettings';

const ID = 'abcdefghijklmnopabcdefghijklmnop';

/** The `<li>` for one browser. */
function rowOf(html: string, browser: string): string {
  const match = new RegExp(`<li class="lb-row[^"]*" data-browser="${browser}">[\\s\\S]*?</li>`).exec(html);
  return match?.[0] ?? '';
}

async function stateWith(src: PreviewSource, over: Partial<LinkSectionState> = {}): Promise<LinkSectionState> {
  return { ...emptyLinkState(), report: await src.linkHostStatus(), ...over };
}

afterEach(() => setLocale('en'));

describe('Settings → Ply Link', () => {
  it('explains itself before the status loads, without controls', () => {
    const html = linkSection(emptyLinkState());
    expect(html).toContain('never looks at a game that is still being played');
    expect(html).not.toContain('data-action');
    expect(html).not.toContain('<input');
  });

  it('offers Install for every supported browser, detected or not', async () => {
    const html = linkSection(await stateWith(new PreviewSource(5, 0)));
    for (const browser of ['firefox', 'chrome', 'edge', 'brave']) {
      const row = rowOf(html, browser);
      expect(row, browser).toMatch(/data-action="installLinkBrowser"[^>]*data-primary/);
      expect(row, browser).not.toContain('disabled');
      expect(row, browser).not.toContain('data-action="uninstallLinkBrowser"');
    }
    expect(html).toContain('aria-label="Install (Ply Link, Firefox)"');
    expect(rowOf(html, 'chrome')).toContain('lb-badge is-idle">Not installed');
    expect(rowOf(html, 'brave')).toContain('lb-badge is-muted">Browser not found');
    expect(rowOf(html, 'chromium')).toBe('');
    expect(html).toContain('Not installed for any browser yet');
  });

  it('offers a connection check and Remove once installed', async () => {
    const src = new PreviewSource(5, 0);
    await src.installLinkHost('firefox');
    await src.installLinkHost('edge', ID);
    const html = linkSection(await stateWith(src));
    const edge = rowOf(html, 'edge');
    expect(edge).toContain('lb-badge is-ok">Installed');
    expect(edge).toContain('data-action="checkLinkBrowser"');
    expect(edge).toContain('data-action="uninstallLinkBrowser"');
    expect(edge).not.toContain('data-action="installLinkBrowser"');
    expect(edge).toContain(ID);
    expect(edge).toContain('HKCU\\Software\\Microsoft\\Edge\\NativeMessagingHosts\\openply_link');
    expect(html).toContain('Installed for Firefox and Microsoft Edge');
  });

  it('explains a broken registration and offers Repair and Remove', async () => {
    const state = await stateWith(new PreviewSource(5, 0));
    state.report!.browsers[1] = { ...state.report!.browsers[1]!, problem: 'program_missing' };
    const chrome = rowOf(linkSection(state), 'chrome');
    expect(chrome).toContain('lb-badge is-warn">Needs repair');
    expect(chrome).toContain('<span>Repair</span>');
    expect(chrome).toContain('data-action="uninstallLinkBrowser"');
    expect(chrome).toContain('no longer there');
    expect(chrome).not.toContain('program_missing');
  });

  it('shows the result of a check, with the cause, the system message and the fix', async () => {
    const src = new PreviewSource(5, 0);
    await src.installLinkHost('firefox');
    const failed = linkSection(await stateWith(src, { checks: { firefox: { browser: 'firefox', ok: false, code: 'start_failed', detail: 'denied <b>' } } }));
    expect(rowOf(failed, 'firefox')).toContain('refused to start the registered program. (denied &lt;b&gt;) Remove it and install it again.');
    const passed = linkSection(await stateWith(src, { checks: { firefox: await src.checkLinkHost('firefox') } }));
    expect(rowOf(passed, 'firefox')).toContain('OpenPly’s side works');
  });

  it('shows progress on the busy browser and disables the other buttons', async () => {
    const html = linkSection(await stateWith(new PreviewSource(5, 0), { busy: { browser: 'firefox', kind: 'install' } }));
    expect(rowOf(html, 'firefox')).toContain('Installing');
    expect(rowOf(html, 'firefox')).not.toContain('<button');
    expect(rowOf(html, 'chrome')).toMatch(/<button[^>]*disabled/);
  });

  it('escapes typed extension ids and errors', async () => {
    const html = linkSection(await stateWith(new PreviewSource(5, 0), { extensionId: '<b>*</b>', idError: 'Wildcards <i>.', error: 'Firefox: <u>' }));
    expect(html).toContain('value="&lt;b&gt;*&lt;/b&gt;"');
    expect(html).toContain('aria-invalid="true"');
    expect(html).toContain('aria-describedby="linkExtIdHint linkExtIdErr"');
    expect(html).not.toMatch(/<b>|<i>\.|<u>/);
  });

  it.each(['en', 'es', 'de'] as const)('never names another product (%s)', async (locale) => {
    setLocale(locale);
    const src = new PreviewSource(5, 0);
    await src.installLinkHost('chrome', ID);
    expect(linkSection(await stateWith(src))).not.toMatch(/skak|WIP/i);
  });
});
