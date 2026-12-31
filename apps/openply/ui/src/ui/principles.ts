import {
  type Color,
  type GamePrinciples,
  type Phase,
  type PrincipleResult,
  type PrincipleStatus,
  type PrincipleViolation,
} from '../data/types';
import { formatPercentValue, t as tr, tn } from '../i18n';
import { principleName, principleRule, principleText } from '../i18n/principles';
import { moveLabel } from '../logic/insights';
import { escapeHtml as esc, icons } from './icons';

/**
 * Markup of the eight principles in the review: the summary panel (Deeper insight) and the compact
 * card shown beside the coach when the move being looked at broke one. The data comes from the
 * backend (`ReviewBundle.principles`); nothing here evaluates a rule.
 */

const MINUS = '\u2212';

const GROUPS: { phase: Phase; title: () => string; hint: () => string }[] = [
  { phase: 'opening', title: () => tr('principles.opening'), hint: () => tr('principles.openingHint') },
  { phase: 'middlegame', title: () => tr('principles.middlegame'), hint: () => tr('principles.middlegameHint') },
];

export const STATUS_TEXT: Record<PrincipleStatus, string> = {
  get kept() { return tr('principles.status.kept'); },
  get mixed() { return tr('principles.status.mixed'); },
  get broken() { return tr('principles.status.broken'); },
  get not_applicable() { return tr('principles.status.not_applicable'); },
};

const STATUS_TITLE: Record<PrincipleStatus, () => string> = {
  kept: () => tr('principles.statusTitle.kept'),
  mixed: () => tr('principles.statusTitle.mixed'),
  broken: () => tr('principles.statusTitle.broken'),
  not_applicable: () => tr('principles.statusTitle.not_applicable'),
};

/** `+33`, `\u221240`, `0`; a dash when the rule did not apply. */
export function scoreText(score: number | null): string {
  if (score == null) return '\u2013';
  if (score > 0) return `+${score}`;
  if (score < 0) return `${MINUS}${Math.abs(score)}`;
  return '0';
}

const SEVERITY_TEXT = {
  get lesson() { return tr('principles.severity.lesson'); },
  get serious() { return tr('principles.severity.serious'); },
};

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
  if (!r) return `<span class="pr-cell" data-status="not_applicable"><span class="pr-st">${esc(STATUS_TEXT.not_applicable)}</span></span>`;
  const n = r.violations.length;
  const broke = n > 0 ? `<small class="pr-n" title="${esc(tn('principles.movesBrokeRule', n))}">${n}</small>` : '';
  return `<span class="pr-cell" data-status="${r.status}" title="${esc(`${name}: ${STATUS_TITLE[r.status]()}`)}"><span class="sr-only">${esc(name)}: </span><span class="pr-st">${esc(STATUS_TEXT[r.status])}</span><b class="pr-sc" data-fk="pr:${r.id}:${color}" data-fv="${r.score ?? ''}">${scoreText(r.score)}</b>${broke}</span>`;
}

function violationItem(v: PrincipleViolation): string {
  const label = moveLabel({ ply: v.ply, san: v.san, color: v.color });
  const title = principleText(v.title);
  const explanation = principleText(v.explanation);
  const advice = principleText(v.advice);
  const loss = v.ep_loss >= 0.005 ? ` <span class="pr-loss" title="${esc(tr('principles.epLossTitle'))}">${MINUS}${formatPercentValue(Math.round(v.ep_loss * 100))}</span>` : '';
  return `<li><button class="pr-viol" data-action="goto" data-ply="${v.ply}" data-review="1" data-severity="${v.severity}" aria-label="${esc(tr('principles.goToViolation', { move: label, title }))}">
    <span class="pr-viol-top"><b class="pr-viol-move">${esc(label)}</b><span class="pr-viol-title">${esc(title)}</span><span class="pr-sev" data-severity="${v.severity}">${esc(SEVERITY_TEXT[v.severity])}</span>${loss}${icons.chevronRight(14)}</span>
    <span class="pr-viol-why">${esc(explanation)}</span>
    <span class="pr-viol-advice">${esc(advice)}</span>
  </button></li>`;
}

function sideBody(r: PrincipleResult | undefined, color: Color, name: string): string {
  const who = `<h5><i class="pl-colour ${color === 'w' ? 'is-white' : 'is-black'}" aria-hidden="true"></i>${esc(name)}</h5>`;
  if (!r || r.observations === 0) {
    return `<div class="pr-side is-empty">${who}<p class="pr-none">${esc(tr('principles.noMoveRelevant'))}</p></div>`;
  }
  const followed = tn('principles.followedCount', r.observations, { kept: r.kept });
  const list =
    r.violations.length > 0
      ? `<ul class="pr-viols">${r.violations.map(violationItem).join('')}</ul>`
      : `<p class="pr-clean">${icons.check(14)}<span>${esc(tr('principles.noMoveBrokeRule'))}</span></p>`;
  return `<div class="pr-side">${who}<p class="pr-count">${esc(followed)}</p>${list}</div>`;
}

