import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const confirm = vi.hoisted(() => vi.fn());
vi.mock('./modal', () => ({ openConfirmModal: confirm }));

import type { ImportOutcome } from '../data/appTypes';
import type { AnalysisTree } from '../logic/analysisTree';
import { markPgnLocalOnly } from '../logic/pgnExport';
import { AnalysisView } from './analysisView';

const GAME = '[Event "Live Chess"]\n[White "Quiet_Otter"]\n[Black "MapleRook"]\n[Result "0-1"]\n\n1. e4 e5 2. Nf3 0-1';

/** What the tests read of the view, which is never shown and so needs no page. */
interface Inside {
  tree: AnalysisTree;
  orientation: string;
  localOnly: boolean;
  reviewMode: boolean;
  engineOn: boolean;
  queue: unknown[];
  pasted: { state: string; error: string; more: boolean } | null;
  loadText(text: string): Promise<boolean>;
  savePasted(): Promise<void>;
}

const outcome = (part: Partial<ImportOutcome>): ImportOutcome => ({ parsed: 1, inserted: 0, updated: 0, duplicates: 0, errors: [], ...part });
const importPgn = vi.fn();
const positionIsLocalOnly = vi.fn();
const gamesChanged = vi.fn();
let view: AnalysisView;
let inside: Inside;

beforeEach(() => {
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined });
  importPgn.mockReset().mockResolvedValue(outcome({ inserted: 1 }));
  positionIsLocalOnly.mockReset().mockResolvedValue(false);
  gamesChanged.mockReset();
  confirm.mockReset().mockResolvedValue(false);
  view = new AnalysisView({} as HTMLElement, {
    source: { importPgn, positionIsLocalOnly }, ownNames: () => new Set(['maplerook']), gamesChanged,
  } as unknown as ConstructorParameters<typeof AnalysisView>[1]);
  inside = view as unknown as Inside;
});
afterEach(() => vi.unstubAllGlobals());

describe('a game pasted on the analysis board', () => {
  it('opens at the start from the own side, stores nothing and starts no analysis', async () => {
    expect(await inside.loadText(GAME)).toBe(true);
    expect(inside.tree.current).toBe(inside.tree.root);
    expect(inside.orientation).toBe('b');
    expect(inside.pasted?.state).toBe('unsaved');
    expect([inside.reviewMode, inside.engineOn, inside.queue.length]).toEqual([false, true, 0]);
    expect(importPgn).not.toHaveBeenCalled();
  });

  it('is saved once, as it was pasted, on request', async () => {
    await inside.loadText(GAME);
    inside.tree.play('d2d4');
    await Promise.all([inside.savePasted(), inside.savePasted()]);
    expect(importPgn.mock.calls).toEqual([[GAME]]);
    expect(inside.pasted?.state).toBe('saved');
    expect(gamesChanged).toHaveBeenCalledOnce();
  });

  it('reports a duplicate, and can be tried again after an error', async () => {
    await inside.loadText(GAME);
    importPgn.mockResolvedValueOnce(outcome({ errors: ['disk full'] }));
    await inside.savePasted();
    expect(inside.pasted).toMatchObject({ state: 'unsaved', error: 'disk full' });
    importPgn.mockResolvedValueOnce(outcome({ duplicates: 1 }));
    await inside.savePasted();
    expect(inside.pasted).toMatchObject({ state: 'duplicate', error: '' });
  });

  it('keeps a screenshot game local-only, on the board and when saved', async () => {
    const marked = markPgnLocalOnly(GAME);
    await inside.loadText(marked);
    expect(inside.localOnly).toBe(true);
    await inside.savePasted();
    expect(importPgn).toHaveBeenCalledWith(marked);
  });

  it('waits to know whether the position came from a screenshot before it saves', async () => {
    let known = (_local: boolean) => undefined as void;
    positionIsLocalOnly.mockReturnValueOnce(new Promise<boolean>((resolve) => { known = resolve; }));
    await inside.loadText(GAME);
    const saving = inside.savePasted();
    await Promise.resolve();
    expect(importPgn).not.toHaveBeenCalled();
    known(true);
    await saving;
    expect(importPgn).toHaveBeenCalledWith(markPgnLocalOnly(GAME));
  });

  it('is forgotten when another position is opened', async () => {
    await inside.loadText(GAME);
    view.openFen('8/8/8/8/8/8/k7/K7 w - - 0 1');
    expect(inside.pasted).toBeNull();
    await inside.savePasted();
    expect(importPgn).not.toHaveBeenCalled();
  });

  it('asks before it replaces moves the user added, and only then', async () => {
    await inside.loadText(GAME);
    inside.tree.last();
    await inside.loadText('1. d4 d5 *');
    expect(confirm).not.toHaveBeenCalled();
    inside.tree.play('c2c4');
    const { tree } = inside;
    await inside.loadText(GAME);
    expect(confirm).toHaveBeenCalledOnce();
    expect(inside.tree).toBe(tree);
    confirm.mockResolvedValue(true);
    await inside.loadText(GAME);
    expect(inside.tree).not.toBe(tree);
  });
});
