import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AnalysisPartialEvent, AnalysisProgress, QueueSnapshot } from './appTypes';
import { PreviewSource, PREVIEW_SEALED_LIVE_WARNING, splitPgn } from './previewSource';
import { isNotAnalysed } from '../logic/refine';
import { DEFAULT_FILTERS } from '../logic/library';
import { previewOpeningHistory } from '../logic/opening';
import { DEFAULT_SETTINGS } from './types';
import { spansToPlain } from '../ui/format';

describe('PreviewSource archive', () => {
  it('lists pages, filters and sorts like the backend query', async () => {
    const src = new PreviewSource(120, 0);
    const page1 = await src.listLibrary({ limit: 100, offset: 0, sort: 'newest_first' });
    const page2 = await src.listLibrary({ limit: 100, offset: 100, sort: 'newest_first' });
    expect(page1).toHaveLength(100);
    expect(page2).toHaveLength(20);
    const times = page1.map((r) => r.started_at ?? 0);
    expect([...times].sort((a, b) => b - a)).toEqual(times);

    const oldest = await src.listLibrary({ limit: 3, offset: 0, sort: 'oldest_first' });
    expect((oldest[0]?.started_at ?? 0) <= (oldest[1]?.started_at ?? 0)).toBe(true);

    const analysed = await src.listLibrary({ analysed_only: true, limit: 500 });
    expect(analysed.length).toBeGreaterThan(3);
    expect(analysed.every((r) => r.analysed)).toBe(true);

    const lich = await src.listLibrary({ platform: 'lichess', limit: 500 });
    expect(lich.length).toBeGreaterThan(0);
    expect(lich.every((r) => r.platform === 'lichess')).toBe(true);

    const hit = await src.listLibrary({ player: 'THIBAULT', limit: 5 });
    expect(hit.length).toBe(5);
    expect(await src.listLibrary({ player: 'nobody-here', limit: 5 })).toHaveLength(0);

    const all = await src.listLibrary({ limit: 500 });
    const newest = Math.max(...all.map((r) => r.started_at ?? 0));
    const recent = await src.listLibrary({ started_after: newest - 86_400_000, limit: 500 });
    expect(recent.length).toBeGreaterThan(0);
    expect(recent.length).toBeLessThan(all.length);
    expect(recent.every((r) => (r.started_at ?? 0) >= newest - 86_400_000)).toBe(true);
  });

  it('searches by opening text and opponent rating, with counts and pages to match', async () => {
    const src = new PreviewSource(120, 0);
    const sicilian = await src.listLibrary({ opening: 'defence SICILIAN' });
    expect(sicilian.length).toBeGreaterThan(0);
    expect(sicilian.length).toBeLessThan(120);
    expect(sicilian.every((r) => r.opening?.name.startsWith('Sicilian Defense'))).toBe(true);

    const all = await src.listLibrary({});
    const ratings = (r: (typeof all)[number]) =>
      (r.owner_side === 'white' ? [r.black] : r.owner_side === 'black' ? [r.white] : [r.white, r.black]).map((p) => p?.rating ?? null);
    const known = all.flatMap(ratings).filter((n): n is number => n != null).sort((a, b) => a - b);
    const [min, max] = [known[Math.floor(known.length / 4)]!, known[Math.floor(known.length / 2)]!];
    const query = { opponent_rating_min: min, opponent_rating_max: max };
    const expected = all.filter((r) => ratings(r).some((n) => n != null && n >= min && n <= max));
    expect(expected.length).toBeLessThan(all.length);
    expect((await src.listLibrary(query)).map((r) => r.id)).toEqual(expected.map((r) => r.id));
    expect(await src.countLibrary({ ...query, limit: 1 })).toBe(expected.length);
    expect((await src.listLibrary({ ...query, limit: 2, offset: 1 })).map((r) => r.id)).toEqual(expected.slice(1, 3).map((r) => r.id));
  });

  it('counts filtered games independently of pagination', async () => {
    const src = new PreviewSource(220, 0);
    expect(await src.countLibrary({ limit: 100, offset: 100 })).toBe(220);
    const query = { platform: 'lichess', player: 'THIBAULT' } as const;
    expect(await src.countLibrary({ ...query, limit: 1, offset: 1 }))
      .toBe((await src.listLibrary(query)).length);
    expect(await src.countLibrary({ player: 'nobody-here' })).toBe(0);
  });

  it('returns complete library rows and sorts by accuracy and owning-side rating', async () => {
    const src = new PreviewSource(120, 0);
    const rows = await src.listLibrary({ limit: 120 });
    const analysed = rows.find((r) => r.analysed && r.accuracy != null)!;
    expect(analysed.white?.name).toBeTruthy();
    expect(analysed.black?.name).toBeTruthy();
    expect(analysed.time_control_raw).toBeTruthy();
    expect(analysed.favourite).toBe(false);
    expect(analysed.analysis_depth).toBeGreaterThanOrEqual(12);
    expect(analysed.ply_count).toBeGreaterThan(0);

    const byAccuracy = await src.listLibrary({ sort: 'accuracy_first', limit: 120 });
    const accuracies = byAccuracy.map((r) => r.accuracy).filter((a): a is number => a != null);
    expect([...accuracies].sort((a, b) => b - a)).toEqual(accuracies);
    expect(byAccuracy.at(-1)?.accuracy).toBeNull();

    const byRating = await src.listLibrary({ sort: 'rating_first', limit: 120 });
    const ratings = byRating.map((r) => (r.user_color === 'b' ? r.black?.rating : r.white?.rating));
    const rated = ratings.filter((r): r is number => r != null);
    expect([...rated].sort((a, b) => b - a)).toEqual(rated);
  });

  it('keeps a finished practice game so Review can open it', async () => {
    const src = new PreviewSource(4, 0);
    const review = await src.practiceFinish({
      initial_fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
      user_color: 'w',
      result: '*',
      started_at: 1_700_000_000_000,
      moves: [
        { ply: 1, san: 'e4', uci: 'e2e4', fen_after: '', clock_ms: null, think_ms: null },
        { ply: 2, san: 'e5', uci: 'e7e5', fen_after: '', clock_ms: null, think_ms: null },
      ],
      origin: null,
      opponent_name: 'Maia-2 1500',
      opponent_rating: 1500,
    }, []);
    const rows = await src.listLibrary({ platform: 'practice', limit: 10 });
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ id: review.game_id, platform: 'practice', user_color: 'w', owner_side: 'white' });
    const game = await src.getGame(review.game_id);
    expect(game.moves.map((move) => move.san)).toEqual(['e4', 'e5']);
    expect(game.tags).toContain('practice');
    await expect(src.getBundle(review.game_id)).rejects.toThrow(/has not been analysed yet/i);
    // Finishing the same game again must not add a duplicate row.
    await src.practiceFinish({
      initial_fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
      user_color: 'w',
      result: '*',
      started_at: 1_700_000_000_000,
      moves: [{ ply: 1, san: 'e4', uci: 'e2e4', fen_after: '', clock_ms: null, think_ms: null }],
      origin: null,
    }, []);
    expect(await src.listLibrary({ platform: 'practice', limit: 10 })).toHaveLength(1);
  });

  it('deletes games from the library', async () => {
    const src = new PreviewSource(40, 0);
    const before = await src.countLibrary({});
    const ids = (await src.listLibrary({ limit: 2 })).map((r) => r.id);
    expect(await src.deleteLibraryGames([...ids, 'missing'])).toBe(2);
    expect(await src.countLibrary({})).toBe(before - 2);
    const left = await src.listLibrary({ limit: 100 });
    expect(left.some((r) => ids.includes(r.id))).toBe(false);
  });

  it('derives and filters owner results, including Both and Neither', async () => {
    const src = new PreviewSource(40, 0);
    const all = await src.listLibrary({ limit: 100 });
    expect(all.some((r) => r.owner_side === 'white' || r.owner_side === 'black')).toBe(true);
    expect(all.some((r) => r.owner_side === 'both')).toBe(true);
    expect(all.some((r) => r.owner_side === 'neither')).toBe(true);

    for (const r of await src.listLibrary({ owner_result: 'win', limit: 100 })) {
      expect((r.owner_side === 'white' && r.result === '1-0') || (r.owner_side === 'black' && r.result === '0-1')).toBe(true);
    }
    for (const r of await src.listLibrary({ owner_result: 'loss', limit: 100 })) {
      expect((r.owner_side === 'white' && r.result === '0-1') || (r.owner_side === 'black' && r.result === '1-0')).toBe(true);
    }
    for (const r of await src.listLibrary({ owner_result: 'draw', limit: 100 })) {
      expect(r.result).toBe('1/2-1/2');
      expect(['white', 'black']).toContain(r.owner_side);
    }
    expect((await src.listLibrary({ owner_result: 'both', limit: 100 })).every((r) => r.owner_side === 'both')).toBe(true);
    expect((await src.listLibrary({ owner_result: 'neither', limit: 100 })).every((r) => r.owner_side === 'neither')).toBe(true);
    const mine = await src.listLibrary({ owner_result: 'mine', limit: 100 });
    expect(mine.length).toBe(all.filter((r) => r.owner_side !== 'neither').length);
    expect(mine.every((r) => ['white', 'black', 'both'].includes(r.owner_side ?? ''))).toBe(true);
    for (const r of await src.listLibrary({ user_color: 'w', limit: 100 })) expect(r.owner_side).toBe('white');
    for (const r of await src.listLibrary({ user_color: 'b', limit: 100 })) expect(r.owner_side).toBe('black');

    await src.setAccountOwner('lichess', 'thibault', false);
    const changed = await src.listLibrary({ limit: 100 });
    expect(changed.some((r) => r.owner_side === 'white' || r.owner_side === 'black' || r.owner_side === 'both')).toBe(false);
  });

  it('leaves Both and Neither out of preview insights and counts them as unattributed', async () => {
    const src = new PreviewSource(40, 0);
    const rows = await src.listLibrary({ limit: 100 });
    const attributed = rows.filter((r) => r.user_color !== null).length;
    const report = await src.getInsights({});
    expect(report.games_considered).toBe(attributed);
    expect(report.games_unattributed).toBe(rows.length - attributed);
  });

  it('edits a library PGN in place and keeps the original available', async () => {
    const src = new PreviewSource(3, 0);
    const [row] = await src.listLibrary({ limit: 1 });
    const first = await src.getEditablePgn(row!.id);
    const renamed = first.pgn.replace(/\[White "[^"]*"\]/, '[White "Edited White"]');
    expect(renamed).not.toBe(first.pgn);
    await expect(src.saveGamePgn(row!.id, first.pgn, renamed)).resolves.toEqual({
      analysis_invalidated: false, original_pgn: first.pgn,
    });
    expect((await src.getGame(row!.id)).white.name).toBe('Edited White');
    await expect(src.saveGamePgn(row!.id, first.pgn, '1. e4 *')).rejects.toThrow('changed in the library');
    await expect(src.saveGamePgn(row!.id, renamed, '1. e5 *')).rejects.toThrow();
    expect(await src.getEditablePgn(row!.id)).toEqual({ pgn: renamed, original_pgn: first.pgn });
  });

  it('toggles favourites and filters on them', async () => {
    const src = new PreviewSource(10, 0);
    const [first] = await src.listLibrary({ limit: 1 });
    await src.setFavourite(first!.id, true);
    const favs = await src.listLibrary({ favourite_only: true, limit: 10 });
    expect(favs.map((r) => r.id)).toEqual([first!.id]);
    expect((await src.getGame(first!.id)).favourite).toBe(true);
    await src.setFavourite(first!.id, false);
    expect(await src.listLibrary({ favourite_only: true, limit: 10 })).toHaveLength(0);
  });

  it('persists tags and collections and combines tag and analysis filters', async () => {
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => storage.set(key, value),
    });
    try {
      const source = new PreviewSource(40, 0);
      const [game] = await source.listLibrary({ unanalysed_only: true, limit: 1 });
      expect(game?.analysed).toBe(false);
      const ids = [game!.id];
      await source.editLibraryTag(ids, ' Prepare ', true);
      await source.editLibraryTag(ids, 'prepare', true);
      await source.setLibraryFavourites(ids, true);
      await expect(source.editLibraryTag([...ids, 'missing'], 'Prepare', false)).rejects.toThrow();
      const filters = { ...DEFAULT_FILTERS, tag: 'Prepare', unanalysed: true };
      await source.saveLibraryCollection('Preparation', filters);

      const reopened = new PreviewSource(40, 0);
      expect(await reopened.listLibraryTags()).toEqual(['Prepare']);
      expect(await reopened.listLibraryCollections()).toEqual({ Preparation: filters });
      const rows = await reopened.listLibrary({ tag: 'PREPARE', unanalysed_only: true, favourite_only: true });
      expect(rows.map((row) => row.id)).toEqual(ids);
      await reopened.editLibraryTag(ids, 'prepare', false);
      expect(await reopened.countLibrary({ tag: 'prepare' })).toBe(0);
      await reopened.saveLibraryCollection('Preparation', null);
      expect(await reopened.listLibraryCollections()).toEqual({});
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('answers an unanalysed game with the backend error text', async () => {
    const src = new PreviewSource(60, 0);
    const rows = await src.listLibrary({ limit: 60 });
    const none = rows.find((r) => !r.analysed)!;
    await expect(src.getBundle(none.id)).rejects.toSatisfy((e) => isNotAnalysed(e));
    const ok = rows.find((r) => r.analysed)!;
    expect((await src.getBundle(ok.id)).analysis.plies.length).toBeGreaterThan(10);
  });

  it('backs up and restores preferences only when the user chooses them', async () => {
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => { storage.set(key, value); },
      removeItem: (key: string) => { storage.delete(key); },
    });
    try {
      const src = new PreviewSource(3, 0);
      await src.setSettings({ ...DEFAULT_SETTINGS, theme: 'light', show_class_on_board: false });
      const saved = await src.backupArchive({
        includePreferences: true,
        webPreferences: { language: 'de', library_spoiler_free: true },
      });
      expect(saved?.path).toContain('OpenPly backup.sqlite');
      await src.setSettings({ ...DEFAULT_SETTINGS, theme: 'dark', show_class_on_board: true });
      const info = await src.stageArchiveRestore();
      expect(info?.has_preferences).toBe(true);
      expect((await src.archiveBackupStatus()).restore_pending?.has_preferences).toBe(true);
      expect((await src.archiveBackupStatus()).restore_preferences).toBeNull();
      await src.setArchiveRestorePreferences(true);
      expect((await src.archiveBackupStatus()).restore_preferences).toBe(true);
      await src.restartApp();
      expect((await src.getSettings()).theme).toBe('light');
      expect((await src.getSettings()).show_class_on_board).toBe(false);
      expect(await src.takeRestoredWebPreferences()).toMatchObject({ language: 'de', library_spoiler_free: true });
      expect(await src.takeRestoredWebPreferences()).toBeNull();
      const after = await src.archiveBackupStatus();
      expect(after.restore_pending).toBeNull();
      expect(after.last_restore).toMatchObject({ ok: true, preferences: true });

      // A backup without preferences keeps what this computer has now.
      await src.backupArchive({ includePreferences: false });
      await src.setSettings({ ...DEFAULT_SETTINGS, theme: 'dark' });
      expect((await src.stageArchiveRestore())?.has_preferences).toBe(false);
      await src.restartApp();
      expect((await src.getSettings()).theme).toBe('dark');
      expect((await src.archiveBackupStatus()).last_restore).toMatchObject({ ok: true, preferences: false });
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe('PreviewSource analysis queue', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('replays three passes, storing a deeper analysis after each', async () => {
    const src = new PreviewSource(40, 0);
    const rows = await src.listLibrary({ limit: 40 });
    const target = rows.find((r) => !r.analysed)!;
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));

    expect(await src.requestAnalysis(target.id, 'maximum')).toBe('queued');
    expect(events[0]?.status).toBe('queued');
    await vi.advanceTimersByTimeAsync(30_000);

    const done = events.filter((e) => e.index == null && (e.status === 'partial' || e.status === 'complete'));
    expect(done.map((e) => e.depth)).toEqual([12, 18, 24]);
    expect(done.map((e) => e.status)).toEqual(['partial', 'partial', 'complete']);
    expect(events.some((e) => e.status === 'running' && e.index != null)).toBe(true);
    const bundle = await src.getBundle(target.id);
    expect(bundle.analysis.status).toBe('complete');
    expect(bundle.analysis.depth).toBe(24);
  });

  it('shows a shallower grade after the first pass', async () => {
    const src = new PreviewSource(40, 0);
    const target = (await src.listLibrary({ limit: 40 })).find((r) => !r.analysed)!;
    const seen: { depth: number; classes: string }[] = [];
    await src.onAnalysisProgress(async (p) => {
      if (p.index == null && (p.status === 'partial' || p.status === 'complete')) {
        const b = await src.getBundle(target.id);
        seen.push({ depth: b.analysis.depth, classes: b.analysis.plies.map((x) => x.class).join(',') });
      }
    });
    await src.requestAnalysis(target.id, 'maximum');
    await vi.advanceTimersByTimeAsync(30_000);
    expect(seen.map((s) => s.depth)).toEqual([12, 18, 24]);
    expect(seen[0]?.classes).not.toBe(seen[2]?.classes);
  });

  it('stops at the depth the user chose when the request names no target', async () => {
    const src = new PreviewSource(40, 0);
    const target = (await src.listLibrary({ limit: 40 })).find((r) => !r.analysed)!;
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));
    // The default setting is Deep: depth 18, never 24.
    await src.requestAnalysis(target.id);
    await vi.advanceTimersByTimeAsync(30_000);
    const done = events.filter((e) => e.index == null && (e.status === 'partial' || e.status === 'complete'));
    expect(done.map((e) => e.depth)).toEqual([12, 18]);
    expect(done.at(-1)).toMatchObject({ status: 'complete', target: 'deep', passes: 2 });
    expect((await src.getBundle(target.id)).analysis.depth).toBe(18);
    const row = (await src.listLibrary({ limit: 40 })).find((r) => r.id === target.id)!;
    expect(row.analysis_depth).toBe(18);
  });

  it('deepens a stored analysis by running only the missing rung', async () => {
    const src = new PreviewSource(40, 0);
    const target = (await src.listLibrary({ limit: 40 })).find((r) => !r.analysed)!;
    await src.requestAnalysis(target.id, 'deep');
    await vi.advanceTimersByTimeAsync(30_000);
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));
    await src.requestAnalysis(target.id, 'maximum');
    await vi.advanceTimersByTimeAsync(30_000);
    const done = events.filter((e) => e.index == null && (e.status === 'partial' || e.status === 'complete'));
    expect(done.map((e) => [e.pass, e.depth, e.status])).toEqual([[2, 24, 'complete']]);
    expect((await src.getBundle(target.id)).analysis.depth).toBe(24);
    // Nothing left to do: a repeat is answered at once.
    events.length = 0;
    await src.requestAnalysis(target.id, 'maximum');
    expect(events.map((e) => e.status)).toEqual(['complete']);
  });

  it('runs a batch one game at a time, tells the queue apart and measures the pace', async () => {
    const src = new PreviewSource(40, 0);
    const rows = (await src.listLibrary({ limit: 40 })).filter((r) => !r.analysed).slice(0, 3);
    const snapshots: QueueSnapshot[] = [];
    await src.onAnalysisQueue((s) => snapshots.push(s));
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));

    const report = await src.requestAnalysisBatch([...rows.map((r) => r.id), 'nope', rows[0]!.id], 'fast');
    expect(report).toEqual({ queued: 3, already_queued: 1, already_running: 0, missing: ['nope'] });
    // One event for the whole batch (everything waiting), then one when the first game starts.
    expect(snapshots[0]).toMatchObject({ active: null, queuedCount: 3 });
    expect(snapshots[1]?.active?.id).toBe(rows[0]!.id);
    expect(snapshots[1]?.queuedCount).toBe(2);
    expect(await src.analysisQueue()).toMatchObject({ paused: false, queuedCount: 2 });

    await vi.advanceTimersByTimeAsync(60_000);
    const order = events.filter((e) => e.status === 'complete').map((e) => e.gameId);
    expect(order).toEqual(rows.map((r) => r.id));
    const last = snapshots.at(-1)!;
    expect(last.active).toBeNull();
    expect(last.queuedCount).toBe(0);
    expect(last.msPerPosition[0]).toBeGreaterThan(0);
    expect(last.msPerPosition[2]).toBeNull();
  });

  it('runs a prioritised game while the queue stays paused, as the settings say', async () => {
    const src = new PreviewSource(40, 0);
    const [a, b, c] = (await src.listLibrary({ limit: 40 })).filter((r) => !r.analysed).map((r) => r.id) as [string, string, string];
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));
    const complete = () => events.filter((e) => e.status === 'complete').map((e) => e.gameId);
    await src.requestAnalysisBatch([a, b, c], 'fast');
    await vi.advanceTimersByTimeAsync(700);
    await src.pauseAnalysis();

    expect(await src.prioritiseAnalysis(c)).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(complete()).toEqual([]);
    // Stepping through another game's moves leaves the order alone.
    expect(await src.prioritiseAnalysis(b, false, 4)).toBe(false);
    expect((await src.analysisQueue()).queued.map((entry) => entry.id).indexOf(c)).toBe(0);
    expect(await src.prioritiseAnalysis(c, true)).toBe(true);
    expect(await src.analysisQueue()).toMatchObject({ paused: true, active: { id: c }, letThrough: [c] });
    await vi.advanceTimersByTimeAsync(20_000);
    expect(complete()).toEqual([c]);
    expect(await src.analysisQueue()).toMatchObject({ paused: true, active: { id: a }, queuedCount: 1 });

    // The game the pause stopped halfway goes on as well when it is asked for.
    expect(await src.prioritiseAnalysis(a, true)).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(complete()).toEqual([c, a]);

    await src.setSettings({ ...(await src.getSettings()), queue_prioritise_paused: 'wait' });
    expect(await src.prioritiseAnalysis(b, true)).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(complete()).toEqual([c, a]);
    await src.setSettings({ ...(await src.getSettings()), queue_prioritise_paused: 'resume' });
    expect(await src.prioritiseAnalysis(b, true)).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(complete()).toEqual([c, a, b]);
    expect((await src.analysisQueue()).paused).toBe(false);
  });

  it('pauses between positions, resumes where it stopped and cancels everything', async () => {
    const src = new PreviewSource(40, 0);
    const rows = (await src.listLibrary({ limit: 40 })).filter((r) => !r.analysed).slice(0, 3);
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));
    await src.requestAnalysisBatch(rows.map((r) => r.id), 'deep');
    await vi.advanceTimersByTimeAsync(1_000);
    await src.pauseAnalysis();
    await vi.advanceTimersByTimeAsync(300);
    const seen = events.length;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(events.length).toBe(seen);
    expect((await src.analysisQueue()).paused).toBe(true);
    await src.resumeAnalysis();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(events.length).toBeGreaterThan(seen);

    expect(await src.cancelAllAnalysis()).toBe(3);
    expect(await src.cancelAllAnalysis()).toBe(0);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(events.filter((e) => e.status === 'complete')).toHaveLength(0);
    expect(await src.analysisQueue()).toMatchObject({ active: null, queuedCount: 0 });
  });

  it('cancels a queued game and reports it', async () => {
    const src = new PreviewSource(20, 0);
    const target = (await src.listLibrary({ limit: 20 })).find((r) => !r.analysed)!;
    const events: AnalysisProgress[] = [];
    await src.onAnalysisProgress((p) => events.push(p));
    await src.requestAnalysis(target.id);
    expect(await src.requestAnalysis(target.id)).toMatch(/already_/);
    expect(await src.cancelAnalysis(target.id)).toBe(true);
    expect(await src.cancelAnalysis(target.id)).toBe(false);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(events.at(-1)?.status).toBe('cancelled');
    expect(events.some((e) => e.status === 'complete')).toBe(false);
  });
});

