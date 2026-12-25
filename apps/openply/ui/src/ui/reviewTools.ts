import { t as tr } from '../i18n';
import { isSpoilerHidden } from '../state/selectors';
import type { AppState } from '../state/store';
import { escapeHtml, icons } from './icons';

/**
 * The review's tool row. One line, always: a few primary tools as chips, everything else in a
 * "More" menu. A tool in the menu that is currently open is promoted to the row so the user can
 * see (and close) what is showing. New review features register here instead of adding chips.
 *
 * Pin, spoiler-free and PGN export are not listed: the top bar already carries them as icons.
 */
export interface ReviewTool {
  id: string;
  action: string;
  icon: string;
  label: string;
  /** One short line under the label in the menu. */
  hint: string;
  tier: 'primary' | 'more';
  pressed: boolean;
  disabled: boolean;
  /** Extra data attributes for the button (already escaped). */
  data?: string;
}

export function reviewTools(s: AppState): ReviewTool[] {
  const spoiler = isSpoilerHidden(s);
  const tools: ReviewTool[] = [
    {
      id: 'compare',
      action: 'openCompare',
      icon: icons.columns(14),
      label: tr('reviewTools.compare'),
      hint: tr('reviewTools.compareHint'),
      tier: 'primary',
      pressed: !!s.compare,
      disabled: spoiler,
    },
    {
      id: 'threat',
      action: 'openThreat',
      icon: icons.shield(14),
      label: tr('reviewTools.threat'),
      hint: tr('reviewTools.threatHint'),
      tier: 'primary',
      pressed: !!s.threat,
      disabled: spoiler,
    },
    {
      id: 'playout',
      action: 'startPlayout',
      icon: icons.swords(14),
      label: tr('reviewTools.playOut'),
      hint: tr('reviewTools.playOutHint'),
      tier: 'primary',
      pressed: !!s.playout,
      disabled: spoiler,
    },
    {
      id: 'whyNot',
      action: 'openWhyNot',
      icon: icons.info(14),
      label: tr('reviewTools.whyNot'),
      hint: tr('reviewTools.whyNotHint'),
      tier: 'more',
      pressed: !!s.whyNot,
      disabled: spoiler,
    },
    {
      id: 'tablebase',
      action: 'toggleTablebase',
      icon: icons.tablebase(14),
      label: tr('reviewTools.tablebase'),
      hint: tr('reviewTools.tablebaseHint'),
      tier: 'more',
      pressed: s.tablebase.open,
      disabled: spoiler,
    },
    {
      id: 'findInGames',
      action: 'toggleFindInGames',
      icon: icons.search(14),
      label: tr('reviewTools.inMyGames'),
      hint: tr('reviewTools.inMyGamesHint'),
      tier: 'more',
      pressed: s.positionMatches.open,
      disabled: false,
    },
  ];
  // The open guide has its own close button, so it is not promoted to the row like other tools.
  if (!s.guide) tools.push({
    id: 'guide',
    action: 'openGuide',
    icon: icons.keyNext(14),
    label: tr('summary.keyMoments'),
    hint: tr('guide.toolHint'),
    tier: 'more',
    pressed: false,
    disabled: spoiler,
  });
  tools.push({
    id: 'decisionJournal',
    action: 'toggleDecisionJournal',
    icon: icons.edit(14),
    label: tr('reviewTools.journal'),
    hint: tr('reviewTools.journalHint'),
    tier: 'more',
    pressed: !!s.decisionJournal?.open,
    disabled: false,
  });
  tools.push({
    id: 'session',
    action: 'toggleSessionSetup',
    icon: icons.library(14),
    label: tr('reviewTools.session'),
    hint: tr('reviewTools.sessionHint'),
    tier: 'more',
    pressed: s.sessionSetup.open,
    disabled: spoiler,
  });
  const hasNote = !!s.bundle && s.ply >= 1 && s.bundle.coach.some((n) => n.ply === s.ply);
  tools.push({
    id: 'share',
    action: 'shareImage',
    icon: icons.download(14),
    label: tr('reviewTools.share'),
    hint: hasNote ? tr('reviewTools.shareHint') : tr('reviewTools.shareFirst'),
    tier: 'more',
    pressed: false,
    disabled: spoiler || !hasNote || !!s.explore,
  });
  return tools;
}

function chip(t: ReviewTool): string {
  return `<button class="chip-btn" data-action="${t.action}" data-tool="${t.id}" aria-pressed="${t.pressed}" aria-label="${escapeHtml(t.label)}"${t.data ? ` ${t.data}` : ''}${t.disabled ? ' disabled' : ''} title="${escapeHtml(`${t.label}: ${t.hint}`)}">${t.icon}<span>${escapeHtml(t.label)}</span></button>`;
}

const TOGGLE_MENU_TOOLS = new Set(['whyNot', 'tablebase', 'findInGames', 'decisionJournal', 'session']);

function menuItem(t: ReviewTool): string {
  const toggle = TOGGLE_MENU_TOOLS.has(t.id);
  const roleAttrs = toggle ? `role="menuitemcheckbox" aria-checked="${t.pressed}"` : 'role="menuitem"';
  return `<button class="tm-item" ${roleAttrs} data-action="${t.action}" data-tool="${t.id}"${t.data ? ` ${t.data}` : ''}${t.disabled ? ' disabled' : ''}><span class="tm-ico">${t.icon}</span><span class="tm-text"><span class="tm-label">${escapeHtml(t.label)}</span><span class="tm-hint">${escapeHtml(t.hint)}</span></span></button>`;
}

/** The tool row's markup: primary chips, open overflow tools, then the More menu. */
export function renderReviewTools(s: AppState, tools: ReviewTool[] = reviewTools(s)): string {
  const row = tools.filter((t) => t.tier === 'primary' || t.pressed);
  const menu = tools.filter((t) => t.tier === 'more');
  const more = menu.length
    ? `<details class="tools-more"><summary class="chip-btn" aria-label="${tr('reviewTools.moreTools')}" title="${tr('reviewTools.moreTools')}">${icons.more(14)}<span>${tr('reviewTools.more')}</span></summary><div class="tm-menu" role="menu">${menu.map(menuItem).join('')}</div></details>`
    : '';
  // With a menu tool promoted, the row stays one line: the tools that are not open show as icons.
  const compact = row.length > 3;
  return `<div class="tools-row${compact ? ' is-compact' : ''}" role="toolbar" aria-label="${tr('reviewTools.tools')}">${row.map(chip).join('')}${more}</div>`;
}
