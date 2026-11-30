/**
 * Where voice model files are downloaded to and read from.
 *
 * In the desktop app the shell downloads them (pinned URL, size and sha256 from the catalogue) into
 * the data folder and serves them on the `openply-voice` scheme. In the browser preview the page
 * fetches them from Hugging Face itself, checks the same hashes, and keeps them in Cache Storage.
 * Either way the files are fetched once, when the user asks, and never again.
 */
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { CATALOG, findModel, type ModelFile, type VoiceModel } from './catalog';
import type { FileSource } from './protocol';

export type DownloadPhase = 'idle' | 'downloading' | 'complete' | 'failed' | 'cancelled';

export interface VoiceDownload {
  model_id: string | null;
  phase: DownloadPhase;
  downloaded_bytes: number;
  total_bytes: number;
  file: string | null;
  error: string | null;
}

/** Mirrors `voice_models::VoiceModelsStatus` in the desktop shell. */
export interface VoiceModelsStatus {
  installed: string[];
  present_files: string[];
  download: VoiceDownload;
  disk_bytes: number;
  folder: string;
}

export interface VoiceModelStore {
  readonly kind: 'tauri' | 'browser';
  status(): Promise<VoiceModelsStatus>;
  /** Resolves when the download ends; progress shows in `status()`. */
  download(id: string): Promise<VoiceModelsStatus>;
  cancel(): Promise<boolean>;
  delete(id: string): Promise<number>;
  /** How the speech worker reads the files. */
  source(): FileSource;
}

export const IDLE_DOWNLOAD: VoiceDownload = { model_id: null, phase: 'idle', downloaded_bytes: 0, total_bytes: 0, file: null, error: null };

/* ------------------------------------------------------------------ desktop */

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

export class TauriVoiceStore implements VoiceModelStore {
  readonly kind = 'tauri';
  constructor(
    private readonly invoke: Invoke,
    private readonly base: string,
  ) {}

  status(): Promise<VoiceModelsStatus> {
    return this.invoke('voice_models_status');
  }
  download(id: string): Promise<VoiceModelsStatus> {
    return this.invoke('download_voice_model', { id });
  }
  cancel(): Promise<boolean> {
    return this.invoke('cancel_voice_download');
  }
  delete(id: string): Promise<number> {
    return this.invoke('delete_voice_model', { id });
  }
  source(): FileSource {
    return { kind: 'url', base: this.base };
  }
}

/* ------------------------------------------------------------------ browser */

export const BROWSER_CACHE = 'openply-voices-v1';

async function sha256(buf: ArrayBuffer): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', buf));
  return Array.from(d, (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Every catalogue file by stored path (the same file can appear in several models). */
function filesByPath(): Map<string, ModelFile> {
  const m = new Map<string, ModelFile>();
  for (const model of CATALOG.models) for (const f of model.files) m.set(f.path, f);
  return m;
}

export class BrowserVoiceStore implements VoiceModelStore {
  readonly kind = 'browser';
  private dl: VoiceDownload = { ...IDLE_DOWNLOAD };
  private abort: AbortController | null = null;

  constructor(
    private readonly fetchImpl: typeof fetch = (...a) => fetch(...a),
    private readonly cacheName = BROWSER_CACHE,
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
      /* no Cache Storage (private window): nothing is installed */
    }
    return out;
  }

  async status(): Promise<VoiceModelsStatus> {
    const present = await this.present();
    const all = filesByPath();
    return {
      installed: CATALOG.models.filter((m) => m.files.every((f) => present.has(f.path))).map((m) => m.id),
      present_files: [...present],
      download: { ...this.dl },
      disk_bytes: [...present].reduce((n, p) => n + (all.get(p)?.size ?? 0), 0),
      folder: 'this browser’s storage',
    };
  }

  async download(id: string): Promise<VoiceModelsStatus> {
    const model = findModel(id);
    if (!model) throw new Error(`unknown voice model ${id}`);
    if (this.dl.phase === 'downloading') throw new Error('another voice is already downloading');
    const total = model.files.reduce((n, f) => n + f.size, 0);
    this.dl = { model_id: id, phase: 'downloading', downloaded_bytes: 0, total_bytes: total, file: null, error: null };
    this.abort = new AbortController();
    try {
      await this.checkQuota(model);
      await this.fetchAll(model, this.abort.signal);
      this.dl = { ...this.dl, phase: 'complete', downloaded_bytes: total, file: null };
    } catch (e) {
      this.dl = { ...this.dl, phase: this.abort.signal.aborted ? 'cancelled' : 'failed', error: e instanceof Error ? e.message : String(e) };
      throw e;
    } finally {
      this.abort = null;
    }
    return this.status();
  }

  /** Fail early, in words, when the browser will not hold the files (the desktop app has no such limit). */
  private async checkQuota(model: VoiceModel): Promise<void> {
    const storage = typeof navigator !== 'undefined' ? navigator.storage : undefined;
    if (!storage?.estimate) return;
    await storage.persist?.().catch(() => false);
    const { quota, usage } = await storage.estimate();
    const present = await this.present();
    const need = model.files.filter((f) => !present.has(f.path)).reduce((n, f) => n + f.size, 0);
    if (quota != null && need > quota - (usage ?? 0)) {
      throw new Error(`this browser allows ${Math.floor((quota - (usage ?? 0)) / 1e6)} MB of storage and this voice needs ${Math.ceil(need / 1e6)} MB; the desktop app keeps voices on disk instead`);
    }
  }

  private async fetchAll(model: VoiceModel, signal: AbortSignal): Promise<void> {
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
      if (got !== f.size || (await sha256(buf.buffer)) !== f.sha256) throw new Error(`${f.path} did not match its checksum and was discarded`);
      try {
        await cache.put(f.url, new Response(buf, { headers: { 'Content-Type': 'application/octet-stream', 'Content-Length': String(f.size) } }));
      } catch (e) {
        throw new Error(`the browser would not store ${f.path.split('/').pop()} (${Math.ceil(f.size / 1e6)} MB): ${e instanceof Error ? e.message : String(e)}`);
      }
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
    const model = findModel(id);
    if (!model) return 0;
    const st = await this.status();
    const keep = new Set<string>();
    for (const other of st.installed) if (other !== id) for (const f of findModel(other)?.files ?? []) keep.add(f.path);
    const cache = await caches.open(this.cacheName);
    let freed = 0;
    for (const f of model.files) {
      if (keep.has(f.path)) continue;
      if (await cache.delete(f.url)) freed += f.size;
    }
    if (this.dl.model_id === id) this.dl = { ...IDLE_DOWNLOAD };
    return freed;
  }

  source(): FileSource {
    return { kind: 'cache', cacheName: this.cacheName };
  }
}

/** The store for this build: the shell's when running inside the desktop app. */
export async function createVoiceStore(): Promise<VoiceModelStore> {
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    return new TauriVoiceStore(invoke as Invoke, convertFileSrc('', 'openply-voice'));
  }
  return new BrowserVoiceStore();
}