describe('PreviewSource settings and the during-game warning', () => {
  it('refuses to turn the during-game analysis on without the acknowledgement', async () => {
    const src = new PreviewSource(5, 0);
    const s = await src.getSettings();
    expect(s.sealed_live).toBe(false);
    await expect(src.setSettings({ ...s, sealed_live: true })).rejects.toThrow(/acknowledged_warning/);
    expect((await src.getSettings()).sealed_live).toBe(false);
    const saved = await src.setSettings({ ...s, sealed_live: true }, { acknowledgedWarning: true });
    expect(saved.sealed_live).toBe(true);
    // Saving something else while it is on needs no new acknowledgement; turning it off never does.
    expect((await src.setSettings({ ...saved, theme: 'light' })).sealed_live).toBe(true);
    expect((await src.setSettings({ ...saved, sealed_live: false })).sealed_live).toBe(false);
  });

  it('serves the warning text with the policy quotes verbatim', async () => {
    const src = new PreviewSource(5, 0);
    const w = await src.sealedLiveWarning();
    expect(w.warning).toBe(PREVIEW_SEALED_LIVE_WARNING);
    expect(w.warning).toContain('"Do not use chess engines, software of any kind, bots, plugins, browser extensions, or any tools that analyze positions during play."');
    expect(w.warning).toContain('"Do not perform any automated analysis or "blunder checking" of your games in progress."');
    expect(w.warning).toContain('Games against chess.com\'s bots are explicitly exempt');
    expect(w.warning).toContain('your own decision');
    expect(w.acknowledgement_required).toBe(true);
  });

  it('starts from the documented defaults', async () => {
    const s = await new PreviewSource(5, 0).getSettings();
    expect(s.theme).toBe(DEFAULT_SETTINGS.theme);
    expect(s.sealed_live).toBe(false);
    expect(s.analysis_depth).toBe('deep');
    expect(s.engine_threads ?? null).toBeNull();
  });

  it('checks the days until a missed puzzle returns and uses them for the next miss', async () => {
    const src = new PreviewSource(5, 0);
    const s = await src.getSettings();
    expect(s.missed_puzzle_delay).toEqual({ days: 1, up_to: null });
    await expect(src.setSettings({ ...s, missed_puzzle_delay: { days: 5, up_to: 2 } })).rejects.toThrow('missed puzzles');
    await src.setSettings({ ...s, missed_puzzle_delay: { days: 4, up_to: null } });
    // An older caller does not know the setting: absent means unchanged.
    expect((await src.setSettings({ ...s, missed_puzzle_delay: undefined })).missed_puzzle_delay).toEqual({ days: 4, up_to: null });
    const [puzzle] = await src.listPuzzles({ limit: 1 });
    const before = Date.now();
    const { due_at } = await src.recordPuzzleAttempt(puzzle!.id, false, 'daily', false);
    expect(Math.floor((due_at! - before) / 86_400_000)).toBe(4);
  });

  it('keeps the threads setting within the machine and reports it', async () => {
    const src = new PreviewSource(5, 0);
    const s = await src.getSettings();
    expect((await src.engineStatus()).threads).toBe(2);
    expect((await src.setSettings({ ...s, engine_threads: 4 })).engine_threads).toBe(4);
    expect((await src.engineStatus()).threads).toBe(4);
    expect((await src.setSettings({ ...s, engine_threads: 99 })).engine_threads).toBe((await src.engineStatus()).max_threads);
    expect((await src.setSettings({ ...s, engine_threads: 0 })).engine_threads).toBe(1);
  });

  it('reads the current Ply Link registration before and after explicit changes', async () => {
    const src = new PreviewSource(5, 0);
    expect((await src.linkHostStatus()).installed).toBe(false);
    await src.installLinkHost();
    expect((await src.linkHostStatus()).installed).toBe(true);
    await src.uninstallLinkHost();
    expect((await src.linkHostStatus()).installed).toBe(false);
  });

  it('registers Ply Link per browser and validates the Chromium extension id', async () => {
    const src = new PreviewSource(5, 0);
    const id = 'abcdefghijklmnopabcdefghijklmnop';
    const initial = await src.linkHostStatus();
    expect(initial.browsers.map((b) => b.browser)).toEqual(['firefox', 'chrome', 'edge', 'brave', 'chromium']);
    expect(initial.browsers.every((b) => !b.installed)).toBe(true);

    expect((await src.installLinkHost('chrome')).browsers[1]!.extension_id).toBe(initial.pinned_chromium_extension_id);
    await src.uninstallLinkHost('chrome');
    await expect(src.installLinkHost('chrome', '*')).rejects.toThrow('32 letters');
    await expect(src.installLinkHost('chrome', `chrome-extension://${id}/`)).rejects.toThrow('32 letters');

    const chrome = await src.installLinkHost('chrome', id);
    const chromeRow = chrome.browsers.find((b) => b.browser === 'chrome')!;
    expect(chromeRow.installed).toBe(true);
    expect(chromeRow.extension_id).toBe(id);
    expect(chromeRow.registry_key).toBe('HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\openply_link');
    expect(chrome.installed).toBe(false);

    // Idempotent: installing again changes nothing.
    expect(await src.installLinkHost('chrome', id)).toEqual(chrome);

    const both = await src.installLinkHost('firefox');
    expect(both.installed).toBe(true);
    const removed = await src.uninstallLinkHost('chrome');
    expect(removed.browsers.find((b) => b.browser === 'chrome')!.installed).toBe(false);
    expect(removed.installed).toBe(true);
    expect(await src.uninstallLinkHost('chrome')).toEqual(removed);
  });

  it('supports checking Releases (none yet) and Branch updates in preview mode', async () => {
    const src = new PreviewSource(5, 0);
    const rel = await src.updaterCheck('releases');
    expect(rel.status).toBe('no_releases');

    const branches = await src.updaterListBranches();
    expect(branches[0]?.name).toBe('main');

    const mainCheck = await src.updaterCheck('branch', 'main');
    expect(mainCheck.status).toBe('up_to_date');

    const devCheck = await src.updaterCheck('branch', 'dev');
    expect(devCheck.status).toBe('update_available');

    const started = await src.updaterStart('branch', 'dev');
    expect(started.job.phase).toBe('ready_to_install');
    expect(started.job.target_label).toContain('dev');
  });
});

