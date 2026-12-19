import { describe, expect, it, vi } from 'vitest';
import type { EngineStatus, ManagedEngineBuild } from '../data/appTypes';
import { EngineInstaller } from './engineInstall';

const build: ManagedEngineBuild = {
  id: 'ubuntu-x86-64', url: 'https://github.com/official-stockfish/Stockfish/releases/download/sf_18/stockfish-ubuntu-x86-64.tar',
  member: 'stockfish/stockfish-ubuntu-x86-64', archive_sha256: 'a'.repeat(64), binary_sha256: 'b'.repeat(64),
};
const status: EngineStatus = {
  name: null, path: '/managed_engines/stockfish', running: false, threads: 2,
  hash_mb: 512, candidates: [], active: null, queued: 0,
};

describe('one-click Stockfish setup', () => {
  it('leaves manual setup available in preview, older shells and on unsupported platforms', async () => {
    const installStockfish = vi.fn();
    for (const source of [{}, { installStockfish, managedEngineBuilds: async () => [] },
      { installStockfish, managedEngineBuilds: async () => { throw new Error('unknown command'); } }]) {
      const installer = new EngineInstaller(source, vi.fn());
      await installer.load();
      expect(installer.html()).toBe('');
      expect(await installer.install()).toBeNull();
    }
    expect(installStockfish).not.toHaveBeenCalled();
  });

  it('shows the source and stages, prevents duplicate clicks and returns the active status', async () => {
    const renders: string[] = [];
    const installer: EngineInstaller = new EngineInstaller({
      managedEngineBuilds: async () => [build],
      installStockfish: async (id, progress) => {
        expect(id).toBe(build.id);
        progress({ phase: 'downloading', downloaded: 5, total: 10 });
        progress({ phase: 'verifying', downloaded: 10, total: 10 });
        progress({ phase: 'probing', downloaded: 10, total: 10 });
        return status;
      },
    }, () => renders.push(installer.html()));
    await installer.load();
    expect(installer.html()).toContain(build.url);
    expect(installer.html()).toContain('Install Stockfish automatically');
    const pending = installer.install();
    expect(installer.html()).toContain('disabled');
    expect(await installer.install()).toBeNull();
    expect(await pending).toEqual(status);
    expect(renders.join('')).toMatch(/50%.*Verifying SHA-256.*Checking the UCI/s);
  });

  it('escapes a rejection and allows a retry', async () => {
    const installer = new EngineInstaller({
      managedEngineBuilds: async () => [build],
      installStockfish: vi.fn().mockRejectedValueOnce('<bad checksum>').mockResolvedValueOnce(status),
    }, vi.fn());
    await installer.load();
    expect(await installer.install()).toBeNull();
    expect(installer.html()).toContain('&lt;bad checksum&gt;');
    expect(installer.html()).not.toContain('disabled');
    expect(await installer.install()).toEqual(status);
    expect(installer.html()).not.toContain('alert');
  });
});
