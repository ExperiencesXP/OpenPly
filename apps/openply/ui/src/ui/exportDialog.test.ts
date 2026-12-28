import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { FixtureSource } from '../data/fixtureSource';
import { DEFAULT_SETTINGS, type ReviewBundle } from '../data/types';
import { pgnIsLocalOnly } from '../logic/pgnExport';
import { ExportPgnDialog } from './exportDialog';

/** What the dialog would copy after the desktop export failed. */
async function fallback(bundle: ReviewBundle, gameIsLocalOnly: () => Promise<boolean>): Promise<string> {
  const source = {
    exportAnnotatedPgn: vi.fn().mockRejectedValue(new Error('archive unavailable')),
    gameIsLocalOnly,
  } as unknown as AppSource;
  const dialog = { addEventListener: vi.fn(), open: false } as unknown as HTMLDialogElement;
  const view = new ExportPgnDialog(dialog, source, vi.fn(), vi.fn(), () => DEFAULT_SETTINGS) as unknown as {
    bundle: ReviewBundle;
    lastExport: { pgn: string } | null;
    render: () => void;
    refreshPreview: () => Promise<void>;
  };
  view.bundle = bundle;
  view.render = vi.fn();
  await view.refreshPreview();
  return view.lastExport!.pgn;
}

describe('the export that replaces a failed desktop export', () => {
  let bundle: ReviewBundle;
  beforeEach(async () => {
    bundle = await new FixtureSource().getBundle('game-1');
  });

  it('marks a screenshot game, and one whose origin cannot be read', async () => {
    expect(pgnIsLocalOnly(await fallback(bundle, async () => true))).toBe(true);
    expect(pgnIsLocalOnly(await fallback(bundle, async () => { throw new Error('unreadable'); }))).toBe(true);
  });

  it('leaves any other game unmarked', async () => {
    expect(pgnIsLocalOnly(await fallback(bundle, async () => false))).toBe(false);
  });
});
