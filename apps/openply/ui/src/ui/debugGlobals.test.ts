import { describe, expect, it } from 'vitest';
import { exposeDebugGlobals } from './debugGlobals';

describe('exposeDebugGlobals (audit 05, finding 7)', () => {
  it('never publishes console handles in the desktop app build', () => {
    expect(exposeDebugGlobals(false, true)).toBe(false);
  });

  it('keeps them for development and the browser preview', () => {
    expect(exposeDebugGlobals(true, true)).toBe(true);
    expect(exposeDebugGlobals(false, false)).toBe(true);
  });
});
