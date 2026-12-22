import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it } from 'vitest';
import { setLanguage } from '../i18n';
import { gameLink, playerLink } from './library';

afterEach(() => setLanguage('auto'));

const text = (html: string) => html.replace(/<[^>]+>/g, '');
const attr = (html: string, name: string) => new RegExp(` ${name}="([^"]*)"`).exec(html)?.[1];

describe('Library row links', () => {
  it.each([
    ['en', 'Open game', 'Player page for rival'],
    ['es', 'Abrir partida', 'Perfil de rival'],
    ['de', 'Partie öffnen', 'Spielerprofil von rival'],
  ] as const)('names the game and player actions apart in %s', (language, open, player) => {
    setLanguage(language);
    const game = gameLink('game-1', 'Won, against rival');
    expect(text(game)).toBe(open);
    // The accessible name starts with the visible text (WCAG 2.5.3, label in name).
    expect(attr(game, 'aria-label')).toBe(`${open}: Won, against rival`);
    expect(attr(game, 'href')).toBe('#/review/game-1');

    const profile = playerLink('lichess', 'rival');
    expect(text(profile)).toBe('rival');
    expect(attr(profile, 'aria-label')).toBe(player);
    expect(attr(profile, 'title')).toBe(player);
    expect(attr(profile, 'href')).toBe('#/player/lichess/rival');
  });

  it('escapes names and links no player where the source has no player pages', () => {
    expect(gameLink('g', 'against "<b>')).toContain('against &quot;&lt;b&gt;"');
    expect(playerLink('pgn', '<b>')).toBe('&lt;b&gt;');
  });

  it('opens the replay without spoilers while the Library is spoiler-free', () => {
    const hidden = gameLink('game-1', 'result hidden, against rival', true);
    expect(attr(hidden, 'href')).toBe('#/review/game-1?spoiler-free=1');
    expect(text(hidden)).toBe('Open game');
    expect(attr(hidden, 'aria-label')).toBe('Open game: result hidden, against rival');
  });

  it('lets a long owner label wrap inside the result column', () => {
    const css = readFileSync(new URL('../styles/library.css', import.meta.url), 'utf8');
    expect(css).toMatch(/\.lr-res\.has-owner-marker \{[^}]*max-width: 100%;/);
    expect(css).toMatch(/\.lr-owner-marker \{[^}]*white-space: normal;/);
  });

  it('keeps the checkbox gutter out of the game link', () => {
    const css = (file: string) => readFileSync(new URL(`../styles/${file}`, import.meta.url), 'utf8');
    expect(css('library.css')).toMatch(/\.lr-main::after \{[^}]*inset: 0 0 0 var\(--lr-gutter\);/);
    expect(css('batch.css').match(/--lr-gutter: \d+px;\s+padding-left: var\(--lr-gutter\);/g)).toHaveLength(2);
  });
});
