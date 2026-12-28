import type { WikibooksExcerpt } from '../data/appTypes';
import type { Opening } from '../data/types';
import { START_FEN, type AnalysisNode, type AnalysisTree } from './analysisTree';
import { openingAtPly } from './opening';

export type OpeningLookupFn = (fens: readonly string[]) => Promise<(Opening | null)[]>;
export type WikibooksLookupFn = (
  moves: readonly string[],
  fen: string,
  gameId: string | null,
) => Promise<WikibooksExcerpt | null>;

export interface AnalysisOpeningSyncOptions {
  /** Whether the user opted into Wikibooks opening descriptions. */
  wikibooksEnabled?: boolean;
  /** True for screenshot-derived boards whose positions must never leave this computer. */
  localOnly?: boolean;
  /** Source game id when opened from an archived game, for provenance checks. */
  gameId?: string | null;
}

export interface AnalysisOpeningSnapshot {
  opening: Opening | null;
  /** Index along the current line where the opening matched (null when no opening matched). */
  ply: number | null;
  /** The moves that lead to the opening; empty when none matched or the line starts elsewhere. */
  moves: readonly string[];
  /** True only when the current board position itself is in the opening book. */
  exact: boolean;
  /** True when the analysis tree starts from the standard initial chess position. */
  standardStart: boolean;
  /** Plies from the tree root to the current node (0 at the root). */
  currentPly: number;
  /** True while an offline lookup is still resolving for an uncached position on this line. */
  pending: boolean;
  /** Opt-in Wikibooks excerpt for the active opening, or null to show OpenPly's own description. */
  wikibooks: WikibooksExcerpt | null;
}

export interface AnalysisOpeningTrackerOptions {
  /** Optional opt-in Wikibooks fetcher; never invoked unless `wikibooksEnabled` is true. */
  fetchWikibooks?: WikibooksLookupFn | null;
  /** Debounce delay in ms before issuing an outbound Wikibooks lookup while stepping. */
  debounceMs?: number;
}

const DEFAULT_WIKIBOOKS_DEBOUNCE_MS = 250;

function emptySnapshot(standardStart = true, currentPly = 0): AnalysisOpeningSnapshot {
  return {
    opening: null,
    ply: null,
    moves: [],
    exact: false,
    standardStart,
    currentPly,
    pending: false,
    wikibooks: null,
  };
}

/**
 * Follows the Analysis board's move tree, resolving openings strictly along `tree.path()` so
 * variations stay isolated, freezing on the last known opening after leaving the book, and
 * discarding stale/out-of-order async lookups across fast stepping and board resets.
 *
 * When the user opts into Wikibooks descriptions, fetches English opening notes with debouncing
 * only for positions in the known opening from the standard start position (never for custom FENs,
 * screenshot/local-only boards, or off-book moves), keeping the last opening's text when the line
 * leaves the opening.
 */
export class AnalysisOpeningTracker {
  private readonly cache = new Map<string, Opening | null>();
  private readonly wikibooksCache = new Map<string, WikibooksExcerpt | null>();
  private readonly fetchWikibooks: WikibooksLookupFn | null;
  private readonly debounceMs: number;
  private boardEpoch = 0;
  private lookupSeq = 0;
  private wikibooksSeq = 0;
  private inFlightKey = '';
  /** The options of the last sync: a setting can change while a lookup is on its way. */
  private options: AnalysisOpeningSyncOptions = {};
  private wikibooksActiveKey = '';
  private wikibooksTimer: ReturnType<typeof setTimeout> | null = null;
  private current: AnalysisOpeningSnapshot = emptySnapshot();

  constructor(
    private readonly lookup: OpeningLookupFn | null,
    private readonly onUpdate: (snapshot: AnalysisOpeningSnapshot) => void,
    options: AnalysisOpeningTrackerOptions = {},
  ) {
    this.fetchWikibooks = options.fetchWikibooks ?? null;
    this.debounceMs = options.debounceMs ?? DEFAULT_WIKIBOOKS_DEBOUNCE_MS;
  }

  get snapshot(): AnalysisOpeningSnapshot {
    return this.current;
  }

  /** Cancel any pending debounced Wikibooks timer (e.g. when leaving the Analysis view). */
  cancelPending(): void {
    if (this.wikibooksTimer != null) {
      clearTimeout(this.wikibooksTimer);
      this.wikibooksTimer = null;
    }
    this.wikibooksSeq += 1;
    this.wikibooksActiveKey = '';
  }

  /** Clear state when switching boards, games, studies, FENs, or screenshots. */
  reset(tree?: AnalysisTree): void {
    this.boardEpoch += 1;
    this.lookupSeq += 1;
    this.inFlightKey = '';
    this.cancelPending();
    this.cache.clear();
    this.wikibooksCache.clear();
    const standardStart = (tree?.root.fen ?? START_FEN) === START_FEN;
    const currentPly = tree?.current.ply ?? 0;
    this.emit(emptySnapshot(standardStart, currentPly));
  }

