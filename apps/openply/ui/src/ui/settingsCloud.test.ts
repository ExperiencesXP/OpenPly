import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../data/types';
import { cloudSection } from './settings';

/** `aria-checked` of the switch whose `data-key` is `key`. */
function switchState(html: string, key: string): string | undefined {
  const tag = [...html.matchAll(/<button[^>]*>/g)]
    .map((match) => match[0])
    .find((button) => button.includes(`data-key="${key}"`));
  return tag ? /aria-checked="([a-z]+)"/.exec(tag)?.[1] : undefined;
}

describe('cloud evaluations settings', () => {
  it('renders four switches, all off by default', () => {
    const html = cloudSection(DEFAULT_SETTINGS);
    expect(switchState(html, 'cloud_evals')).toBe('false');
    expect(switchState(html, 'cloud_cdb_evals')).toBe('false');
    expect(switchState(html, 'cloud_import_evals')).toBe('false');
    expect(switchState(html, 'opening_wikibooks')).toBe('false');
    expect(html).toContain('Use Lichess cloud evaluations');
    expect(html).toContain('Use chessdb.cn evaluations');
    expect(html).toContain('when importing Lichess games');
    expect(html).toContain('Fetch opening descriptions from Wikibooks');
    expect(html).toContain('The opening moves on the board are sent to Wikibooks');
  });

  it('says what the lookup is and that it mainly helps openings', () => {
    const html = cloudSection(DEFAULT_SETTINGS);
    expect(html).toContain('lookup, not a search');
    expect(html).toContain('Mainly speeds up openings');
  });

  it('states exactly what is sent once the switch is on', () => {
    const off = cloudSection(DEFAULT_SETTINGS);
    expect(off).toContain('Nothing about your games leaves this computer');

    const on = cloudSection({ ...DEFAULT_SETTINGS, cloud_evals: true });
    expect(on).toContain('aria-checked="true"');
    expect(on).toContain('the FEN of each position');
    expect(on).toContain('nothing else');
    expect(on).not.toContain('Nothing about your games leaves this computer');

    const wikiOnly = cloudSection({ ...DEFAULT_SETTINGS, opening_wikibooks: true });
    expect(switchState(wikiOnly, 'opening_wikibooks')).toBe('true');
    expect(wikiOnly).toContain('en.wikibooks.org');
    expect(wikiOnly).not.toContain('Nothing about your games leaves this computer');
    // With both on, each says what it sends.
    const both = cloudSection({ ...DEFAULT_SETTINGS, cloud_evals: true, opening_wikibooks: true });
    expect(both).toContain('the FEN of each position');
    expect(both).toContain('en.wikibooks.org');
  });

  it('keeps the import switch independent of the lookup switch', () => {
    const html = cloudSection({ ...DEFAULT_SETTINGS, cloud_import_evals: true });
    expect(switchState(html, 'cloud_evals')).toBe('false');
    expect(switchState(html, 'cloud_import_evals')).toBe('true');
    expect(html).not.toContain('Nothing about your games leaves this computer');
  });
});
