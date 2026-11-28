import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { isSpoilerHidden, recordSpoilerChoice, summarizeSpoilerChoices, type SpoilerChoice } from './spoilerFree';

describe('spoiler-free replay', () => {
  it('hides spoilers before reveal and summarizes original vs chosen moves afterward', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    expect(isSpoilerHidden({ spoilerFree: { side: 'both', revealed: false, choices: {} } })).toBe(true);
    expect(isSpoilerHidden({ spoilerFree: { side: 'both', revealed: true, choices: {} } })).toBe(false);

    const orig1 = bundle.game.moves[0]!;
    const c1 = recordSpoilerChoice(bundle, 1, orig1.uci)!;
    expect(c1.matchedOriginal).toBe(true);
    expect(c1.chosenSan).toBe(orig1.san);

    const c2 = recordSpoilerChoice(bundle, 2, 'a7a6');
    expect(c2).not.toBeNull();
    const choices: Record<number, SpoilerChoice> = { 1: c1 };
    if (c2) choices[2] = c2;
    const summary = summarizeSpoilerChoices(choices);
    expect(summary.total).toBe(c2 ? 2 : 1);
    expect(summary.matchedOriginal).toBe(1);
  });
});
