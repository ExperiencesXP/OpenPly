import {
  PRINCIPLE_LABELS,
  type Color,
  type GamePrinciples,
  type Phase,
  type PrincipleResult,
  type PrincipleStatus,
  type PrincipleViolation,
} from '../data/types';
import { moveLabel } from '../logic/insights';
import { escapeHtml as esc, icons } from './icons';

/**
 * Markup of the eight principles in the review: the summary panel (Deeper insight) and the compact
 * card shown beside the coach when the move being looked at broke one. The data comes from the
 * backend (`ReviewBundle.principles`); nothing here evaluates a rule.
 */

const MINUS = '\u2212';

const GROUPS: { phase: Phase; title: string; hint: string }[] = [
  { phase: 'opening', title: 'Opening', hint: 'The first moves: development, the centre and the king.' },
  { phase: 'middlegame', title: 'Middlegame', hint: 'After the opening: piece play, trades, rooks and pawns.' },
];

export const STATUS_TEXT: Record<PrincipleStatus, string> = {
  kept: 'Kept',
  mixed: 'Mixed',
  broken: 'Broken',
  not_applicable: 'N/A',
};

const STATUS_TITLE: Record<PrincipleStatus, string> = {
  kept: 'Every move that was checked against this rule followed it.',
  mixed: 'Some checked moves broke the rule, but more followed it.',
  broken: 'More moves broke the rule than followed it.',
  not_applicable: 'No move in this game was relevant to this rule.',
};

/** `+33`, `\u221240`, `0`; a dash when the rule did not apply. */
export function scoreText(score: number | null): string {
  if (score == null) return '\u2013';
  if (score > 0) return `+${score}`;
  if (score < 0) return `${MINUS}${Math.abs(score)}`;
  return '0';
}

const SEVERITY_TEXT = { lesson: 'Lesson', serious: 'Serious' } as const;

function sideResults(p: GamePrinciples, color: Color): PrincipleResult[] {
  return color === 'w' ? p.white : p.black;
}

/** The violations on `ply`, serious first. A move belongs to one side, so they share a colour. */
export function violationsAt(p: GamePrinciples | undefined, ply: number): PrincipleViolation[] {
  if (!p) return [];
  return [...p.white, ...p.black]
    .flatMap((r) => r.violations)
    .filter((v) => v.ply === ply)
    .sort((a, b) => Number(b.severity === 'serious') - Number(a.severity === 'serious') || a.principle.localeCompare(b.principle));
}

/** Every violation of both sides, in game order (used by tests and the tour). */
export function allViolations(p: GamePrinciples): PrincipleViolation[] {
  return [...p.white, ...p.black].flatMap((r) => r.violations).sort((a, b) => a.ply - b.ply || a.principle.localeCompare(b.principle));
}

/* ------------------------------------------------------------------ summary panel */

export interface PanelNames {
  w: string;
  b: string;
}

function cell(r: PrincipleResult | undefined, color: Color, name: string): string {
  if (!r) return `<span class="pr-cell" data-status="not_applicable"><span class="pr-st">N/A</span></span>`;
  const n = r.violations.length;
  const broke = n > 0 ? `<small class="pr-n" title="${n} ${n === 1 ? 'move' : 'moves'} broke this rule">${n}</small>` : '';
  return `<span class="pr-cell" data-status="${r.status}" title="${esc(`${name}: ${STATUS_TITLE[r.status]}`)}"><span class="sr-only">${esc(name)}: </span><span class="pr-st">${STATUS_TEXT[r.status]}</span><b class="pr-sc" data-fk="pr:${r.id}:${color}" data-fv="${r.score ?? ''}">${scoreText(r.score)}</b>${broke}</span>`;
}

function violationItem(v: PrincipleViolation): string {
  const label = moveLabel({ ply: v.ply, san: v.san, color: v.color });
  const loss = v.ep_loss >= 0.005 ? ` <span class="pr-loss" title="Classification expected points the move gave up">${MINUS}${Math.round(v.ep_loss * 100)}%</span>` : '';
  return `<li><button class="pr-viol" data-action="goto" data-ply="${v.ply}" data-review="1" data-severity="${v.severity}" aria-label="${esc(`Go to ${label}: ${v.title}`)}">
    <span class="pr-viol-top"><b class="pr-viol-move">${esc(label)}</b><span class="pr-viol-title">${esc(v.title)}</span><span class="pr-sev" data-severity="${v.severity}">${SEVERITY_TEXT[v.severity]}</span>${loss}${icons.chevronRight(14)}</span>
    <span class="pr-viol-why">${esc(v.explanation)}</span>
    <span class="pr-viol-advice">${esc(v.advice)}</span>
  </button></li>`;
}

function sideBody(r: PrincipleResult | undefined, color: Color, name: string): string {
  const who = `<h5><i class="pl-colour ${color === 'w' ? 'is-white' : 'is-black'}" aria-hidden="true"></i>${esc(name)}</h5>`;
  if (!r || r.observations === 0) {
    return `<div class="pr-side is-empty">${who}<p class="pr-none">No move was relevant to this rule.</p></div>`;
  }
  const followed = `${r.kept} of ${r.observations} checked ${r.observations === 1 ? 'move' : 'moves'} followed it`;
  const list =
    r.violations.length > 0
      ? `<ul class="pr-viols">${r.violations.map(violationItem).join('')}</ul>`
      : `<p class="pr-clean">${icons.check(14)}<span>No move broke this rule.</span></p>`;
  return `<div class="pr-side">${who}<p class="pr-count">${esc(followed)}</p>${list}</div>`;
}

