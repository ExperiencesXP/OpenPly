import { describe, expect, it, vi } from 'vitest';
import type { AppSource, WatchedPgnStatus } from '../data/appTypes';
import { mountWatchedFolder } from './watchedFolder';

type Listener = (event?: Event) => unknown;

function fakeEl(initial: { hidden?: boolean; value?: string } = {}) {
  const listeners = new Map<string, Listener[]>();
  return {
    hidden: initial.hidden ?? false,
    disabled: false,
    value: initial.value ?? '',
    textContent: '',
    focused: false,
    addEventListener: (name: string, fn: Listener) => {
      const list = listeners.get(name) ?? [];
      list.push(fn);
      listeners.set(name, list);
    },
    removeEventListener: (name: string, fn: Listener) => {
      listeners.set(name, (listeners.get(name) ?? []).filter((item) => item !== fn));
    },
    focus: function () { this.focused = true; },
    async fire(name: string) {
      for (const fn of listeners.get(name) ?? []) await fn({ preventDefault() {} } as Event);
    },
  };
}

function fakeHost() {
  const input = fakeEl({ value: '/existing/games' });
  const browse = fakeEl();
  const submit = fakeEl();
  const stop = fakeEl();
  const status = fakeEl();
  const alert = fakeEl({ hidden: true });
  const form = {
    ...fakeEl(),
    elements: { namedItem: (name: string) => (name === 'folder' ? input : null) },
    querySelector: (selector: string) => {
      if (selector === '[data-browse-folder]') return host.innerHTML.includes('data-browse-folder') ? browse : null;
      if (selector === '[type="submit"]') return submit;
      if (selector === '[data-stop-watch]') return stop;
      return null;
    },
  };
  const host = {
    innerHTML: '',
    hidden: false,
    querySelector: (selector: string) => {
      if (selector === 'form') return form;
      if (selector === '[role="status"]') return status;
      if (selector === '[role="alert"]') return alert;
      return null;
    },
    querySelectorAll: () => [],
  };
  return { host, input, browse, submit, stop, status, alert };
}

function baseStatus(overrides: Partial<WatchedPgnStatus> = {}): WatchedPgnStatus {
  return {
    generation: 1,
    watching: false,
    folder: '/existing/games',
    last_import: null,
    error: null,
    ...overrides,
  };
}

function makeSource(pickWatchedPgnFolder?: () => Promise<string | null>) {
  const setWatchedPgnFolder = vi.fn(async (folder: string | null) => baseStatus({ watching: Boolean(folder), folder }));
  const source = {
    watchedPgnStatus: vi.fn(async () => baseStatus()),
    setWatchedPgnFolder,
    onWatchedPgnUpdate: vi.fn(async () => () => undefined),
    ...(pickWatchedPgnFolder ? { pickWatchedPgnFolder } : {}),
  } as unknown as AppSource;
  return { source, setWatchedPgnFolder };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('mountWatchedFolder browse button', () => {
  it('hides the Browse button when the source cannot open a folder dialog', async () => {
    const { host } = fakeHost();
    const { source } = makeSource();
    const dispose = mountWatchedFolder(host as unknown as HTMLElement, source);
    await flush();
    expect(host.innerHTML).not.toContain('data-browse-folder');
    dispose();
  });

  it('fills the field on Browse without starting to watch, and leaves it unchanged on cancel', async () => {
    const { host, input, browse, alert } = fakeHost();
    const pick = vi.fn<() => Promise<string | null>>()
      .mockResolvedValueOnce('/picked/pgns')
      .mockResolvedValueOnce(null);
    const { source, setWatchedPgnFolder } = makeSource(pick);
    const dispose = mountWatchedFolder(host as unknown as HTMLElement, source);
    await flush();

    expect(host.innerHTML).toContain('data-browse-folder');
    expect(host.innerHTML).toContain('data-i18n-text="engineInstall.browse"');

    await browse.fire('click');
    await flush();
    expect(input.value).toBe('/picked/pgns');
    expect(input.focused).toBe(true);
    expect(alert.hidden).toBe(true);
    expect(setWatchedPgnFolder).not.toHaveBeenCalled();

    await browse.fire('click');
    await flush();
    expect(input.value).toBe('/picked/pgns');
    expect(setWatchedPgnFolder).not.toHaveBeenCalled();
    dispose();
  });

  it('opens only one folder dialog at a time', async () => {
    const { host, browse } = fakeHost();
    let resolve!: (value: string | null) => void;
    const pick = vi.fn(() => new Promise<string | null>((done) => { resolve = done; }));
    const { source } = makeSource(pick);
    const dispose = mountWatchedFolder(host as unknown as HTMLElement, source);
    await flush();

    const first = browse.fire('click');
    await flush();
    expect(browse.disabled).toBe(true);
    await browse.fire('click');
    expect(pick).toHaveBeenCalledTimes(1);
    resolve(null);
    await first;
    await flush();
    expect(browse.disabled).toBe(false);
    dispose();
  });

  it('reports picker failures in the alert without overwriting the typed path', async () => {
    const { host, input, browse, alert } = fakeHost();
    const pick = vi.fn(async () => { throw new Error('boom'); });
    const { source, setWatchedPgnFolder } = makeSource(pick);
    const dispose = mountWatchedFolder(host as unknown as HTMLElement, source);
    await flush();

    input.value = '/typed/games';
    await browse.fire('click');
    await flush();
    expect(input.value).toBe('/typed/games');
    expect(alert.hidden).toBe(false);
    expect(alert.textContent).toContain('folder picker');
    expect(setWatchedPgnFolder).not.toHaveBeenCalled();
    dispose();
  });
});
