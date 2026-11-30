import { describe, expect, it } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { Controller } from './actions';
import { LiveModel } from './live';
import { initialState, Store } from './store';

async function setup() {
  const source = new PreviewSource(12);
  const gameId = (await source.listGames())[0]!.id;
  const store = new Store(initialState(1280, 800));
  const ctl = new Controller(store, source, new LiveModel(source));
  await ctl.loadGame(gameId, null);
  return { source, store, ctl };
}

describe('review across games through the Controller', () => {
  it('collects the owner’s blunders from recent games and steps through them', async () => {
    const { store, ctl } = await setup();
    ctl.toggleSessionSetup();
    expect(store.state.sessionSetup.open).toBe(true);
    const first = await ctl.startSession();
    const session = store.state.session!;
    expect(first).toEqual(session.stops[0]);
    expect(session.stops.length).toBeGreaterThan(1);
    expect(session.stops.every((s) => s.cls === 'blunder')).toBe(true);
    expect(store.state.sessionSetup).toMatchObject({ open: false, loading: false });

    const second = ctl.sessionStep(1)!;
    expect(store.state.session!.index).toBe(1);
    expect(second).toEqual(session.stops[1]);
    expect(ctl.sessionStep(-5)).toBeNull();
    ctl.endSession();
    expect(store.state.session).toBeNull();
  }, 30000);

  it('says why when there is nothing to step through', async () => {
    const { store, ctl } = await setup();
    ctl.setSessionSpec({ kind: 'misses', scope: 'opening' });
    const source = (ctl as unknown as { source: PreviewSource }).source;
    source.listLibrary = async () => [];
    expect(await ctl.startSession()).toBeNull();
    expect(store.state.session).toBeNull();
    expect(store.state.sessionSetup.error).toBe('No misses of yours in 0 analysed games.');
  }, 30000);
});