describe('PreviewSource import and accounts', () => {
  const pgn = (n: number, white = 'a') => `[Event "t${n}"]\n[White "${white}"]\n[Black "b"]\n[Result "1-0"]\n[UTCDate "2026.11.2${n}"]\n\n1. e4 e5 2. Nf3 Nc6 1-0`;

  it('imports new games, skips duplicates and reports bad ones', async () => {
    const src = new PreviewSource(5, 0);
    const text = `${pgn(1)}\n\n${pgn(2)}\n\n[Event "bad"]\n[White "x"]\n[Black "y"]\n\n1. e4 e4 2. zz 1-0`;
    const first = await src.importPgn(text, 'lichess');
    expect(first.parsed).toBe(3);
    expect(first.inserted).toBe(2);
    expect(first.errors).toHaveLength(1);
    const again = await src.importPgn(pgn(1), 'lichess');
    expect(again.duplicates).toBe(1);
    expect((await src.getGame(again.game_id!)).white.name).toBe('a');
    expect(again.inserted).toBe(0);
  });

  it('cannot analyse a browser-imported game and says so', async () => {
    vi.useFakeTimers();
    try {
      const src = new PreviewSource(5, 0);
      await src.importPgn(pgn(3, 'zed'));
      const row = (await src.listLibrary({ player: 'zed', limit: 5 }))[0]!;
      const events: AnalysisProgress[] = [];
      await src.onAnalysisProgress((p) => events.push(p));
      await src.requestAnalysis(row.id);
      await vi.advanceTimersByTimeAsync(2000);
      expect(events.at(-1)?.status).toBe('failed');
    } finally {
      vi.useRealTimers();
    }
  });

  it('splits a PGN file into games on blank-line-separated Event tags', () => {
    expect(splitPgn(`${pgn(1)}\n\n${pgn(2)}`)).toHaveLength(2);
    expect(splitPgn('')).toEqual([]);
  });

  it('imports escaped headers, setup FEN, variations, notes and distinguishes games on the same day', async () => {
    const src = new PreviewSource(5, 0);
    const fen = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    const gameA = `[Event "Club \\"A\\" \\\\ 2026"]\n[Site "OpenPly"]\n[Date "2026.12.28"]\n[Round "-"]\n[White "Alice \\"Ace\\""]\n[Black "Bob \\\\ Jr"]\n[Result "1-0"]\n[SetUp "1"]\n[FEN "${fen}"]\n[OpenPlyLocalOnly "1"]\n\n1... e5 (1... c5 {sicilian}) 2. Qh5 1-0`;
    const gameB = gameA.replace('2. Qh5', '2. Nf3');

    const first = await src.importPgn(gameA);
    expect(first.errors).toEqual([]);
    expect(first.inserted).toBe(1);
    const stored = await src.getGame(first.game_id!);
    expect(stored.white.name).toBe('Alice "Ace"');
    expect(stored.black.name).toBe('Bob \\ Jr');
    expect(stored.initial_fen).toBe(fen);
    expect(stored.moves.map((m) => m.san)).toEqual(['e5', 'Qh5']);

    await src.setGameOwnerOverride(first.game_id!, 'white');
    const row = (await src.listLibrary({ player: 'Ace', limit: 5 }))[0]!;
    expect(row.owner_side).toBe('white');
    expect(row.user_color).toBe('w');

    const dup = await src.importPgn(gameA);
    expect(dup.duplicates).toBe(1);
    expect(dup.game_id).toBe(first.game_id);

    const second = await src.importPgn(gameB);
    expect(second.inserted).toBe(1);
    expect(second.game_id).not.toBe(first.game_id);

    expect((await src.getEditablePgn(first.game_id!)).pgn).toContain('(1... c5 {sicilian})');
    expect(await src.gameIsLocalOnly(first.game_id!)).toBe(true);
    expect(await src.gameIsLocalOnly(second.game_id!)).toBe(true);
    expect(await src.positionIsLocalOnly('rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b')).toBe(true);
  });

  it('dedupes a game with an unknown date and keeps it local-only when saved from a screenshot', async () => {
    const src = new PreviewSource(0, 0);
    const pgn = '[Event "Club night"]\n[Date "????.??.??"]\n[White "No Date"]\n[Black "Other"]\n[Result "*"]\n\n1. d4 d5 *';
    const first = await src.importPgn(pgn);
    expect(first.inserted).toBe(1);
    expect(await src.gameIsLocalOnly(first.game_id!)).toBe(false);
    expect(await src.positionIsLocalOnly('rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b')).toBe(false);

    const again = await src.importPgn(pgn);
    expect(again.duplicates).toBe(1);
    expect(again.game_id).toBe(first.game_id);

    const marked = `[Event "Club night"]\n[OpenPlyLocalOnly "1"]\n[White "No Date"]\n[Black "Other"]\n[Result "*"]\n\n1. d4 d5 *`;
    const local = await src.importPgn(marked);
    expect(local.duplicates).toBe(1);
    expect(await src.gameIsLocalOnly(first.game_id!)).toBe(true);
    expect((await src.getEditablePgn(first.game_id!)).pgn).toContain('OpenPlyLocalOnly');
  });

  it('links, lists and removes accounts', async () => {
    const src = new PreviewSource(5, 0);
    const before = await src.listAccounts();
    const a = await src.addAccount('chesscom', ' hikaru ');
    expect(a.username).toBe('hikaru');
    expect((await src.listAccounts()).length).toBe(before.length + 1);
    await src.removeAccount('chesscom', 'hikaru', 'none');
    expect((await src.listAccounts()).length).toBe(before.length);
    await expect(src.addAccount('chesscom', '  ')).rejects.toThrow(/username/);
  });

  it('stores an auto-sync interval per account and validates it like the backend', async () => {
    const src = new PreviewSource(5, 0);
    await src.addAccount('chesscom', 'hikaru');
    await src.setAccountAutoSync('chesscom', 'HIKARU', 30);
    const listed = (await src.listAccounts()).find((a) => a.username === 'hikaru');
    expect(listed?.auto_sync_minutes).toBe(30);
    await src.setAccountAutoSync('chesscom', 'hikaru', null);
    expect((await src.listAccounts()).find((a) => a.username === 'hikaru')?.auto_sync_minutes).toBeNull();
    await expect(src.setAccountAutoSync('chesscom', 'hikaru', 1)).rejects.toThrow(/5 minutes/);
    await expect(src.setAccountAutoSync('lichess', 'nobody', 60)).rejects.toThrow(/not a linked account/);
  });

  it('only fetches games newer than the last sync, so a quick re-sync finds little', async () => {
    const src = new PreviewSource(5, 0);
    const first = await src.syncAccount('chesscom', 'hikaru');
    expect(first.inserted).toBeGreaterThanOrEqual(6);
    const again = await src.syncAccount('chesscom', 'hikaru');
    expect(again.inserted).toBeLessThanOrEqual(1);
    const rows = await src.listLibrary({ limit: 100 });
    expect(rows.every((r) => (r.started_at ?? 0) <= Date.now())).toBe(true);
  });

  it('emits live sync totals for the account being imported', async () => {
    const src = new PreviewSource(5, 0);
    const events: { platform: string; username: string; fetched: number; inserted: number }[] = [];
    await src.onSyncProgress((progress) => events.push(progress));
    const outcome = await src.syncAccount('lichess', 'DrNykterstein');
    expect(events.length).toBeGreaterThan(2);
    expect(events[0]).toEqual({ platform: 'lichess', username: 'DrNykterstein', fetched: 0, inserted: 0 });
    expect(events.at(-1)).toEqual({ platform: 'lichess', username: 'DrNykterstein', fetched: outcome.fetched, inserted: outcome.inserted });
  });
});

