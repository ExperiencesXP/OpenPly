import { afterEach, describe, expect, it, vi } from 'vitest';
import type { WikibooksExcerpt } from '../data/appTypes';
import type { Opening } from '../data/types';
import { AnalysisOpeningTracker, type AnalysisOpeningSnapshot } from './analysisOpening';
import { AnalysisTree } from './analysisTree';
import { previewOpeningAt } from './opening';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = async () => {
  await Promise.resolve();
  await Promise.resolve();
};

const WIKI_SICILIAN: WikibooksExcerpt = {
  text: 'Invented fixture note explaining the Sicilian flank counterattack.',
  page_url: 'https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5',
  license: 'CC BY-SA 4.0',
  license_url: 'https://creativecommons.org/licenses/by-sa/4.0/',
};

const WIKI_SCANDI: WikibooksExcerpt = {
  text: 'Invented fixture note explaining the Scandinavian central challenge.',
  page_url: 'https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...d5',
  license: 'CC BY-SA 4.0',
  license_url: 'https://creativecommons.org/licenses/by-sa/4.0/',
};

const previewLookup = async (fens: readonly string[]): Promise<(Opening | null)[]> =>
  fens.map((fen) => previewOpeningAt(fen));

afterEach(() => {
  vi.useRealTimers();
});

