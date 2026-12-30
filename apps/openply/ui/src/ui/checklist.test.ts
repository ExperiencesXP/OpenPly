import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSource, EngineStatus } from '../data/appTypes';
import { resetReviewProgressStore } from '../data/reviewProgress';
import type { Route } from '../logic/router';
import type { AccountsState } from '../state/accounts';
import { FirstStartChecklist } from './checklist';

class FakeTips {
  enabled = true;
  startTour = vi.fn();
  private listeners = new Set<(event: 'enabled' | 'restart') => void>();

  subscribe(fn: (event: 'enabled' | 'restart') => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  setEnabled(on: boolean): void {
    this.enabled = on;
    for (const fn of this.listeners) fn('enabled');
  }

  restart(): void {
    this.enabled = true;
    for (const fn of this.listeners) fn('restart');
  }
}

class FakeSlot {
  hidden = true;
  innerHTML = '';
  attrs = new Map<string, string>();
  private clickHandler: ((event: Event) => void) | null = null;

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }

  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }

  addEventListener(type: string, fn: (event: Event) => void): void {
    if (type === 'click') this.clickHandler = fn;
  }

  clickAction(action: string): void {
    const target = {
      closest: (sel: string) => (sel === '[data-checklist]' ? { dataset: { checklist: action } } : null),
    };
    this.clickHandler?.({ target } as unknown as Event);
  }
}

const missingEngine: EngineStatus = {
  path: null,
  name: null,
  running: false,
  candidates: [],
  threads: 2,
  hash_mb: 256,
  queued: 0,
  active: null,
};

const readyEngine: EngineStatus = {
  ...missingEngine,
  path: '/usr/bin/stockfish',
  name: 'Stockfish',
};

const emptyAccounts: AccountsState = { loaded: true, error: null, accounts: [], syncing: [], results: {} };

function makeSource(total: number, analysed: number, reviewedCount = 0): AppSource {
  return {
    countLibrary: vi.fn(async (q?: { analysed_only?: boolean }) => (q?.analysed_only ? analysed : total)),
    listReviewProgress: vi.fn(async () => Array.from({ length: reviewedCount }, (_, i) => ({
      gameId: `g-${i}`,
      status: 'in_review' as const,
      keyMomentsTotal: 3,
      examinedPlies: [4],
      examinedVariations: [],
      examinedExplanations: [],
      updatedAt: 1,
    }))),
  } as unknown as AppSource;
}

