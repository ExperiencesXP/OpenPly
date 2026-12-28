import { describe, expect, it, vi } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { RepertoireDrill } from '../logic/practiceRepertoire';
import { formatRoute, parseRoute } from '../logic/router';
import { Controller } from '../state/actions';
import { LiveModel } from '../state/live';
import { Store, initialState } from '../state/store';
import { renderCoach } from './coach';
import { openingBlock } from './summary';

const id = 'game-1'; // Black played 1...c5, then White played 2.Bc4.
const line = (moves: string) => `[Event "Line"]\n[Result "*"]\n\n${moves} *`;

async function opponentReview() {
  const source = new PreviewSource(3, 0);
  const rep = await source.practiceImportRepertoire('Sicilian', 'b', line('1. e4 c5 2. Nf3'), 12);
  const bundle = await source.getBundle(id);
  const store = new Store({ ...initialState(1280, 800), gameId: id, bundle, screen: 'review', ply: 3 });
  const live = new LiveModel(source);
  const ctl = new Controller(store, source, live);
  return { source, rep, bundle, store, ctl, live };
}

describe('Game Review repertoire deviations', () => {
  it('links the user deviation to its ply and drills every prepared reply at the pre-move FEN', async () => {
    const source = new PreviewSource(3, 0);
    const rep = await source.practiceImportRepertoire('Black <lines>', 'b',
      [line('1. e4 e5'), line('1. e4 d5')].join('\n\n'), 12);
    const bundle = await source.getBundle(id);
    const state = { ...initialState(1280, 800), bundle, screen: 'review' as const, ply: 2 };
    expect(bundle.repertoire_deviation).toMatchObject({
      repertoire_id: rep.id, matched_plies: 1, deviation_by: 'user', played_uci: 'c7c5',
    });
    const summary = openingBlock(state);
    expect(summary).toContain('Black &lt;lines&gt;');
    expect(summary).toContain('You left the repertoire');
    expect(summary).toContain('data-ply="2" data-review="1">ply 2 · c5');
    expect(summary).toContain('d5, e5');
    expect(renderCoach(state).html).toContain('Drill this line');
    expect(renderCoach({ ...state, ply: 1 }).html).not.toContain('Drill this line');
    const fen = bundle.positions[1]!.fen_before;
    const route = { name: 'train', section: 'practice', repertoireId: rep.id, fen } as const;
    const href = renderCoach(state).html.match(/href="([^"]+)">Drill this line/)?.[1]?.replaceAll('&amp;', '&');
    expect(href).toBe(formatRoute(route));
    expect(parseRoute(href!)).toEqual(route);
    const drill = new RepertoireDrill(source, rep, 1, fen);
    expect(drill.fen).toBe(fen);
    expect(await drill.play('e7e5')).toBe(true);
    expect(drill.mistakes).toBe(0);
  });

  it('omits feedback for unknown owners, unrelated repertoires and full matches', async () => {
    const source = new PreviewSource(3, 0);
    await source.practiceImportRepertoire('Other', 'b', line('1. d4 d5'), 10);
    expect((await source.getBundle(id)).repertoire_deviation).toBeUndefined();
    await source.practiceImportRepertoire('Main', 'b', line('1. e4 c5 2. Bc4 d6'), 10);
    expect((await source.getBundle(id)).repertoire_deviation).toBeUndefined();
    const bundle = await source.getBundle(id, { ownerOverride: 'neither' });
    expect(bundle.repertoire_deviation).toBeUndefined();
    expect(openingBlock({ ...initialState(1280, 800), bundle })).not.toContain('repertoire-note');
  });

  it.each([
    [undefined, 'b8c6', 'Nc6', 'user'],
    ['d7d6', 'd7d6', 'd6', undefined],
  ] as const)('adds the engine or selected reply (%s) and refreshes the review', async (choice, uci, san, next) => {
    const { source, rep, bundle, store, ctl, live } = await opponentReview();
    try {
      expect(openingBlock(store.state)).toContain('Your opponent left the repertoire');
      const html = renderCoach(store.state).html;
      expect(html).toContain('Add reply to repertoire');
      expect(html).toContain('Nc6 · Engine best');
      expect(html).toContain('d6 · Played');
      expect(html).not.toContain('Drill this line');
      await ctl.addRepertoireReply(choice);
      const position = bundle.positions[2]!;
      expect(await source.practiceOpeningStats(rep.id, position.fen_before)).toContainEqual(expect.objectContaining({ uci: 'f1c4' }));
      expect(await source.practiceOpeningStats(rep.id, position.fen_after)).toEqual([
        expect.objectContaining({ san, uci, book_weight: 1, games: 0 }),
      ]);
      expect(store.state.bundle?.repertoire_deviation?.deviation_by).toBe(next);
      expect(store.state.bundle?.analysis).toEqual(bundle.analysis);
      expect(renderCoach(store.state).html).not.toContain('Add reply to repertoire');
    } finally {
      ctl.dispose();
      live.dispose();
    }
  });

  it('leaves the busy flag of another game alone when an older save ends', async () => {
    const { source, store, ctl, live } = await opponentReview();
    try {
      let end!: () => void;
      vi.spyOn(source, 'practiceAddRepertoireReply').mockImplementationOnce(() => new Promise((resolve) => { end = () => resolve(undefined as never); }));
      const adding = ctl.addRepertoireReply('d7d6');
      await vi.waitFor(() => expect(end).toBeTypeOf('function'));
      expect(store.state.savingRepertoireReply).toBe(true);
      await ctl.loadGame('game-2');
      expect(store.state.savingRepertoireReply).toBe(false);
      store.set({ savingRepertoireReply: true });
      end();
      await adding;
      expect(store.state.savingRepertoireReply).toBe(true);
    } finally {
      ctl.dispose();
      live.dispose();
    }
  });

  it('keeps the callout available if the save fails', async () => {
    const { source, store, ctl, live } = await opponentReview();
    try {
      vi.spyOn(source, 'practiceAddRepertoireReply').mockRejectedValueOnce(new Error('Read only'));
      await ctl.addRepertoireReply();
      expect(store.state.toast).toContain('Read only');
      expect(store.state.savingRepertoireReply).toBe(false);
      expect(renderCoach(store.state).html).toContain('Add reply to repertoire');
    } finally {
      ctl.dispose();
      live.dispose();
    }
  });
});