function principleRow(id: PrincipleResult['id'], p: GamePrinciples, names: PanelNames, expanded: Record<string, boolean>): string {
  const w = p.white.find((r) => r.id === id);
  const b = p.black.find((r) => r.id === id);
  const head = (w ?? b) as PrincipleResult;
  const label = principleName(head.id, head.label);
  const rule = principleRule(head.id, head.rule);
  const key = `pr:${id}`;
  const open = !!expanded[key];
  const total = (w?.violations.length ?? 0) + (b?.violations.length ?? 0);
  const rowAria = total ? tn('principles.rowViolations', total, { label }) : label;
  return `<div class="pr-row${open ? ' is-open' : ''}" data-principle="${id}">
    <button class="pr-head" data-action="expand" data-key="${key}" aria-expanded="${open}" aria-label="${esc(rowAria)}">
      <span class="pr-name">${esc(label)}</span>
      <span class="pr-cells">${cell(w, 'w', names.w)}${cell(b, 'b', names.b)}</span>
      <span class="pr-chev" aria-hidden="true">${open ? icons.chevronUp(16) : icons.chevronDown(16)}</span>
    </button>
    ${
      open
        ? `<div class="pr-body"><p class="pr-rule"><b>${esc(tr('principles.rulePrefix'))}</b> ${esc(rule)}</p><div class="pr-sides">${sideBody(w, 'w', names.w)}${sideBody(b, 'b', names.b)}</div></div>`
        : ''
    }
  </div>`;
}

/** The two phase groups, both players side by side per principle. */
export function renderPrinciplesPanel(p: GamePrinciples | undefined, names: PanelNames, expanded: Record<string, boolean>): string {
  if (!p || (p.white.length === 0 && p.black.length === 0)) {
    return `<p class="pr-empty">${esc(tr('principles.notAvailable'))}</p>`;
  }
  const groups = GROUPS.map((g) => {
    const ids = p.white.filter((r) => r.phase === g.phase).map((r) => r.id);
    if (ids.length === 0) return '';
    const sides = (['w', 'b'] as const).map((c) => sideResults(p, c).filter((r) => r.phase === g.phase));
    const broke = sides.flat().reduce((n, r) => n + r.violations.length, 0);
    const applicable = sides.flat().some((r) => r.observations > 0);
    const note = !applicable
      ? tr('principles.noMoveRelevantGroup')
      : broke === 0
        ? tr('principles.noRuleBroken')
        : tn('principles.phaseViolations', broke);
    const title = g.title();
    return `<section class="pr-group" data-phase="${g.phase}" aria-label="${esc(title)}">
      <header class="pr-group-head"><h4>${esc(title)}</h4><span class="pr-group-note">${esc(note)}</span></header>
      <div class="pr-legend" aria-hidden="true"><span></span><span class="pr-legend-cells"><span>${esc(names.w)}</span><span>${esc(names.b)}</span></span><span></span></div>
      ${ids.map((id) => principleRow(id, p, names, expanded)).join('')}
    </section>`;
  }).join('');
  return `<div class="pr">
    <p class="pr-intro">${esc(tr('principles.intro'))}</p>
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
      <div class="pr-card-head"><span class="pr-card-ico" aria-hidden="true">${icons.bulb(15)}</span><span class="pr-card-label"><span class="pr-card-kicker">${esc(tr('principles.kicker'))}</span> <b>${esc(principleLabel(v))}</b></span><span class="pr-sev" data-severity="${v.severity}">${esc(SEVERITY_TEXT[v.severity])}</span></div>
      <div class="pr-card-body"><p class="pr-card-title">${esc(principleText(v.title))}</p><p class="pr-card-why">${esc(principleText(v.explanation))}</p><p class="pr-card-advice"><b>${esc(tr('principles.tryPrefix'))}</b> ${esc(principleText(v.advice))}</p></div>
    </div>`,
    )
    .join('');
  const label =
    list.length === 1
      ? tr('principles.cardAriaOne', { label: principleLabel(list[0] as PrincipleViolation) })
      : tr('principles.cardAriaMany', { count: list.length });
  return `<section class="pr-card${open ? ' is-open' : ''}" aria-label="${esc(label)}">
    ${items}
    <button class="pr-card-toggle" data-action="expand" data-key="principleCard" aria-expanded="${open}" aria-label="${esc(open ? tr('principles.hideDetail') : tr('principles.showDetail'))}">${open ? icons.chevronUp(14) : icons.chevronDown(14)}</button>
  </section>`;
}

export function principleLabel(v: Pick<PrincipleViolation, 'principle'>): string {
  return principleName(v.principle);
}
