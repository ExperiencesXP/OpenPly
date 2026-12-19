import { describe, expect, it } from 'vitest';
import { PreviewSource } from '../data/previewSource';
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

describe('Settings → Ply Link', () => {
  it('changes nothing before the registration is read', () => {
    const html = linkSection(emptyLinkState());
    expect(html).toContain('does not change anything on its own');
    expect(html).not.toContain('data-action="toggleLinkBrowser"');
  });

  it('lists Firefox, Chrome, Edge and Brave with their own Install buttons and badges', async () => {
    const src = new PreviewSource(5, 0);
    const html = linkSection(await stateWith(src));
    for (const browser of ['firefox', 'chrome', 'edge', 'brave']) {
      const row = rowOf(html, browser);
      expect(row, browser).toContain(`data-action="toggleLinkBrowser" data-browser="${browser}"`);
      expect(row).toContain('<span>Install</span>');
    }
    expect(rowOf(html, 'chrome')).toContain('lb-badge is-idle">Not installed');
    expect(rowOf(html, 'brave')).toContain('lb-badge is-muted">Not detected');
    expect(rowOf(html, 'chromium')).toBe('');
    expect(html).toContain('not registered in any browser');
    expect(html).toContain('id="linkExtId"');
  });

  it('shows each installed browser as connected with its own Uninstall button', async () => {
    const src = new PreviewSource(5, 0);
    await src.installLinkHost('firefox');
    await src.installLinkHost('edge', ID);
    const html = linkSection(await stateWith(src));
    const edge = rowOf(html, 'edge');
    expect(edge).toContain('lb-badge is-ok">Connected');
    expect(edge).toContain('<span>Uninstall</span>');
    expect(edge).toContain('aria-label="Uninstall Ply Link for Microsoft Edge"');
    expect(edge).toContain(ID);
    expect(edge).toContain('HKCU\\Software\\Microsoft\\Edge\\NativeMessagingHosts\\openply_link');
    expect(rowOf(html, 'firefox')).toContain('Connected');
    expect(rowOf(html, 'chrome')).toContain('Not installed');
    expect(html).toContain('in Firefox and Microsoft Edge');
  });

  it('offers repair and removal for a manifest that is present but broken', async () => {
    const src = new PreviewSource(5, 0);
    const state = await stateWith(src);
    state.report!.browsers[1] = { ...state.report!.browsers[1]!, problem: 'the host binary the manifest points at is missing' };
    const chrome = rowOf(linkSection(state), 'chrome');
    expect(chrome).toContain('lb-badge is-warn">Needs repair');
    expect(chrome).toContain('<span>Repair</span>');
    expect(chrome).toContain('data-action="uninstallLinkBrowser" data-browser="chrome"');
    expect(chrome).toContain('the host binary the manifest points at is missing');
  });

  it('shows a spinner on the busy browser and disables the other buttons', async () => {
    const src = new PreviewSource(5, 0);
    const html = linkSection(await stateWith(src, { busy: { browser: 'brave', kind: 'install' } }));
    expect(rowOf(html, 'brave')).toContain('Installing');
    expect(rowOf(html, 'brave')).not.toContain('<button class="chip-btn"');
    expect(rowOf(html, 'firefox')).toMatch(/<button class="chip-btn"[^>]*disabled/);
  });

  it('explains a bad extension id next to the field and escapes what was typed', async () => {
    const src = new PreviewSource(5, 0);
    const html = linkSection(await stateWith(src, { extensionId: '<b>*</b>', idError: 'Wildcards are not allowed.' }));
    expect(html).toContain('value="&lt;b&gt;*&lt;/b&gt;"');
    expect(html).toContain('aria-invalid="true"');
    expect(html).toContain('aria-describedby="linkExtIdHint linkExtIdErr"');
    expect(html).toContain('Wildcards are not allowed.');
    expect(html).not.toContain('<b>*</b>');
  });

  it('names the pinned id when the shell has one', async () => {
    const src = new PreviewSource(5, 0);
    const state = await stateWith(src);
    state.report = { ...state.report!, pinned_chromium_extension_id: ID };
    expect(linkSection(state)).toContain(`Uses the published OpenSkak ID <code>${ID}</code>`);
  });
});