describe('FirstStartChecklist UI', () => {
  let store: Map<string, string>;

  beforeEach(() => {
    store = new Map();
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => { store.set(key, value); },
      removeItem: (key: string) => { store.delete(key); },
    });
    resetReviewProgressStore();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('stays hidden for existing users who already have engine, games and analysed games', async () => {
    const tips = new FakeTips();
    const slot = new FakeSlot();
    const checklist = new FirstStartChecklist({
      source: makeSource(20, 5),
      tips,
      auto: true,
      go: vi.fn(),
      openFirstGame: vi.fn(async () => {}),
      onChange: vi.fn(),
      onDismiss: vi.fn(),
    });
    checklist.attach(slot as unknown as HTMLElement);
    expect(checklist.status).toBe('pending');
    checklist.setEngine(readyEngine);
    checklist.setAccounts(emptyAccounts);
    await checklist.refreshArchive();

    expect(checklist.visible).toBe(false);
    expect(checklist.status).toBe('inactive');
    expect(slot.hidden).toBe(true);
    checklist.dispose();
  });

  it('shows for a fresh setup, ticks steps from real state, and hides once all three are done', async () => {
    const tips = new FakeTips();
    const go = vi.fn<(r: Route) => void>();
    const openFirstGame = vi.fn(async () => {});
    const slot = new FakeSlot();
    const checklist = new FirstStartChecklist({
      source: makeSource(0, 0),
      tips,
      auto: true,
      go,
      openFirstGame,
      onChange: vi.fn(),
      onDismiss: vi.fn(),
    });
    checklist.attach(slot as unknown as HTMLElement);
    checklist.setEngine(missingEngine);
    checklist.setAccounts(emptyAccounts);
    await checklist.refreshArchive();

    expect(checklist.visible).toBe(true);
    expect(slot.hidden).toBe(false);
    expect(slot.innerHTML).not.toContain('is-done');
    expect(slot.innerHTML).not.toContain('data-checklist="review"');

    // Clicking engine action goes to engine settings.
    slot.clickAction('engine');
    expect(go).toHaveBeenCalledWith({ name: 'settings', section: 'engine' });

    // Finding the engine ticks step 1 automatically.
    checklist.setEngine(readyEngine);
    expect(slot.innerHTML).toContain('class="checklist-step is-done" data-step="engine"');

    // Importing a game ticks step 2 and makes step 3 actionable.
    checklist.setGameCount(1);
    expect(slot.innerHTML).toContain('class="checklist-step is-done" data-step="games"');
    expect(slot.innerHTML).toContain('data-checklist="review"');
    slot.clickAction('review');
    expect(openFirstGame).toHaveBeenCalledOnce();

    // Opening a review ticks step 3 and completes/hides the checklist.
    checklist.noteReviewOpened();
    expect(checklist.visible).toBe(false);
    expect(slot.hidden).toBe(true);
    checklist.dispose();
  });

  it('reuses the tips setting and dismissal, and restart brings it back if steps remain', async () => {
    const tips = new FakeTips();
    const onDismiss = vi.fn();
    const slot = new FakeSlot();
    const checklist = new FirstStartChecklist({
      source: makeSource(0, 0),
      tips,
      auto: true,
      go: vi.fn(),
      openFirstGame: vi.fn(async () => {}),
      onChange: vi.fn(),
      onDismiss,
    });
    checklist.attach(slot as unknown as HTMLElement);
    checklist.setEngine(missingEngine);
    checklist.setAccounts(emptyAccounts);
    await checklist.refreshArchive();
    expect(checklist.visible).toBe(true);

    // Turning tips off hides the checklist too.
    tips.setEnabled(false);
    expect(checklist.visible).toBe(false);
    expect(slot.hidden).toBe(true);

    // Turning tips back on shows it again.
    tips.setEnabled(true);
    expect(checklist.visible).toBe(true);
    expect(slot.hidden).toBe(false);

    // Dismissing hides it and persists.
    slot.clickAction('dismiss');
    expect(onDismiss).toHaveBeenCalledOnce();
    expect(checklist.visible).toBe(false);
    expect(store.get('openply.checklist.dismissed')).toBe('1');

    // Restarting tips brings it back since steps are still undone.
    tips.restart();
    expect(checklist.visible).toBe(true);
    expect(store.has('openply.checklist.dismissed')).toBe(false);
    checklist.dispose();
  });

  it('stays hidden when accounts or review-progress startup queries fail', async () => {
    const tips = new FakeTips();
    const slot = new FakeSlot();
    const failingSource = {
      countLibrary: vi.fn(async () => 0),
      listReviewProgress: vi.fn(async () => { throw new Error('busy'); }),
    } as unknown as AppSource;
    const checklist = new FirstStartChecklist({
      source: failingSource,
      tips,
      auto: true,
      go: vi.fn(),
      openFirstGame: vi.fn(async () => {}),
      onChange: vi.fn(),
      onDismiss: vi.fn(),
    });
    checklist.attach(slot as unknown as HTMLElement);
    checklist.setEngine(missingEngine);
    checklist.setAccounts({ loaded: true, error: 'sqlite locked', accounts: [], syncing: [], results: {} });
    await checklist.refreshArchive();

    expect(checklist.visible).toBe(false);
    expect(checklist.status).toBe('pending');
    expect(slot.hidden).toBe(true);
    checklist.dispose();
  });
});
