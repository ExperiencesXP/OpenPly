/**
 * Local Maia-2 ONNX client with automatic zero-download Stockfish Multi-PV softmax fallback.
 *
 * Exposes `predictHumanMoves(fen, targetElo)` so both Practice (human-like 800–2200 Elo opponent)
 * and Review (future human-likelihood grading enhancements) share a single local inference entry
 * point.
 */
import type { AppSource, HumanMovePrediction, PracticeMoveChoice } from '../data/appTypes';
import { DEFAULT_MAIA_MODEL_ID, findMaiaModel, maiaModelBytes } from './catalog';
import {
  DEFAULT_MIN_P,
  decodeLegalMoves,
  eloCategory,
  encodePosition,
  sampleHumanMove,
  type PolicyEvaluator,
} from './codec';
import type { MaiaWorkerRequest, MaiaWorkerResponse } from './protocol';
import {
  IDLE_MAIA_DOWNLOAD,
  createMaiaStore,
  type MaiaModelStore,
  type MaiaModelsStatus,
} from './store';

type RequestBody = MaiaWorkerRequest extends infer R ? (R extends MaiaWorkerRequest ? Omit<R, 'id'> : never) : never;
type Pending = { resolve: (r: MaiaWorkerResponse) => void; reject: (e: Error) => void };

export interface MaiaClientOptions {
  store?: MaiaModelStore | null;
  makeWorker?: () => Worker;
  /** Optional offline policy override (for unit tests without ONNX weights). */
  policy?: PolicyEvaluator | null;
  /** Prefer WebGPU when available. Defaults to false (WASM CPU is fast and reliable on all platforms). */
  gpu?: boolean;
}

export interface PredictOptions {
  opponentElo?: number;
  modelId?: string;
  /** Optional fallback AppSource when no Maia ONNX weights are installed. */
  fallbackSource?: AppSource | null;
}

export class MaiaClient {
  private worker: Worker | null = null;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private modelStatus: MaiaModelsStatus | null = null;
  private listeners: (() => void)[] = [];
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private readonly store: MaiaModelStore | null;
  private readonly makeWorker: () => Worker;
  private readonly policy: PolicyEvaluator | null;
  private readonly gpu: boolean;
  lastBackend: string | null = null;

