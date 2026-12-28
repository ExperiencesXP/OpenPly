import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppSource, LibraryPgnExportOptions, LibraryPgnExportResult } from '../data/appTypes';
import { DEFAULT_SETTINGS } from '../data/types';
import { setLanguage } from '../i18n';
import { KEY_EXPORT_CLASSES } from '../logic/pgnExport';
import { LibraryExportDialog, libraryExportResultLines } from './libraryExport';

afterEach(() => setLanguage('en'));

interface DialogInternals {
  ids: string[];
  includeCoachNotes: boolean;
  selectedClasses: Set<string>;
  busy: boolean;
  abort: AbortController | null;
  render: () => void;
  paintProgress: () => void;
  exportGames: () => Promise<void>;
  cancelExport: () => void;
  buildOptions: () => LibraryPgnExportOptions;
}

function makeDialog(source: Partial<AppSource> = {}) {
  const listeners = new Map<string, (event: any) => void>();
  const dialog = {
    open: false,
    addEventListener: (type: string, fn: (event: any) => void) => listeners.set(type, fn),
    close: () => { dialog.open = false; },
    showModal: () => { dialog.open = true; },
  } as unknown as HTMLDialogElement;
  const deps = {
    getSettings: () => DEFAULT_SETTINGS,
    titleOf: (id: string) => `Title ${id}`,
    onToast: vi.fn(),
    onBusy: vi.fn(),
  };
  const view = new LibraryExportDialog(dialog, source as AppSource, deps) as unknown as DialogInternals;
  return { dialog, deps, view, listeners };
}

describe('Library batch export dialog', () => {
  it('uses the single export options and key class preset by default', () => {
    const { view } = makeDialog();
    expect(view.buildOptions()).toEqual({
      include_grades: true,
      selected_classes: KEY_EXPORT_CLASSES,
      include_evals: true,
      include_clocks: true,
      include_coach_notes: false,
    });
  });

  it('updates options from the dialog controls', () => {
    const { view, listeners } = makeDialog();
    view.render = vi.fn();
    const change = listeners.get('change')!;
    change({ target: { name: 'includeCoachNotes', checked: true } });
    change({ target: { name: 'includeClocks', checked: false } });
    change({ target: { name: 'cls', value: 'miss', checked: false } });
    change({ target: { name: 'cls', value: 'best', checked: true } });
    const options = view.buildOptions();
    expect(options.include_coach_notes).toBe(true);
    expect(options.include_clocks).toBe(false);
    expect(options.selected_classes).not.toContain('miss');
    expect(options.selected_classes).toContain('best');
  });

  it('sends selected classes and reports the plain count and failures', async () => {
    const result: LibraryPgnExportResult = {
      exported: 3,
      plain: 1,
      failed: [{ game_id: 'bad', error: 'archive error: unreadable' }],
      cancelled: false,
    };
    const exportLibraryPgn = vi.fn(async (_request: unknown, onProgress?: (done: number, total: number) => void) => {
      onProgress?.(1, 3);
      return result;
    });
    const { view, deps } = makeDialog({ exportLibraryPgn });
    view.ids = ['one', 'two', 'bad'];
    view.includeCoachNotes = true;
    view.selectedClasses = new Set(['blunder']);
    view.render = vi.fn();
    view.paintProgress = vi.fn();

    await view.exportGames();

    expect(exportLibraryPgn).toHaveBeenCalledWith(
      {
        ids: ['one', 'two', 'bad'],
        options: expect.objectContaining({
          include_coach_notes: true,
          selected_classes: ['blunder'],
        }),
        filename: 'openply-selected-games.pgn',
      },
      expect.any(Function),
      expect.any(AbortSignal),
    );
    expect(deps.onBusy.mock.calls.map(([busy]) => busy)).toEqual([true, false]);
    expect(deps.onToast).toHaveBeenCalledWith('PGN exported. 1 game was left out.');
    expect(view.paintProgress).toHaveBeenCalled();
  });

  it('aborts through the signal when the user cancels', async () => {
    let resolveExport!: (value: LibraryPgnExportResult) => void;
    const exportLibraryPgn = vi.fn((_request: unknown, _onProgress?: unknown, signal?: AbortSignal) => {
      expect(signal).toBeInstanceOf(AbortSignal);
      return new Promise<LibraryPgnExportResult>((resolve) => { resolveExport = resolve; });
    });
    const { view, deps } = makeDialog({ exportLibraryPgn });
    view.ids = ['one', 'two'];
    view.render = vi.fn();
    view.paintProgress = vi.fn();

    const pending = view.exportGames();
    const signal = view.abort!.signal;
    expect(signal.aborted).toBe(false);
    view.cancelExport();
    expect(signal.aborted).toBe(true);
    resolveExport({ exported: 0, plain: 0, failed: [], cancelled: true });
    await pending;
    expect(deps.onToast).toHaveBeenLastCalledWith('Export cancelled. No file was written.');
    expect(deps.onBusy).toHaveBeenLastCalledWith(false);
  });

  it('describes results, including plain games and cancelled exports', () => {
    expect(libraryExportResultLines({ exported: 4, plain: 2, failed: [], cancelled: false })).toEqual([
      'Exported 4 games to PGN.',
      '2 games were not analysed and were exported as plain PGN.',
    ]);
    expect(libraryExportResultLines({ exported: 1, plain: 0, failed: [], cancelled: false })).toEqual([
      'Exported 1 game to PGN.',
    ]);
    expect(libraryExportResultLines({ exported: 0, plain: 0, failed: [{ game_id: 'x', error: 'e' }], cancelled: false })).toEqual([
      'No games could be exported.',
    ]);
    expect(libraryExportResultLines({ exported: 0, plain: 0, failed: [], cancelled: true })).toEqual([
      'Export cancelled. No file was written.',
    ]);
  });

  it('translates the result lines', () => {
    setLanguage('de');
    expect(libraryExportResultLines({ exported: 2, plain: 1, failed: [], cancelled: false })).toEqual([
      '2 Partien wurden als PGN exportiert.',
      '1 Partie war nicht analysiert und wurde als einfaches PGN exportiert.',
    ]);
    setLanguage('es');
    expect(libraryExportResultLines({ exported: 2, plain: 2, failed: [], cancelled: false })).toEqual([
      'Se han exportado 2 partidas a PGN.',
      '2 partidas no estaban analizadas y se han exportado como PGN básico.',
    ]);
  });
});
