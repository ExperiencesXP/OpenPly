import { afterEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n';
import { DiagnosticsPanel } from './diagnosticsSettings';

const text = 'OpenPly diagnostics\nVersion: 0.2.0\n\nRecent warnings and errors:\n<b>none</b>\n';
const shell = { diagnosticsText: async () => text, openLogFolder: async () => undefined };

describe('DiagnosticsPanel', () => {
  afterEach(() => setLanguage('auto'));

  it('points to the desktop app elsewhere', () => {
    const html = new DiagnosticsPanel({}, vi.fn()).html();
    expect(html).toContain('available in the desktop app');
    expect(html).not.toContain('<button');
  });

  it('shows the text first and copies exactly that', async () => {
    const copy = vi.fn(async () => undefined);
    const changed = vi.fn();
    const source = { ...shell, diagnosticsText: vi.fn(shell.diagnosticsText) };
    const panel = new DiagnosticsPanel(source, changed, copy);
    expect(source.diagnosticsText).not.toHaveBeenCalled();
    expect(panel.html()).not.toContain('data-diag="copy"');
    await panel.run('copy');
    expect(copy).not.toHaveBeenCalled();

    await panel.run('show');
    expect(copy).not.toHaveBeenCalled();
    expect(changed).toHaveBeenLastCalledWith('[data-diag="copy"]');
    const html = panel.html();
    expect(html).toContain('&lt;b&gt;none&lt;/b&gt;');
    expect(html).not.toContain('<b>none');

    await panel.run('copy');
    expect(copy).toHaveBeenCalledExactlyOnceWith(text);
    expect(source.diagnosticsText).toHaveBeenCalledTimes(1);
    expect(panel.html()).toContain('role="status"');

    await panel.run('hide');
    expect(panel.html()).not.toContain('<pre');
  });

  it('says what went wrong, escaped', async () => {
    const fail = async () => { throw new Error('<i>no</i>'); };
    const panel = new DiagnosticsPanel({ diagnosticsText: fail, openLogFolder: fail }, vi.fn(), fail);
    for (const action of ['folder', 'show']) {
      await panel.run(action);
      expect(panel.html()).toContain('role="alert"');
      expect(panel.html()).toContain('&lt;i&gt;no&lt;/i&gt;');
    }
    const blocked = new DiagnosticsPanel(shell, vi.fn(), fail);
    await blocked.run('show');
    await blocked.run('copy');
    expect(blocked.html()).toContain('role="alert"');
    expect(blocked.html()).toContain('<pre');
  });

  it('is translated', () => {
    for (const [language, label] of [['de', 'Protokollordner öffnen'], ['es', 'Abrir la carpeta de registros']] as const) {
      setLanguage(language);
      expect(new DiagnosticsPanel(shell, vi.fn()).html()).toContain(label);
    }
  });
});