describe('AnalysisOpeningTracker', () => {
  it.each([true, false])('uses the setting as it is when a lookup ends (Wikibooks turned on: %s)', async (on) => {
    const lookup = deferred<(Opening | null)[]>();
    const fetchWikibooks = vi.fn(async () => WIKI_SICILIAN);
    const tracker = new AnalysisOpeningTracker(() => lookup.promise, () => undefined, { fetchWikibooks, debounceMs: 0 });
    const tree = new AnalysisTree();
    tree.playSan('e4');
    tree.playSan('c5');
    tracker.sync(tree, { wikibooksEnabled: !on });
    tracker.sync(tree, { wikibooksEnabled: on });
    lookup.resolve(tree.path().slice(1).map((node) => previewOpeningAt(node.fen)));
    await flush();
    await flush();
    expect(fetchWikibooks).toHaveBeenCalledTimes(on ? 1 : 0);
    expect(tracker.snapshot.wikibooks).toBe(on ? WIKI_SICILIAN : null);
  });

  it('follows the board, freezes after leaving the opening, and updates when stepping back in', async () => {
    const snapshots: AnalysisOpeningSnapshot[] = [];
    const tracker = new AnalysisOpeningTracker(previewLookup, (s) => snapshots.push(s));
    const tree = new AnalysisTree();

    tracker.sync(tree);
    expect(tracker.snapshot.opening).toBeNull();
    expect(tracker.snapshot.standardStart).toBe(true);
    expect(tracker.snapshot.currentPly).toBe(0);

    // 1. e4 -> King's Pawn Game (exact)
    tree.playSan('e4');
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe("King's Pawn Game");
    expect(tracker.snapshot.moves).toEqual(['e4']);
    expect(tracker.snapshot.exact).toBe(true);
    expect(tracker.snapshot.ply).toBe(1);

    // 1... c5 -> Sicilian Defense (exact)
    tree.playSan('c5');
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
    expect(tracker.snapshot.opening?.eco).toBe('B20');
    expect(tracker.snapshot.exact).toBe(true);
    expect(tracker.snapshot.ply).toBe(2);

    // 2. h4 -> leaves preview book -> freezes on Sicilian Defense
    tree.playSan('h4');
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
    expect(tracker.snapshot.exact).toBe(false);
    expect(tracker.snapshot.ply).toBe(2);

    // Step back into 1... c5 -> exact again (served from cache synchronously)
    tree.back();
    tracker.sync(tree);
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
    expect(tracker.snapshot.exact).toBe(true);

    // Step back to 1. e4 -> King's Pawn Game
    tree.back();
    tracker.sync(tree);
    expect(tracker.snapshot.opening?.name).toBe("King's Pawn Game");
    expect(tracker.snapshot.exact).toBe(true);

    // Step back to start position -> neutral start state
    tree.first();
    tracker.sync(tree);
    expect(tracker.snapshot.opening).toBeNull();
    expect(tracker.snapshot.currentPly).toBe(0);
  });

  it('keeps variations isolated to their own ancestor line', async () => {
    const tracker = new AnalysisOpeningTracker(previewLookup, () => {});
    const tree = new AnalysisTree();

    // Mainline: 1. e4 c5 (Sicilian)
    tree.playSan('e4');
    tree.playSan('c5');
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');

    // Back to 1. e4, enter variation 1... d5 2. h4 (Scandinavian, then off-book)
    tree.back();
    tree.playSan('d5');
    tree.playSan('h4');
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Scandinavian Defense');
    expect(tracker.snapshot.exact).toBe(false);
    expect(tracker.snapshot.ply).toBe(2);

    // Back to start, enter variation 1. h4 (never matches in preview book)
    tree.first();
    tree.playSan('h4');
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening).toBeNull();
    expect(tracker.snapshot.exact).toBe(false);
  });

  it('handles FEN starts (matching book and non-matching) and no-match lines from start', async () => {
    const tracker = new AnalysisOpeningTracker(previewLookup, () => {});

    // Custom FEN matching Sicilian Defense directly
    const sicilianFen = 'rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2';
    const fenTree = new AnalysisTree(sicilianFen);
    tracker.reset(fenTree);
    tracker.sync(fenTree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
    expect(tracker.snapshot.exact).toBe(true);
    expect(tracker.snapshot.standardStart).toBe(false);
    expect(tracker.snapshot.ply).toBe(0);

    // Play an off-book move from that FEN -> freezes on Sicilian Defense
    fenTree.playSan('h4');
    tracker.sync(fenTree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
    expect(tracker.snapshot.exact).toBe(false);
    expect(tracker.snapshot.standardStart).toBe(false);

    // Custom endgame FEN that never matches -> no named opening
    const endgameTree = new AnalysisTree('8/8/4k3/8/8/4K3/4P3/8 w - - 0 1');
    tracker.reset(endgameTree);
    tracker.sync(endgameTree);
    await flush();
    expect(tracker.snapshot.opening).toBeNull();
    expect(tracker.snapshot.standardStart).toBe(false);
    expect(tracker.snapshot.pending).toBe(false);

    // Line from start that never matches -> no named opening
    const noMatchTree = new AnalysisTree();
    tracker.reset(noMatchTree);
    noMatchTree.playSan('h4');
    noMatchTree.playSan('a5');
    tracker.sync(noMatchTree);
    await flush();
    expect(tracker.snapshot.opening).toBeNull();
    expect(tracker.snapshot.standardStart).toBe(true);
    expect(tracker.snapshot.currentPly).toBe(2);
  });

  it('clears stale state when switching games and ignores out-of-order lookups', async () => {
    const firstLookup = deferred<(Opening | null)[]>();
    const secondLookup = deferred<(Opening | null)[]>();
    const calls: (readonly string[])[] = [];
    const tracker = new AnalysisOpeningTracker(
      (fens) => {
        calls.push(fens);
        return calls.length === 1 ? firstLookup.promise : secondLookup.promise;
      },
      () => {},
    );

    // Fast step: 1. e4 (slow lookup #1), then immediately 1... c5 (faster lookup #2)
    const tree = new AnalysisTree();
    tree.playSan('e4');
    tracker.sync(tree);
    tree.playSan('c5');
    tracker.sync(tree);

    // Lookup #2 resolves first with Sicilian Defense
    secondLookup.resolve([previewOpeningAt(tree.root.children[0]!.fen), previewOpeningAt(tree.current.fen)]);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');

    // Slow earlier lookup #1 resolves later -> must NOT overwrite Sicilian Defense!
    firstLookup.resolve([previewOpeningAt(tree.root.children[0]!.fen)]);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');

    // Now switch games while a new lookup is in flight
    const oldGameLookup = deferred<(Opening | null)[]>();
    const switching = new AnalysisOpeningTracker(
      () => oldGameLookup.promise,
      () => {},
    );
    const gameA = new AnalysisTree();
    gameA.playSan('e4');
    switching.sync(gameA);

    // Switch to a brand new board (endgame FEN) before gameA's lookup resolves
    const gameB = new AnalysisTree('8/8/4k3/8/8/4K3/4P3/8 w - - 0 1');
    switching.reset(gameB);
    expect(switching.snapshot.opening).toBeNull();

    // gameA's stale lookup finishes after reset -> must be discarded!
    oldGameLookup.resolve([previewOpeningAt(gameA.current.fen)]);
    await flush();
    expect(switching.snapshot.opening).toBeNull();
  });

  it('resolves transpositions identically to the opening book', async () => {
    const tracker = new AnalysisOpeningTracker(previewLookup, () => {});
    const tree = new AnalysisTree();
    // Transpose into Ruy Lopez: Morphy Defense via 1. Nf3 e5 2. e4 Nc6 3. Bb5 a6
    for (const san of ['Nf3', 'e5', 'e4', 'Nc6', 'Bb5', 'a6']) tree.playSan(san);
    tracker.sync(tree);
    await flush();
    expect(tracker.snapshot.opening?.name).toBe('Ruy Lopez: Morphy Defense');
    expect(tracker.snapshot.opening?.eco).toBe('C70');
    expect(tracker.snapshot.exact).toBe(true);
  });

  describe('opt-in Wikibooks integration', () => {
    it('makes zero Wikibooks requests when disabled, for screenshot/localOnly boards, or for custom FEN starts', async () => {
      const fetchWikibooks = vi.fn(async () => WIKI_SICILIAN);
      const tracker = new AnalysisOpeningTracker(previewLookup, () => {}, {
        fetchWikibooks,
        debounceMs: 0,
      });

      const tree = new AnalysisTree();
      tree.playSan('e4');
      tree.playSan('c5');

      // 1. Setting off -> zero requests
      tracker.sync(tree, { wikibooksEnabled: false, localOnly: false, gameId: null });
      await flush();
      expect(fetchWikibooks).not.toHaveBeenCalled();
      expect(tracker.snapshot.wikibooks).toBeNull();

      // 2. Setting on, but localOnly (screenshot) -> zero requests
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: true, gameId: null });
      await flush();
      expect(fetchWikibooks).not.toHaveBeenCalled();
      expect(tracker.snapshot.wikibooks).toBeNull();

      // 3. Setting on, but custom FEN start matching Sicilian -> zero requests
      const fenTree = new AnalysisTree('rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2');
      tracker.reset(fenTree);
      tracker.sync(fenTree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();
      expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
      expect(fetchWikibooks).not.toHaveBeenCalled();
      expect(tracker.snapshot.wikibooks).toBeNull();
    });

    it('debounces rapid stepping, caches hits, keeps last opening text after leaving book, and never requests for later off-book moves', async () => {
      vi.useFakeTimers();
      const fetchWikibooks = vi.fn(async (moves: readonly string[]) =>
        moves.join(' ') === 'e4 c5' ? WIKI_SICILIAN : null,
      );
      const tracker = new AnalysisOpeningTracker(previewLookup, () => {}, {
        fetchWikibooks,
        debounceMs: 200,
      });

      const tree = new AnalysisTree();
      tree.playSan('e4');
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();

      // Rapid step to 1... c5 before debounce fires -> cancels 1. e4 lookup!
      vi.advanceTimersByTime(100);
      tree.playSan('c5');
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();
      expect(fetchWikibooks).not.toHaveBeenCalled();

      // Debounce fires -> fetches only once for ['e4', 'c5']
      vi.advanceTimersByTime(200);
      await flush();
      expect(fetchWikibooks).toHaveBeenCalledTimes(1);
      expect(fetchWikibooks).toHaveBeenCalledWith(['e4', 'c5'], tree.current.fen, null);
      expect(tracker.snapshot.wikibooks).toEqual(WIKI_SICILIAN);

      // Leave the opening with 2. h4, 2... a5, 3. h5 -> keeps Sicilian Wikibooks text, ZERO new requests!
      for (const san of ['h4', 'a5', 'h5']) {
        tree.playSan(san);
        tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
        await flush();
        vi.advanceTimersByTime(300);
        await flush();
        expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
        expect(tracker.snapshot.exact).toBe(false);
        expect(tracker.snapshot.wikibooks).toEqual(WIKI_SICILIAN);
      }
      expect(fetchWikibooks).toHaveBeenCalledTimes(1);
    });

    it('drops late Wikibooks responses after moving to another opening or turning the option off', async () => {
      const slowSicilian = deferred<WikibooksExcerpt | null>();
      const fastScandi = deferred<WikibooksExcerpt | null>();
      const fetchWikibooks = vi.fn((moves: readonly string[]) =>
        moves.join(' ') === 'e4 c5' ? slowSicilian.promise : fastScandi.promise,
      );
      const tracker = new AnalysisOpeningTracker(previewLookup, () => {}, {
        fetchWikibooks,
        debounceMs: 0,
      });

      const tree = new AnalysisTree();
      tree.playSan('e4');
      tree.playSan('c5');
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();

      // Switch to Scandinavian variation before Sicilian resolves
      tree.back();
      tree.playSan('d5');
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();

      fastScandi.resolve(WIKI_SCANDI);
      await flush();
      expect(tracker.snapshot.wikibooks).toEqual(WIKI_SCANDI);

      // Late Sicilian response arrives -> must NOT overwrite Scandinavian!
      slowSicilian.resolve(WIKI_SICILIAN);
      await flush();
      expect(tracker.snapshot.wikibooks).toEqual(WIKI_SCANDI);

      // Turning the setting off immediately clears Wikibooks text back to OpenPly's own description
      tracker.sync(tree, { wikibooksEnabled: false, localOnly: false, gameId: null });
      expect(tracker.snapshot.wikibooks).toBeNull();
    });

    it('falls back silently on errors or missing pages without throwing', async () => {
      const fetchWikibooks = vi.fn(async () => {
        throw new Error('offline');
      });
      const tracker = new AnalysisOpeningTracker(previewLookup, () => {}, {
        fetchWikibooks,
        debounceMs: 0,
      });
      const tree = new AnalysisTree();
      tree.playSan('e4');
      tree.playSan('c5');
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();
      expect(tracker.snapshot.opening?.name).toBe('Sicilian Defense');
      expect(tracker.snapshot.wikibooks).toBeNull();
      // A repaint of the same position does not repeat the failed request.
      tracker.sync(tree, { wikibooksEnabled: true, localOnly: false, gameId: null });
      await flush();
      expect(fetchWikibooks).toHaveBeenCalledTimes(1);
    });
  });

  it('does not claim the book was left while a step inside it is still being looked up', async () => {
    const seen: AnalysisOpeningSnapshot[] = [];
    const tracker = new AnalysisOpeningTracker(previewLookup, (s) => seen.push(s));
    const tree = new AnalysisTree();
    for (const san of ['e4', 'c5']) {
      tree.playSan(san);
      tracker.sync(tree);
      await flush();
    }
    expect(seen.filter((s) => s.opening && !s.exact)).toEqual([]);
  });
});