describe('PreviewSource.gradeBranchMove parity', () => {
  it('classifies opening plies as Book with opening/is_last_book, complete headline, and bookWhy, and grades non-book moves', async () => {
    const src = new PreviewSource(20, 0);
    const rows = await src.listLibrary({ analysed_only: true, limit: 20 });
    let bundle = await src.getBundle(rows[0]!.id);
    let bookEnd = 0;
    for (const row of rows) {
      const candidate = await src.getBundle(row.id);
      const history = previewOpeningHistory(candidate.game);
      let last = 0;
      for (let i = 1; i < history.length; i++) if (history[i]) last = i;
      if (last >= 2 && candidate.game.moves.length > last + 2) {
        bundle = candidate;
        bookEnd = last;
        break;
      }
    }
    const game = bundle.game;
    expect(bookEnd).toBeGreaterThanOrEqual(2);

    const evalFor = (plyIndex: number) => {
      const pos = bundle.positions[plyIndex]!;
      return {
        fen: pos.fen_before,
        depth: pos.depth,
        lines: pos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: pos.depth, nodes: null })),
      };
    };

    const first = game.moves[0]!;
    const firstGrade = await src.gradeBranchMove({
      game,
      ply: 1,
      uci: first.uci,
      san: first.san,
      fenBefore: bundle.positions[0]!.fen_before,
      before: evalFor(0),
      after: evalFor(1),
    });
    expect(firstGrade.analysis.class).toBe('book');
    expect(firstGrade.opening?.name).toBeTruthy();
    expect(firstGrade.is_last_book).toBe(false);
    expect(spansToPlain(firstGrade.note!.headline, 'book', DEFAULT_SETTINGS)).toBe(`${first.san} is book`);
    expect(spansToPlain(firstGrade.note!.why, 'book', DEFAULT_SETTINGS).length).toBeGreaterThan(20);

    const lastBookMove = game.moves[bookEnd - 1]!;
    const lastBookGrade = await src.gradeBranchMove({
      game,
      ply: bookEnd,
      uci: lastBookMove.uci,
      san: lastBookMove.san,
      fenBefore: bundle.positions[bookEnd - 1]!.fen_before,
      before: evalFor(bookEnd - 1),
      after: evalFor(bookEnd),
    });
    expect(lastBookGrade.analysis.class).toBe('book');
    expect(lastBookGrade.opening?.name).toBeTruthy();
    expect(lastBookGrade.is_last_book).toBe(true);
    expect(spansToPlain(lastBookGrade.note!.why, 'book', DEFAULT_SETTINGS)).toContain('last book move');

    // Beyond book moves: non-book classification & feedback with complete headline.
    const outPly = Math.min(bookEnd + 2, game.moves.length - 1);
    const outMove = game.moves[outPly - 1]!;
    const nonBook = await src.gradeBranchMove({
      game,
      ply: outPly,
      uci: outMove.uci,
      san: outMove.san,
      fenBefore: bundle.positions[outPly - 1]!.fen_before,
      before: evalFor(outPly - 1),
      after: evalFor(outPly),
    });
    expect(nonBook.analysis.class).not.toBe('book');
    expect(nonBook.opening).toBeNull();
    expect(nonBook.is_last_book).toBe(false);
    const nonBookHeadline = spansToPlain(nonBook.note!.headline, nonBook.analysis.class, DEFAULT_SETTINGS);
    expect(nonBookHeadline).not.toMatch(/\bis\s*$/);
    expect(nonBook.note!.why.length).toBeGreaterThan(0);

    // Out-of-range ply (0) falls back safely to ply === 1 without claiming mainline opening metadata.
    const outOfRange = await src.gradeBranchMove({
      game,
      ply: 0,
      uci: first.uci,
      san: first.san,
      fenBefore: bundle.positions[0]!.fen_before,
      before: evalFor(0),
      after: evalFor(1),
    });
    expect(outOfRange.analysis.ply).toBe(1);
    expect(outOfRange.opening).toBeNull();
    expect(outOfRange.is_last_book).toBe(false);
  });
});

