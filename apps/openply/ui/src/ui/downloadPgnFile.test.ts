import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BLOB_URL_LIFETIME_MS, downloadPgnFile } from './pgnEditDialog';

describe('downloadPgnFile (audit 05, finding 8)', () => {
  const clicked: { href: string; download: string }[] = [];
  let revoke: ReturnType<typeof vi.fn<(url: string) => void>>;

  beforeEach(() => {
    vi.useFakeTimers();
    clicked.length = 0;
    revoke = vi.fn<(url: string) => void>();
    vi.stubGlobal('document', {
      createElement: () => {
        const link = { href: '', download: '', click: () => clicked.push({ href: link.href, download: link.download }) };
        return link;
      },
    });
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:test');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(revoke);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('keeps the blob URL alive long after the click, then releases it', () => {
    downloadPgnFile('1. e4 *', 'game.pgn');
    expect(clicked).toEqual([{ href: 'blob:test', download: 'game.pgn' }]);
    vi.advanceTimersByTime(5_000);
    expect(revoke).not.toHaveBeenCalled();
    vi.advanceTimersByTime(BLOB_URL_LIFETIME_MS);
    expect(revoke).toHaveBeenCalledWith('blob:test');
    expect(BLOB_URL_LIFETIME_MS).toBeGreaterThanOrEqual(30_000);
  });
});
