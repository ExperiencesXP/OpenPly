import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AnalysisProgress } from './appTypes';
import { PreviewSource, PREVIEW_SEALED_LIVE_WARNING, splitPgn } from './previewSource';
import { isNotAnalysed } from '../logic/refine';
import { DEFAULT_SETTINGS } from './types';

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
  });

  it('returns complete library rows and sorts by accuracy and owning-side rating', async () => {
    const src = new PreviewSource(120, 0);
    const rows = await src.listLibrary({ limit: 120 });
    const analysed = rows.find((r) => r.analysed && r.accuracy != null)!;
    expect(analysed.white?.name).toBeTruthy();
    expect(analysed.black?.name).toBeTruthy();
    expect(analysed.time_control_raw).toBeTruthy();
    expect(analysed.favourite).toBe(false);
    expect(analysed.analysis_depth).toBe(24);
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

  it('answers an unanalysed game with the backend error text', async () => {
    const src = new PreviewSource(60, 0);
    const rows = await src.listLibrary({ limit: 60 });
    const none = rows.find((r) => !r.analysed)!;
    await expect(src.getBundle(none.id)).rejects.toSatisfy((e) => isNotAnalysed(e));
    const ok = rows.find((r) => r.analysed)!;
    expect((await src.getBundle(ok.id)).analysis.plies.length).toBeGreaterThan(10);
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

    expect(await src.requestAnalysis(target.id)).toBe('queued');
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
    await src.requestAnalysis(target.id);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(seen.map((s) => s.depth)).toEqual([12, 18, 24]);
    expect(seen[0]?.classes).not.toBe(seen[2]?.classes);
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
  });

  it('reads the current Ply Link registration before and after explicit changes', async () => {
    const src = new PreviewSource(5, 0);
    expect((await src.linkHostStatus()).installed).toBe(false);
    await src.installLinkHost();
    expect((await src.linkHostStatus()).installed).toBe(true);
    await src.uninstallLinkHost();
    expect((await src.linkHostStatus()).installed).toBe(false);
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

  it('links, lists and removes accounts', async () => {
    const src = new PreviewSource(5, 0);
    const before = await src.listAccounts();
    const a = await src.addAccount('chesscom', ' hikaru ');
    expect(a.username).toBe('hikaru');
    expect((await src.listAccounts()).length).toBe(before.length + 1);
    await src.removeAccount('chesscom', 'hikaru');
    expect((await src.listAccounts()).length).toBe(before.length);
    await expect(src.addAccount('chesscom', '  ')).rejects.toThrow(/username/);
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