describe('PreviewSource.getReviewSeed and onAnalysisPartial', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('returns openings, positions, grades, sources, live_count, and total_positions respecting cloud_evals vs local/live positions', async () => {
    const src = new PreviewSource(40, 0);
    const rows = await src.listLibrary({ limit: 40 });
    const unanalysed = rows.find((r) => !r.analysed)!;
    const analysed = rows.find((r) => r.analysed)!;

    // Unanalysed with cloud_evals: false -> openings hydrated, no cloud positions/grades.
    const defaultSettings = await src.getSettings();
    expect(defaultSettings.cloud_evals).toBe(false);
    const seedNoCloud = await src.getReviewSeed(unanalysed.id);
    expect(seedNoCloud.total_positions).toBe((await src.getGame(unanalysed.id)).moves.length + 1);
    expect(seedNoCloud.openings).toHaveLength(seedNoCloud.total_positions);
    expect(seedNoCloud.openings.some((o) => o !== null)).toBe(true);
    expect(seedNoCloud.positions).toEqual({});
    expect(seedNoCloud.grades).toEqual({});
    expect(seedNoCloud.sources).toEqual({});
    expect(seedNoCloud.live_count).toBe(0);

    // Unanalysed with cloud_evals: true -> cloud positions & grades populated with 'lichess' source.
    await src.setSettings({ ...defaultSettings, cloud_evals: true });
    const seedWithCloud = await src.getReviewSeed(unanalysed.id);
    expect(Object.keys(seedWithCloud.positions).length).toBeGreaterThan(0);
    expect(Object.keys(seedWithCloud.grades).length).toBeGreaterThan(0);
    expect(seedWithCloud.sources?.[0]).toBe('lichess');
    expect(seedWithCloud.live_count).toBe(0);
    expect(seedWithCloud.grades[1]?.analysis.class).toBe('book');
    expect(seedWithCloud.grades[1]?.note?.why.length).toBeGreaterThan(0);

    // Analysed game with cloud_evals: false -> local positions & grades still returned with 'desktop' source.
    await src.setSettings({ ...defaultSettings, cloud_evals: false });
    const seedAnalysed = await src.getReviewSeed(analysed.id);
    expect(Object.keys(seedAnalysed.positions).length).toBe(seedAnalysed.total_positions);
    const expectedGradedCount = Array.from({ length: seedAnalysed.total_positions - 1 }, (_, i) => i + 1)
      .filter((ply) => seedAnalysed.positions[ply - 1]?.lines.length && seedAnalysed.positions[ply]?.lines.length)
      .length;
    expect(expectedGradedCount).toBeGreaterThan(10);
    expect(Object.keys(seedAnalysed.grades).length).toBe(expectedGradedCount);
    expect(seedAnalysed.sources?.[0]).toBe('desktop');
    expect(seedAnalysed.live_count).toBe(0);
  });

  it('emits onAnalysisPartial during simulated Pass 0, exposes live positions via getReviewSeed, and preserves prioritiseAnalysis', async () => {
    const src = new PreviewSource(40, 0);
    const rows = await src.listLibrary({ unanalysed_only: true, limit: 10 });
    const [a, target] = rows as [typeof rows[number], typeof rows[number]];
    const partials: AnalysisPartialEvent[] = [];
    const off = src.onAnalysisPartial((ev) => partials.push(ev));

    await src.requestAnalysisBatch([a.id, target.id], 'fast');
    await vi.advanceTimersByTimeAsync(700);
    await src.pauseAnalysis();

    // Preserves prioritiseAnalysis(id, asked, focusPly) semantics.
    expect(await src.prioritiseAnalysis(target.id, true, 6)).toBe(true);
    expect(await src.analysisQueue()).toMatchObject({ paused: true, active: { id: target.id }, letThrough: [target.id] });

    // Advance partway through Pass 0 so live positions are seeded before Pass 0 finishes.
    await vi.advanceTimersByTimeAsync(750);
    const targetPartials = partials.filter((ev) => ev.game_id === target.id);
    expect(targetPartials.length).toBeGreaterThan(0);
    expect(targetPartials[0]!.evaluated).toBeGreaterThan(0);
    expect(targetPartials[0]!.total).toBeGreaterThan(targetPartials[0]!.evaluated);

    const midSeed = await src.getReviewSeed(target.id);
    expect(midSeed.live_count).toBeGreaterThan(0);
    expect(midSeed.sources?.[0]).toBe('desktop');
    expect(Object.keys(midSeed.grades).length).toBeGreaterThan(0);

    off();
    const countAfterOff = partials.length;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(partials.length).toBe(countAfterOff);
  });
});