  /** Update the opening state for `tree.current` along `tree.path()`. */
  sync(tree: AnalysisTree, options: AnalysisOpeningSyncOptions = {}): void {
    this.options = options;
    const path = tree.path();
    const standardStart = tree.root.fen === START_FEN;
    const currentPly = tree.current.ply;

    // Standard starting position has no opening; resolve synchronously without IPC.
    if (standardStart && path.length === 1) {
      this.lookupSeq += 1;
      this.inFlightKey = '';
      this.cancelPending();
      this.cache.set(path[0]!.fen, null);
      this.emit(emptySnapshot(true, 0));
      return;
    }

    const missing: string[] = [];
    const seen = new Set<string>();
    for (const node of path) {
      if (standardStart && node.ply === 0) {
        this.cache.set(node.fen, null);
        continue;
      }
      if (!this.cache.has(node.fen) && !seen.has(node.fen)) {
        seen.add(node.fen);
        missing.push(node.fen);
      }
    }

    if (missing.length === 0 || !this.lookup) {
      this.lookupSeq += 1;
      this.inFlightKey = '';
      const computed = this.compute(path, standardStart, currentPly, false, options);
      this.emit(computed);
      this.syncWikibooks(path, computed, options);
      return;
    }

    const pathKey = path.map((node) => node.id).join('>');
    if (this.inFlightKey === pathKey) {
      // Same position already being looked up (e.g. engine update re-render): repaint without duplicate IPC.
      if (!options.wikibooksEnabled || options.localOnly || !standardStart) {
        this.cancelPending();
        if (this.current.wikibooks !== null) {
          this.current = { ...this.current, wikibooks: null };
        }
      }
      this.onUpdate(this.current);
      return;
    }

    const seq = ++this.lookupSeq;
    const epoch = this.boardEpoch;
    this.inFlightKey = pathKey;
    // Whether this position is in the book is not known yet: keep what was shown, so that a step
    // inside the opening does not flash "left the book".
    const { exact } = this.current;
    this.emit({ ...this.compute(path, standardStart, currentPly, true, options), exact });

    void this.lookup(missing)
      .then((results) => {
        if (epoch !== this.boardEpoch) return;
        for (let i = 0; i < missing.length; i += 1) {
          this.cache.set(missing[i]!, results[i] ?? null);
        }
        if (seq !== this.lookupSeq) return;
        this.inFlightKey = '';
        const resolved = this.compute(path, standardStart, currentPly, false, this.options);
        this.emit(resolved);
        this.syncWikibooks(path, resolved, this.options);
      })
      .catch(() => {
        if (epoch !== this.boardEpoch || seq !== this.lookupSeq) return;
        this.inFlightKey = '';
        const resolved = this.compute(path, standardStart, currentPly, false, this.options);
        this.emit(resolved);
        this.syncWikibooks(path, resolved, this.options);
      });
  }

  private matchedMoves(path: readonly AnalysisNode[], ply: number | null): string[] | null {
    if (ply == null || ply < 1 || ply >= path.length) return null;
    return path.slice(1, ply + 1).map((node) => node.san);
  }

  private compute(
    path: readonly AnalysisNode[],
    standardStart: boolean,
    currentPly: number,
    pending: boolean,
    options: AnalysisOpeningSyncOptions,
  ): AnalysisOpeningSnapshot {
    const history = path.map((node) => this.cache.get(node.fen) ?? null);
    const at = openingAtPly(history, history.length - 1);
    const allowWikibooks = Boolean(options.wikibooksEnabled && !options.localOnly && standardStart);
    let wikibooks: WikibooksExcerpt | null = null;
    const moves = this.matchedMoves(path, at.ply);
    if (allowWikibooks && at.opening) {
      if (moves) wikibooks = this.wikibooksCache.get(moves.join(' ')) ?? null;
    }
    return {
      opening: at.opening,
      ply: at.ply,
      moves: moves ?? [],
      exact: at.exact,
      standardStart,
      currentPly,
      pending,
      wikibooks,
    };
  }

  private syncWikibooks(
    path: readonly AnalysisNode[],
    snapshot: AnalysisOpeningSnapshot,
    options: AnalysisOpeningSyncOptions,
  ): void {
    const allowed = Boolean(
      options.wikibooksEnabled
      && !options.localOnly
      && snapshot.standardStart
      && this.fetchWikibooks
      && snapshot.opening
      && snapshot.ply != null
      && snapshot.ply >= 1,
    );
    if (!allowed) {
      this.cancelPending();
      return;
    }
    const moves = this.matchedMoves(path, snapshot.ply);
    if (!moves) {
      this.cancelPending();
      return;
    }
    const key = moves.join(' ');
    // Asked already, with or without an answer. Moves past the opening share its key and end here.
    if (this.wikibooksCache.has(key)) {
      this.cancelPending();
      return;
    }
    if (this.wikibooksActiveKey === key) {
      return;
    }
    this.cancelPending();
    this.wikibooksActiveKey = key;
    const wbSeq = ++this.wikibooksSeq;
    const epoch = this.boardEpoch;
    const gameId = options.gameId ?? null;
    const boardFen = path[path.length - 1]!.fen;
    const fetcher = this.fetchWikibooks!;

    const run = (): void => {
      this.wikibooksTimer = null;
      if (epoch !== this.boardEpoch || wbSeq !== this.wikibooksSeq) return;
      void fetcher(moves, boardFen, gameId)
        .then((excerpt) => {
          if (epoch !== this.boardEpoch) return;
          this.wikibooksCache.set(key, excerpt ?? null);
          if (wbSeq !== this.wikibooksSeq) return;
          this.wikibooksActiveKey = '';
          if (excerpt) {
            this.emit({ ...this.current, wikibooks: excerpt });
          }
        })
        .catch(() => {
          // Silent fallback to OpenPly's own description without error noise.
          // Not asked again on this board, or every repaint would repeat a refused request.
          if (epoch !== this.boardEpoch) return;
          this.wikibooksCache.set(key, null);
          if (wbSeq === this.wikibooksSeq) this.wikibooksActiveKey = '';
        });
    };

    if (this.debounceMs <= 0) run();
    else this.wikibooksTimer = setTimeout(run, this.debounceMs);
  }

  private emit(next: AnalysisOpeningSnapshot): void {
    this.current = next;
    this.onUpdate(next);
  }
}
