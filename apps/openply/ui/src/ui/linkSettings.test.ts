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

describe('Settings → Ply Link (WIP)', () => {
  it('renders a WIP, disabled section with no OpenSkak references before status loads', () => {
    const html = linkSection(emptyLinkState());
    expect(html).toContain('aria-disabled="true"');
    expect(html).toContain('lb-badge is-wip">WIP');
    expect(html).toContain('Work in progress');
    expect(html).not.toMatch(/openskak/i);
    expect(html).not.toContain('data-action="toggleLinkBrowser"');
  });

  it('lists Firefox, Chrome, Edge and Brave greyed out with disabled controls', async () => {
    const src = new PreviewSource(5, 0);
    const html = linkSection(await stateWith(src));
    for (const browser of ['firefox', 'chrome', 'edge', 'brave']) {
      const row = rowOf(html, browser);
      expect(row, browser).toContain('lb-row is-wip');
      expect(row, browser).not.toContain('data-action="toggleLinkBrowser"');
      expect(row, browser).toMatch(/<button class="chip-btn"[^>]*disabled/);
    }
    expect(rowOf(html, 'chrome')).toContain('lb-badge is-muted">Not installed');
    expect(rowOf(html, 'brave')).toContain('lb-badge is-muted">Not detected');
    expect(rowOf(html, 'chromium')).toBe('');
    expect(html).toContain('installation is currently disabled');
    expect(html).toMatch(/<input id="linkExtId"[^>]*disabled/);
    expect(html).not.toMatch(/openskak/i);
  });

  it('shows existing registrations while keeping actions disabled', async () => {
    const src = new PreviewSource(5, 0);
    await src.installLinkHost('firefox');
    await src.installLinkHost('edge', ID);
    const html = linkSection(await stateWith(src));
    const edge = rowOf(html, 'edge');
    expect(edge).toContain('lb-badge is-muted">Connected');
    expect(edge).toContain('<span>Uninstall</span>');
    expect(edge).toMatch(/<button class="chip-btn"[^>]*disabled/);
    expect(edge).toContain(ID);
    expect(edge).toContain('HKCU\\Software\\Microsoft\\Edge\\NativeMessagingHosts\\openply_link');
    expect(html).toContain('in Firefox and Microsoft Edge');
    expect(html).toContain('controls are disabled');
  });

  it('shows manifest problems without enabling repair or removal', async () => {
    const src = new PreviewSource(5, 0);
    const state = await stateWith(src);
    state.report!.browsers[1] = { ...state.report!.browsers[1]!, problem: 'the host binary the manifest points at is missing' };
    const chrome = rowOf(linkSection(state), 'chrome');
    expect(chrome).toContain('lb-badge is-muted">Needs repair');
    expect(chrome).toContain('<span>Repair</span>');
    expect(chrome).not.toContain('data-action="uninstallLinkBrowser"');
    expect(chrome).toContain('the host binary the manifest points at is missing');
  });

  it('escapes typed extension ids and errors on the disabled field', async () => {
    const src = new PreviewSource(5, 0);
    const html = linkSection(await stateWith(src, { extensionId: '<b>*</b>', idError: 'Wildcards are not allowed.' }));
    expect(html).toContain('value="&lt;b&gt;*&lt;/b&gt;"');
    expect(html).toContain('aria-invalid="true"');
    expect(html).toContain('aria-describedby="linkExtIdHint linkExtIdErr"');
    expect(html).toContain('Wildcards are not allowed.');
    expect(html).not.toContain('<b>*</b>');
    expect(html).toMatch(/<input id="linkExtId"[^>]*disabled/);
  });

  it('displays a pinned id without referencing OpenSkak', async () => {
    const src = new PreviewSource(5, 0);
    const state = await stateWith(src);
    state.report = { ...state.report!, pinned_chromium_extension_id: ID };
    const html = linkSection(state);
    expect(html).toContain(`Configured extension ID <code>${ID}</code>`);
    expect(html).not.toMatch(/openskak/i);
  });
});
