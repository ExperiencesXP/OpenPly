import { describe, expect, it, vi } from 'vitest';
import type { EngineStatus, StockfishRelease } from '../data/appTypes';
import { EngineInstaller } from './engineInstall';

const base = 'https://github.com/official-stockfish/Stockfish/releases/download';
function release(version: string, id: string, extra: Partial<StockfishRelease> = {}): StockfishRelease {
  return {
    version,
    pinned: true,
    installed: null,
    builds: [{
      version, id, url: `${base}/sf_${version}/stockfish-${id}.tar`,
      member: `stockfish/stockfish-${id}`, archive_sha256: 'a'.repeat(64), binary_sha256: 'b'.repeat(64),
    }],
    ...extra,
  };
}
const releases = (): StockfishRelease[] => [
  release('20', 'linux-x86-64-universal', { pinned: false }),
  release('19', 'linux-x86-64-universal'),
  release('18', 'ubuntu-x86-64-avx2', { installed: '/managed_engines/stockfish-18-ubuntu-x86-64-avx2' }),
  release('17.1', 'ubuntu-x86-64-avx2'),
];
const status = (path: string, name = 'Stockfish 20'): EngineStatus => ({
  name, path, running: false, threads: 2, hash_mb: 512, candidates: [], active: null, queued: 0,
});

describe('one-click Stockfish setup', () => {
  it('leaves manual setup available in preview, older shells and on unsupported platforms', async () => {
    const installStockfish = vi.fn();
    for (const source of [{}, { installStockfish, stockfishReleases: async () => [] },
      { installStockfish, stockfishReleases: async () => [{ ...release('19', 'x'), builds: [] }] },
      { installStockfish, stockfishReleases: async () => { throw new Error('unknown command'); } }]) {
      const installer = new EngineInstaller(source, vi.fn());
      await installer.load();
      expect(installer.html()).toBe('');
      expect(installer.html('full')).toBe('');
      expect(await installer.install()).toBeNull();
    }
    expect(installStockfish).not.toHaveBeenCalled();
  });

  it('checks only on request, keeps the list on failure and reloads offline after install', async () => {
    const list = vi.fn(async (_check: boolean) => releases());
    const installer = new EngineInstaller({
      stockfishReleases: list, installStockfish: async () => status('/engine'),
    }, vi.fn());
    await installer.load();
    expect(installer.html()).not.toContain('data-check-stockfish');
    const check = installer.load(true);
    expect(installer.html('full')).toContain('Checking');
    await check;
    expect(installer.html('full')).toContain('No newer releases');
    list.mockRejectedValueOnce(new Error('offline'));
    await installer.load(true);
    expect(installer.html('full')).toContain('Could not check');
    await installer.install('20');
    expect(list.mock.calls).toEqual([[false], [true], [true], [false]]);
  });

  it('offers the newest release first, shows its source and stages, and prevents duplicate clicks', async () => {
    const renders: string[] = [];
    const installer: EngineInstaller = new EngineInstaller({
      stockfishReleases: async () => releases(),
      installStockfish: async (version, id, progress) => {
        expect([version, id]).toEqual(['20', 'linux-x86-64-universal']);
        progress({ phase: 'downloading', downloaded: 5, total: 10 });
        progress({ phase: 'verifying', downloaded: 10, total: 10 });
        progress({ phase: 'probing', downloaded: 10, total: 10 });
        return status('/managed_engines/stockfish-20-linux-x86-64-universal');
      },
    }, () => renders.push(installer.html()));
    await installer.load();
    const html = installer.html();
    expect(html).toContain('Install Stockfish 20 automatically');
    expect(html).toContain(`${base}/sf_20/stockfish-linux-x86-64-universal.tar`);
    expect(html).toContain('Other versions');
    expect(html).toMatch(/Stockfish 18<\/b><small>Installed<\/small>.*Switch/s);
    const pending = installer.install();
    expect(installer.html()).toContain('disabled');
    expect(await installer.install('19')).toBeNull();
    expect((await pending)?.name).toBe('Stockfish 20');
    expect(renders.join('')).toMatch(/Stockfish 20 · 50%.*Verifying SHA-256.*Checking the UCI/s);
  });

  it('installs or switches to any listed version and marks the one in use', async () => {
    let active = '/managed_engines/stockfish-18-ubuntu-x86-64-avx2';
    const installed = new Map<string, string>();
    const installStockfish = vi.fn(async (version: string, id: string) => {
      installed.set(version, `/managed_engines/stockfish-${version}-${id}`);
      return status(installed.get(version)!, `Stockfish ${version}`);
    });
    const stockfishReleases = async () => releases().map((r) => ({ ...r, installed: installed.get(r.version) ?? r.installed }));
    const installer = new EngineInstaller({ stockfishReleases, installStockfish }, vi.fn(), () => active);
    await installer.load();
    const full = installer.html('full');
    expect(full.match(/<li /g)).toHaveLength(4);
    expect(full).toMatch(/Stockfish 20<\/b><small>Latest · New release/);
    expect(full).toMatch(/Stockfish 18<\/b><\/span><span class="engine-version-state">In use/);
    expect(full).toMatch(/data-version="17.1"[^>]*>Install/);
    expect(full).not.toMatch(/data-version="18"/);

    expect(await installer.install('nonexistent')).toBeNull();
    const switched = await installer.install('17.1');
    expect(installStockfish).toHaveBeenLastCalledWith('17.1', 'ubuntu-x86-64-avx2', expect.any(Function));
    active = switched!.path!;
    expect(installer.html('full')).toMatch(/Stockfish 17.1<\/b><\/span><span class="engine-version-state">In use/);
    expect(installer.html('full')).toMatch(/data-version="18"[^>]*>Switch/);
  });

  it('escapes a rejection and allows a retry', async () => {
    const installer = new EngineInstaller({
      stockfishReleases: async () => releases(),
      installStockfish: vi.fn().mockRejectedValueOnce('<bad checksum>').mockResolvedValueOnce(status('/sf')),
    }, vi.fn());
    await installer.load();
    expect(await installer.install()).toBeNull();
    expect(installer.html()).toContain('&lt;bad checksum&gt;');
    expect(installer.html()).not.toContain('disabled');
    expect(await installer.install()).toEqual(status('/sf'));
    expect(installer.html()).not.toContain('alert');
  });
});
