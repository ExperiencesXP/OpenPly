import { t as tr } from '../i18n';
import { retryEligible } from '../data/types';
import { isSpoilerHidden, trainingKey } from '../state/selectors';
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

/** What the backend can do; tools it cannot serve are left out rather than shown disabled. */
export interface ToolCapabilities {
  training: boolean;
}

export function reviewTools(s: AppState, caps: ToolCapabilities = { training: false }): ReviewTool[] {
  const spoiler = isSpoilerHidden(s);
  const tools: ReviewTool[] = [
    {
      id: 'compare',
      action: 'openCompare',
      icon: icons.columns(14),
      label: 'Compare',
      hint: 'Your move beside the engine’s lines',
      tier: 'primary',
      pressed: !!s.compare,
      disabled: spoiler,
    },
    {
      id: 'threat',
      action: 'openThreat',
      icon: icons.shield(14),
      label: 'Threat',
      hint: 'What the opponent wanted here',
      tier: 'primary',
      pressed: !!s.threat,
      disabled: spoiler,
    },
    {
      id: 'playout',
      action: 'startPlayout',
      icon: icons.swords(14),
      label: 'Play out',
      hint: 'Play on from here against the engine',
      tier: 'primary',
      pressed: !!s.playout,
      disabled: spoiler,
    },
    {
      id: 'whyNot',
      action: 'openWhyNot',
      icon: icons.info(14),
      label: 'Ask why not…',
      hint: 'Pick any move: the engine shows why it is worse (offline)',
      tier: 'more',
      pressed: !!s.whyNot,
      disabled: spoiler,
    },
    {
      id: 'tablebase',
      action: 'toggleTablebase',
      icon: icons.tablebase(14),
      label: 'Tablebase',
      hint: 'Perfect play with 7 pieces or fewer',
      tier: 'more',
      pressed: s.tablebase.open,
      disabled: spoiler,
    },
    {
      id: 'findInGames',
      action: 'toggleFindInGames',
      icon: icons.search(14),
      label: 'In my games',
      hint: 'Other games that reached this position',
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
    label: 'Decision journal',
    hint: 'Record your eval, candidate move, and confidence before revealing the engine',
    tier: 'more',
    pressed: !!s.decisionJournal?.open,
    disabled: false,
  });
  tools.push({
    id: 'session',
    action: 'toggleSessionSetup',
    icon: icons.library(14),
    label: 'Review across games',
    hint: 'Step through your blunders in many games',
    tier: 'more',
    pressed: s.sessionSetup.open,
    disabled: spoiler,
  });
  if (caps.training) tools.push(trainingTool(s, spoiler));
  const hasNote = !!s.bundle && s.ply >= 1 && s.bundle.coach.some((n) => n.ply === s.ply);
  tools.push({
    id: 'share',
    action: 'shareImage',
    icon: icons.download(14),
    label: 'Share as image',
    hint: hasNote ? 'This move as a picture, for a chat or a coach' : 'Step to a move first',
    tier: 'more',
    pressed: false,
    disabled: spoiler || !hasNote || !!s.explore,
  });
  return tools;
}

/** "Add to training": only for an error at the current move, and once per move. */
function trainingTool(s: AppState, spoiler: boolean): ReviewTool {
  const p = s.bundle?.analysis.plies[s.ply - 1];
  const status = s.gameId ? s.training[trainingKey(s.gameId, s.ply)] : undefined;
  const isError = !!p && retryEligible(p.class);
  const done = status === 'added' || status === 'already_there';
  return {
    id: 'training',
    action: 'addToTraining',
    icon: done ? icons.check(14) : icons.plus(14),
    label: done ? 'In training' : status === 'busy' ? 'Adding…' : 'Add to training',
    hint: done
      ? 'Waiting in Train \u2192 Puzzles'
      : isError
        ? 'Drill this move later in Train \u2192 Puzzles'
        : 'Step to an inaccuracy, mistake or blunder',
    tier: 'more',
    pressed: false,
    disabled: spoiler || !isError || done || status === 'busy' || !!s.explore,
  };
}

function chip(t: ReviewTool): string {
  return `<button class="chip-btn" data-action="${t.action}" data-tool="${t.id}" aria-pressed="${t.pressed}" aria-label="${escapeHtml(t.label)}"${t.data ? ` ${t.data}` : ''}${t.disabled ? ' disabled' : ''} title="${escapeHtml(`${t.label}: ${t.hint}`)}">${t.icon}<span>${escapeHtml(t.label)}</span></button>`;
}

function menuItem(t: ReviewTool): string {
  return `<button class="tm-item" role="menuitem" data-action="${t.action}" data-tool="${t.id}" aria-pressed="${t.pressed}"${t.data ? ` ${t.data}` : ''}${t.disabled ? ' disabled' : ''}><span class="tm-ico">${t.icon}</span><span class="tm-text"><span class="tm-label">${escapeHtml(t.label)}</span><span class="tm-hint">${escapeHtml(t.hint)}</span></span></button>`;
}

/** The tool row's markup: primary chips, open overflow tools, then the More menu. */
export function renderReviewTools(s: AppState, tools: ReviewTool[] = reviewTools(s)): string {
  const row = tools.filter((t) => t.tier === 'primary' || t.pressed);
  const menu = tools.filter((t) => t.tier === 'more');
  const more = menu.length
    ? `<details class="tools-more"><summary class="chip-btn" aria-label="More review tools" title="More review tools">${icons.more(14)}<span>More</span></summary><div class="tm-menu" role="menu">${menu.map(menuItem).join('')}</div></details>`
    : '';
  // With a menu tool promoted, the row stays one line: the tools that are not open show as icons.
  const compact = row.length > 3;
  return `<div class="tools-row${compact ? ' is-compact' : ''}" role="toolbar" aria-label="Review tools">${row.map(chip).join('')}${more}</div>`;
}
