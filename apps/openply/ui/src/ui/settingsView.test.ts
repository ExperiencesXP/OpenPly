import { describe, expect, it, vi } from 'vitest';
import { enginePathFieldsHtml, fillPickedPath } from './settingsView';

function fakeHost(value = '/typed/engine') {
  const input = {
    value,
    focused: false,
    focus() { this.focused = true; },
  };
  return {
    input,
    host: {
      querySelector: (selector: string) => selector === '[data-form="enginePath"] input' ? input : null,
    } as unknown as Pick<HTMLElement, 'querySelector'>,
  };
}

describe('Settings path fields', () => {
  const settings = { engine_path: null, engine_compare_path: '/opt/lc0' };

  it('keeps the typed path fields on their own when no desktop picker exists', () => {
    const html = enginePathFieldsHtml(settings, false, false);
    expect(html).toContain('data-form="enginePath"');
    expect(html).toContain('data-form="compareEnginePath"');
    expect(html).toContain('type="text"');
    expect(html).toContain('value="/opt/lc0"');
    expect(html).toContain('data-primary>Use this file</button>');
    expect(html).not.toContain('data-action="pickEngine"');
    expect(html).not.toContain('data-action="pickCompareEngine"');
  });

  it('shows Browse for each desktop path picker without replacing the Use this file step', () => {
    const html = enginePathFieldsHtml(settings, true, true);
    expect(html).toMatch(/data-action="pickEngine">Browse…<\/button>/);
    expect(html).toMatch(/data-action="pickCompareEngine">Browse…<\/button>/);
    expect(html).toContain('data-primary>Use this file</button>');
    expect(html).not.toMatch(/data-action="pick(?:Engine|CompareEngine)"[^>]*disabled/);
  });

  it('fills and focuses the field when a path is chosen, without saving it', async () => {
    const { host, input } = fakeHost();
    const pick = vi.fn(async () => '/picked/stockfish');
    const onError = vi.fn();
    await fillPickedPath(host, '[data-form="enginePath"] input', pick, onError);
    expect(pick).toHaveBeenCalledTimes(1);
    expect(input.value).toBe('/picked/stockfish');
    expect(input.focused).toBe(true);
    expect(onError).not.toHaveBeenCalled();
  });

  it('leaves the typed path unchanged when the dialog is cancelled', async () => {
    const { host, input } = fakeHost('/typed/engine');
    const onError = vi.fn();
    await fillPickedPath(host, '[data-form="enginePath"] input', async () => null, onError);
    expect(input.value).toBe('/typed/engine');
    expect(input.focused).toBe(false);
    expect(onError).not.toHaveBeenCalled();
  });

  it('reports a failed dialog and leaves the typed path unchanged', async () => {
    const { host, input } = fakeHost('/typed/engine');
    const onError = vi.fn();
    await fillPickedPath(host, '[data-form="enginePath"] input', async () => { throw new Error('no dialog'); }, onError);
    expect(input.value).toBe('/typed/engine');
    expect(input.focused).toBe(false);
    expect(onError).toHaveBeenCalledTimes(1);
  });

  it('does nothing without a desktop picker', async () => {
    const { host, input } = fakeHost('/typed/engine');
    const onError = vi.fn();
    await fillPickedPath(host, '[data-form="enginePath"] input', undefined, onError);
    expect(input.value).toBe('/typed/engine');
    expect(onError).not.toHaveBeenCalled();
  });
});
