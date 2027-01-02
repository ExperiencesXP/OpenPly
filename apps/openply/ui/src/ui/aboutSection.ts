import { t as tr } from '../i18n';
import { escapeHtml } from './icons';

/**
 * OpenPly's own pages. The desktop opens exactly these (`OWN_PAGES` in wikibooks.rs), and only on a
 * click; a new page has to be added in both places.
 */
export const OWN_PAGES = {
  website: 'https://openply.app/',
  /** Forwarded by the website, so a new invite also works in versions already installed. */
  discord: 'https://openply.app/discord',
  source: 'https://github.com/ExperiencesXP/OpenPly',
  report: 'https://github.com/ExperiencesXP/OpenPly/issues',
  releases: 'https://github.com/ExperiencesXP/OpenPly/releases',
} as const;

export function aboutSection(): string {
  const row = (url: string, label: string, hint: string, button: string) =>
    `<div class="set-row"><div class="set-text"><span class="set-label">${escapeHtml(label)}</span><span class="set-hint">${escapeHtml(hint)}</span></div><a class="chip-btn" href="${url}" target="_blank" rel="noopener noreferrer" aria-label="${escapeHtml(`${label}: ${button}`)}">${escapeHtml(button)}</a></div>`;
  return `<section><h3>${escapeHtml(tr('about.title'))}</h3>
    ${row(OWN_PAGES.website, tr('about.website'), tr('about.websiteHint'), 'openply.app')}
    ${row(OWN_PAGES.discord, tr('about.discord'), tr('about.discordHint'), 'Discord')}
    ${row(OWN_PAGES.report, tr('about.report'), tr('about.reportHint'), tr('about.open'))}
    ${row(OWN_PAGES.source, tr('about.source'), tr('about.sourceHint'), 'GitHub')}
  </section>`;
}