describe('PreviewSource batch PGN export', () => {
  const options = {
    include_grades: true,
    selected_classes: ['blunder', 'mistake'],
    include_evals: true,
    include_clocks: true,
    include_coach_notes: true,
  };

  function captureDownload() {
    const blobs: Blob[] = [];
    const clicks: { download: string }[] = [];
    vi.stubGlobal('document', {
      createElement: () => {
        const link = { href: '', download: '', click: () => clicks.push({ download: link.download }) };
        return link;
      },
    });
    const create = vi.spyOn(URL, 'createObjectURL').mockImplementation((blob) => {
      blobs.push(blob as Blob);
      return 'blob:preview-export';
    });
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    return { blobs, clicks, create, revoke };
  }

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('writes analysed and plain games, reports missing ones and reports progress', async () => {
    const capture = captureDownload();
    try {
      const src = new PreviewSource(40, 0);
      const rows = await src.listLibrary({ limit: 100 });
      const analysed = rows.find((row) => row.analysed)!;
      const plain = rows.find((row) => !row.analysed)!;
      const progress: [number, number][] = [];
      const result = await src.exportLibraryPgn({
        ids: [analysed.id, plain.id, 'missing-game'],
        options,
        filename: 'selected.pgn',
      }, (done, total) => progress.push([done, total]));
      expect(result).toEqual({
        exported: 2,
        plain: 1,
        failed: [{ game_id: 'missing-game', error: expect.any(String) }],
        cancelled: false,
      });
      expect(progress).toEqual([[0, 3], [1, 3], [2, 3], [3, 3]]);
      expect(capture.clicks).toEqual([{ download: 'selected.pgn' }]);
      expect(capture.blobs).toHaveLength(1);
      const pgn = await capture.blobs[0]!.text();
      expect(pgn).toContain('[%eval ');
      expect(pgn).toContain('[%clk ');
      const plainPgn = (await src.getEditablePgn(plain.id)).pgn.trim();
      expect(plainPgn).not.toContain('[%eval ');
      expect(pgn).toContain(plainPgn);
    } finally {
      capture.create.mockRestore();
      capture.revoke.mockRestore();
    }
  });

  it('cancels between games and leaves no download', async () => {
    const capture = captureDownload();
    try {
      const src = new PreviewSource(40, 0);
      const rows = await src.listLibrary({ limit: 2 });
      const abort = new AbortController();
      const result = await src.exportLibraryPgn({
        ids: rows.map((row) => row.id),
        options,
        filename: 'selected.pgn',
      }, (done) => {
        if (done === 1) abort.abort();
      }, abort.signal);
      expect(result).toEqual({ exported: 0, plain: 0, failed: [], cancelled: true });
      expect(capture.create).not.toHaveBeenCalled();
      expect(capture.clicks).toEqual([]);
    } finally {
      capture.create.mockRestore();
      capture.revoke.mockRestore();
    }
  });
});
