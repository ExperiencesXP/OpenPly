/**
 * Where Maia-2 ONNX weights are downloaded to and read from.
 *
 * Mirrors `apps/openply/ui/src/tts/store.ts`:
 * - Desktop (Tauri): downloads from pinned Hugging Face URLs with SHA-256 verification into
 *   `<data dir>/maia/` and serves via `openply-maia://localhost/<path>`.
 * - Browser preview: downloads with the exact same SHA-256 verification into Cache Storage.
 */
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { MAIA_CATALOG, findMaiaModel, type MaiaModel, type MaiaModelFile } from './catalog';
import type { MaiaFileSource } from './protocol';

export type MaiaDownloadPhase = 'idle' | 'downloading' | 'complete' | 'failed' | 'cancelled';

export interface MaiaDownload {
  model_id: string | null;
  phase: MaiaDownloadPhase;
  downloaded_bytes: number;
  total_bytes: number;
  file: string | null;
  error: string | null;
}

/** Mirrors `maia_models::MaiaModelsStatus` in the desktop shell. */
export interface MaiaModelsStatus {
  installed: string[];
  present_files: string[];
  download: MaiaDownload;
  disk_bytes: number;
  folder: string;
}

export interface MaiaModelStore {
  readonly kind: 'tauri' | 'browser';
  status(): Promise<MaiaModelsStatus>;
  download(id: string): Promise<MaiaModelsStatus>;
  cancel(): Promise<boolean>;
  delete(id: string): Promise<number>;
  source(): MaiaFileSource;
}

export const IDLE_MAIA_DOWNLOAD: MaiaDownload = {
  model_id: null,
  phase: 'idle',
  downloaded_bytes: 0,
  total_bytes: 0,
  file: null,
  error: null,
};

/* ------------------------------------------------------------------ desktop */

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

export class TauriMaiaStore implements MaiaModelStore {
  readonly kind = 'tauri';
  constructor(
    private readonly invoke: Invoke,
    private readonly base: string,
  ) {}

  status(): Promise<MaiaModelsStatus> {
    return this.invoke('maia_models_status');
  }
  download(id: string): Promise<MaiaModelsStatus> {
    return this.invoke('download_maia_model', { id });
  }
  cancel(): Promise<boolean> {
    return this.invoke('cancel_maia_download');
  }
  delete(id: string): Promise<number> {
    return this.invoke('delete_maia_model', { id });
  }
  source(): MaiaFileSource {
    return { kind: 'url', base: this.base };
  }
}

/* ------------------------------------------------------------------ browser */

export const BROWSER_MAIA_CACHE = 'openply-maia-v1';

async function sha256(buf: ArrayBuffer): Promise<string> {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', buf));
  return Array.from(digest, (b) => b.toString(16).padStart(2, '0')).join('');
}

function filesByPath(): Map<string, MaiaModelFile> {
  const m = new Map<string, MaiaModelFile>();
  for (const model of MAIA_CATALOG.models) for (const f of model.files) m.set(f.path, f);
  return m;
}

export class BrowserMaiaStore implements MaiaModelStore {
  readonly kind = 'browser';
  private dl: MaiaDownload = { ...IDLE_MAIA_DOWNLOAD };
  private abort: AbortController | null = null;

  constructor(
    private readonly fetchImpl: typeof fetch = (...a) => fetch(...a),
    private readonly cacheName = BROWSER_MAIA_CACHE,
  ) {}

  private async present(): Promise<Set<string>> {
    const byUrl = new Map([...filesByPath().values()].map((f) => [f.url, f.path]));
    const out = new Set<string>();
    try {
      const cache = await caches.open(this.cacheName);
      for (const req of await cache.keys()) {
        const path = byUrl.get(req.url);
        if (path) out.add(path);
      }
    } catch {
      /* no Cache Storage available */
    }
    return out;
  }

  async status(): Promise<MaiaModelsStatus> {
    const present = await this.present();
    const all = filesByPath();
    return {
      installed: MAIA_CATALOG.models.filter((m) => m.files.every((f) => present.has(f.path))).map((m) => m.id),
      present_files: [...present],
      download: { ...this.dl },
      disk_bytes: [...present].reduce((n, p) => n + (all.get(p)?.size ?? 0), 0),
      folder: 'this browser’s storage',
    };
  }

  async download(id: string): Promise<MaiaModelsStatus> {
    const model = findMaiaModel(id);
    if (!model) throw new Error(`unknown Maia model ${id}`);
    if (this.dl.phase === 'downloading') throw new Error('another Maia model is already downloading');
    const total = model.files.reduce((n, f) => n + f.size, 0);
    this.dl = { model_id: id, phase: 'downloading', downloaded_bytes: 0, total_bytes: total, file: null, error: null };
    this.abort = new AbortController();
    try {
      await this.fetchAll(model, this.abort.signal);
      this.dl = { ...this.dl, phase: 'complete', downloaded_bytes: total, file: null };
    } catch (e) {
      this.dl = {
        ...this.dl,
        phase: this.abort.signal.aborted ? 'cancelled' : 'failed',
        error: e instanceof Error ? e.message : String(e),
      };
      throw e;
    } finally {
      this.abort = null;
    }
    return this.status();
  }

  private async fetchAll(model: MaiaModel, signal: AbortSignal): Promise<void> {
    const cache = await caches.open(this.cacheName);
    const present = await this.present();
    let done = 0;
    for (const f of model.files) {
      if (present.has(f.path)) {
        done += f.size;
        this.dl = { ...this.dl, downloaded_bytes: done };
        continue;
      }
      this.dl = { ...this.dl, file: f.path };
      const res = await this.fetchImpl(f.url, { signal });
      if (!res.ok || !res.body) throw new Error(`${f.path}: ${res.status}`);
      const reader = res.body.getReader();
      const buf = new Uint8Array(f.size);
      let got = 0;
      for (;;) {
        const { done: end, value } = await reader.read();
        if (end) break;
        if (got + value.length > f.size) throw new Error(`${f.path} is larger than the catalogue says`);
        buf.set(value, got);
        got += value.length;
        this.dl = { ...this.dl, downloaded_bytes: done + got };
      }
      if (got !== f.size || (await sha256(buf.buffer)) !== f.sha256) {
        throw new Error(`${f.path} did not match its checksum and was discarded`);
      }
      await cache.put(
        f.url,
        new Response(buf, { headers: { 'Content-Type': 'application/octet-stream', 'Content-Length': String(f.size) } }),
      );
      done += f.size;
      this.dl = { ...this.dl, downloaded_bytes: done };
    }
  }

  async cancel(): Promise<boolean> {
    const active = this.dl.phase === 'downloading';
    this.abort?.abort();
    return active;
  }

  async delete(id: string): Promise<number> {
    const model = findMaiaModel(id);
    if (!model) return 0;
    const st = await this.status();
    const keep = new Set<string>();
    for (const other of st.installed) {
      if (other !== id) for (const f of findMaiaModel(other)?.files ?? []) keep.add(f.path);
    }
    const cache = await caches.open(this.cacheName);
    let freed = 0;
    for (const f of model.files) {
      if (keep.has(f.path)) continue;
      if (await cache.delete(f.url)) freed += f.size;
    }
    if (this.dl.model_id === id) this.dl = { ...IDLE_MAIA_DOWNLOAD };
    return freed;
  }

  source(): MaiaFileSource {
    return { kind: 'cache', cacheName: this.cacheName };
  }
}

export function createMaiaStore(): MaiaModelStore {
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    return new TauriMaiaStore(invoke as Invoke, convertFileSrc('', 'openply-maia'));
  }
  return new BrowserMaiaStore();
}