function principleRow(id: PrincipleResult['id'], p: GamePrinciples, names: PanelNames, expanded: Record<string, boolean>): string {
  const w = p.white.find((r) => r.id === id);
  const b = p.black.find((r) => r.id === id);
  const head = (w ?? b) as PrincipleResult;
  const key = `pr:${id}`;
  const open = !!expanded[key];
  const total = (w?.violations.length ?? 0) + (b?.violations.length ?? 0);
  return `<div class="pr-row${open ? ' is-open' : ''}" data-principle="${id}">
    <button class="pr-head" data-action="expand" data-key="${key}" aria-expanded="${open}" aria-label="${esc(`${head.label}${total ? `, ${total} ${total === 1 ? 'violation' : 'violations'}` : ''}`)}">
      <span class="pr-name">${esc(head.label)}</span>
      <span class="pr-cells">${cell(w, 'w', names.w)}${cell(b, 'b', names.b)}</span>
      <span class="pr-chev" aria-hidden="true">${open ? icons.chevronUp(16) : icons.chevronDown(16)}</span>
    </button>
    ${
      open
        ? `<div class="pr-body"><p class="pr-rule"><b>Rule.</b> ${esc(head.rule)}</p><div class="pr-sides">${sideBody(w, 'w', names.w)}${sideBody(b, 'b', names.b)}</div></div>`
        : ''
    }
  </div>`;
}

/** The two phase groups, both players side by side per principle. */
export function renderPrinciplesPanel(p: GamePrinciples | undefined, names: PanelNames, expanded: Record<string, boolean>): string {
  if (!p || (p.white.length === 0 && p.black.length === 0)) {
    return `<p class="pr-empty">Principles are not available for this game yet.</p>`;
  }
  const groups = GROUPS.map((g) => {
    const ids = p.white.filter((r) => r.phase === g.phase).map((r) => r.id);
    if (ids.length === 0) return '';
    const sides = (['w', 'b'] as const).map((c) => sideResults(p, c).filter((r) => r.phase === g.phase));
    const broke = sides.flat().reduce((n, r) => n + r.violations.length, 0);
    const applicable = sides.flat().some((r) => r.observations > 0);
    const note = !applicable ? 'No move in this part of the game was relevant to these rules.' : broke === 0 ? 'No rule was broken.' : `${broke} ${broke === 1 ? 'move' : 'moves'} broke a rule.`;
    return `<section class="pr-group" data-phase="${g.phase}" aria-label="${g.title}">
      <header class="pr-group-head"><h4>${g.title}</h4><span class="pr-group-note">${esc(note)}</span></header>
      <div class="pr-legend" aria-hidden="true"><span></span><span class="pr-legend-cells"><span>${esc(names.w)}</span><span>${esc(names.b)}</span></span><span></span></div>
      ${ids.map((id) => principleRow(id, p, names, expanded)).join('')}
    </section>`;
  }).join('');
  return `<div class="pr">
    <p class="pr-intro">Eight practical rules, checked on every move. A move is only called a violation when the engine graded it an inaccuracy or worse <em>and</em> the board shows the pattern. Scores run from ${MINUS}100 to +100 and are OpenPly's own measure.</p>
    ${groups}
  </div>`;
}

/* ------------------------------------------------------------------ step-through card */

/**
 * The compact card beside the coach feedback: one block per principle the current move broke.
 * In the stacked (portrait) layout the body folds behind the header until opened.
 */
export function renderPrincipleCard(list: PrincipleViolation[], open: boolean): string {
  if (list.length === 0) return '';
  const items = list
    .map(
      (v) => `<div class="pr-card-item" data-principle="${v.principle}" data-severity="${v.severity}">
      <div class="pr-card-head"><span class="pr-card-ico" aria-hidden="true">${icons.bulb(15)}</span><span class="pr-card-label"><span class="pr-card-kicker">Principle:</span> <b>${esc(principleLabel(v))}</b></span><span class="pr-sev" data-severity="${v.severity}">${SEVERITY_TEXT[v.severity]}</span></div>
      <div class="pr-card-body"><p class="pr-card-title">${esc(v.title)}</p><p class="pr-card-why">${esc(v.explanation)}</p><p class="pr-card-advice"><b>Try:</b> ${esc(v.advice)}</p></div>
    </div>`,
    )
    .join('');
  const label = list.length === 1 ? `Principle: ${principleLabel(list[0] as PrincipleViolation)}` : `${list.length} principles`;
  return `<section class="pr-card${open ? ' is-open' : ''}" aria-label="${esc(label)}">
    ${items}
    <button class="pr-card-toggle" data-action="expand" data-key="principleCard" aria-expanded="${open}" aria-label="${open ? 'Hide the principle detail' : 'Show the principle detail'}">${open ? icons.chevronUp(14) : icons.chevronDown(14)}</button>
  </section>`;
}

export function principleLabel(v: Pick<PrincipleViolation, 'principle'>): string {
  return PRINCIPLE_LABELS[v.principle];
}