  constructor(opts: MaiaClientOptions = {}) {
    this.store = opts.store !== undefined
      ? opts.store
      : typeof window !== 'undefined'
        ? createMaiaStore()
        : null;
    this.makeWorker = opts.makeWorker ?? (() => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }));
    this.policy = opts.policy ?? null;
    this.gpu = opts.gpu ?? false;
  }

  onChange(fn: () => void): () => void {
    this.listeners.push(fn);
    return () => {
      this.listeners = this.listeners.filter((item) => item !== fn);
    };
  }

  private emit(): void {
    for (const fn of this.listeners) fn();
  }

  get statusSnapshot(): MaiaModelsStatus | null {
    return this.modelStatus;
  }

  get storeKind(): 'tauri' | 'browser' | null {
    return this.store?.kind ?? null;
  }

  isInstalled(modelId = DEFAULT_MAIA_MODEL_ID): boolean {
    if (this.policy) return true;
    return this.modelStatus?.installed.includes(modelId) ?? false;
  }

  async refreshStatus(): Promise<MaiaModelsStatus | null> {
    if (!this.store) return null;
    try {
      this.modelStatus = await this.store.status();
      this.emit();
    } catch {
      /* ignore transient status errors */
    }
    return this.modelStatus;
  }

  async download(modelId = DEFAULT_MAIA_MODEL_ID): Promise<MaiaModelsStatus | null> {
    if (!this.store) return null;
    const model = findMaiaModel(modelId);
    this.modelStatus = {
      ...(this.modelStatus ?? { installed: [], present_files: [], disk_bytes: 0, folder: '' }),
      download: {
        ...IDLE_MAIA_DOWNLOAD,
        model_id: modelId,
        phase: 'downloading',
        total_bytes: model ? maiaModelBytes(model) : 0,
      },
    };
    this.emit();
    this.startPolling();
    try {
      this.modelStatus = await this.store.download(modelId);
      return this.modelStatus;
    } finally {
      this.stopPolling();
      await this.refreshStatus();
    }
  }

  async cancelDownload(): Promise<void> {
    await this.store?.cancel();
    await this.refreshStatus();
  }

  async deleteModel(modelId = DEFAULT_MAIA_MODEL_ID): Promise<void> {
    await this.unload();
    await this.store?.delete(modelId);
    await this.refreshStatus();
  }

  private startPolling(): void {
    this.stopPolling();
    this.pollTimer = setInterval(() => void this.refreshStatus(), 350);
  }

  private stopPolling(): void {
    if (this.pollTimer != null) clearInterval(this.pollTimer);
    this.pollTimer = null;
  }

  private request(msg: RequestBody): Promise<MaiaWorkerResponse> {
    if (!this.worker) {
      this.worker = this.makeWorker();
      this.worker.onmessage = (e: MessageEvent<MaiaWorkerResponse>) => {
        const pending = this.pending.get(e.data.id);
        if (!pending) return;
        this.pending.delete(e.data.id);
        if (e.data.type === 'error') pending.reject(new Error(e.data.message));
        else pending.resolve(e.data);
      };
      this.worker.onerror = (e) => {
        for (const p of this.pending.values()) p.reject(new Error(e.message || 'Maia worker failed'));
        this.pending.clear();
        this.worker?.terminate();
        this.worker = null;
      };
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.worker!.postMessage({ ...msg, id } as MaiaWorkerRequest);
    });
  }

  /**
   * Predict human move probabilities for `fen` at `targetElo` (800–2200).
   *
   * Uses the downloaded local Maia-2 ONNX model when available (or an injected test policy),
   * and falls back cleanly to `fallbackSource.practicePredictHumanMoves` (Stockfish Multi-PV 3
   * softmax) when no local weights are installed.
   */
  async predictHumanMoves(
    fen: string,
    targetElo: number,
    options: PredictOptions = {},
  ): Promise<HumanMovePrediction> {
    const clampedElo = Math.max(800, Math.min(2200, Math.round(targetElo)));
    const oppoElo = Math.max(800, Math.min(2200, Math.round(options.opponentElo ?? clampedElo)));
    const modelId = options.modelId ?? DEFAULT_MAIA_MODEL_ID;

    if (this.policy) {
      const encoded = encodePosition(fen);
      const { logits, value } = this.policy.evaluate(encoded, eloCategory(clampedElo), eloCategory(oppoElo));
      return decodeLegalMoves(logits, value, fen, clampedElo, this.policy.source);
    }

    if (this.store && this.modelStatus == null) {
      await this.refreshStatus();
    }

    if (this.store && this.isInstalled(modelId) && typeof Worker !== 'undefined') {
      try {
        const reply = await this.request({
          type: 'predict',
          model: modelId,
          source: this.store.source(),
          gpu: this.gpu,
          fen,
          eloSelf: clampedElo,
          eloOppo: oppoElo,
        });
        if (reply.type === 'prediction') {
          this.lastBackend = 'onnx';
          return reply.prediction;
        }
      } catch {
        // Fall through to zero-download engine fallback if ONNX session fails.
      }
    }

    if (options.fallbackSource?.practicePredictHumanMoves) {
      return options.fallbackSource.practicePredictHumanMoves(fen, clampedElo);
    }

    throw new Error('Maia ONNX weights are not installed and no fallback engine source was provided.');
  }

  /** Choose a human-like move at `targetElo` using Maia ONNX when installed, else Stockfish fallback. */
  async chooseMove(
    fen: string,
    targetElo: number,
    seed: number,
    options: PredictOptions & { minP?: number } = {},
  ): Promise<PracticeMoveChoice & { source: HumanMovePrediction['source']; prediction?: HumanMovePrediction }> {
    const modelId = options.modelId ?? DEFAULT_MAIA_MODEL_ID;
    if (this.policy || (this.store && this.isInstalled(modelId) && typeof Worker !== 'undefined')) {
      try {
        const prediction = await this.predictHumanMoves(fen, targetElo, options);
        const choice = sampleHumanMove(prediction, seed, options.minP ?? DEFAULT_MIN_P);
        if (choice) {
          return { ...choice, source: prediction.source, prediction };
        }
      } catch {
        /* fall through to zero-download Stockfish Multi-PV 3 softmax */
      }
    }
    if (options.fallbackSource) {
      const choice = await options.fallbackSource.practiceChooseMove(fen, targetElo, seed);
      return { ...choice, source: 'engine_fallback' };
    }
    throw new Error('No Maia model or fallback engine available to choose a move.');
  }

  async unload(): Promise<void> {
    if (this.worker) {
      await this.request({ type: 'unload' }).catch(() => undefined);
    }
    this.lastBackend = null;
  }

  dispose(): void {
    this.stopPolling();
    this.worker?.terminate();
    this.worker = null;
    this.pending.clear();
  }
}

let sharedClient: MaiaClient | null = null;

/** Shared Maia client usable by Practice and Review (e.g. human-likelihood grading). */
export function getSharedMaiaClient(): MaiaClient {
  sharedClient ??= new MaiaClient();
  return sharedClient;
}

/** Convenience entry point exposing `predictHumanMoves(fen, targetElo)` across the UI. */
export function predictHumanMoves(
  fen: string,
  targetElo: number,
  options: PredictOptions = {},
): Promise<HumanMovePrediction> {
  return getSharedMaiaClient().predictHumanMoves(fen, targetElo, options);
}
