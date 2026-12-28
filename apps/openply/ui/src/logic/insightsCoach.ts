import type { Claim, InsightsReport } from '../data/insightsTypes';
import type { CoachPersona } from '../data/types';
import { documentLanguage, formatNumber, t, tn, type MessageKey } from '../i18n';
import { findingText } from '../i18n/findings';
import { claimCause } from './blunderCauses';
import { coachTogether, latestAnswer, markStale, type BuiltInReply, type CoachAbout, type CoachAction, type CoachChatState, type CoachChatView } from './coachChat';
import { accuracyChange, briefLabel, claimView, DEFAULT_INSIGHTS_FILTERS, effectFigures, formatEffect, formatImpact, formatInterval, formatN, gamesUntilGate, impactPoints, needsMoreUnit, periodLabel, type InsightsFilters } from './insightsModel';
import { speedLabel } from './library';
import type { TrainingVoice } from './puzzleCoach';
import type { InsightsViewName } from './router';
import type { ReviewSettings } from '../data/types';

/**
 * What the built-in coach can say about the Insights report, without a model. Every number and
 * every judgement is read from the report: this file chooses what to say and in which order, and
 * offers a question only where the report has an answer to it.
 */

/* ------------------------------------------------------------- words from the report */

// The report's own sentences come from Rust in English. Everything the coach quotes goes through
// these three, in the words the report's cards use.
const findingTitle = (c: Claim): string => findingText(c.title);
const findingBody = (c: Claim): string => findingText(c.body);
const findingAdvice = (c: Claim): string => findingText(c.action);

/** `40 games` in the interface language. */
const amount = (n: number, unit: string): string => formatN({ n, n_unit: unit });

/** What is missing before a finding is established. Enough moves can still be too few games. */
function missing(c: Claim, r: InsightsReport): string {
  return amount(c.needs_more, needsMoreUnit(c, r.min_established_n));
}

function list(items: string[]): string {
  return new Intl.ListFormat(documentLanguage(), { type: 'conjunction' }).format(items);
}

const percent = (value: number): string => formatNumber(value / 100, { style: 'percent', minimumFractionDigits: 1, maximumFractionDigits: 1 });

/* ------------------------------------------------------------- what the answers rest on */

// Only what does not depend on the interface language: changing it must not make an answer look old.
const claimFacts = (c: Claim | undefined): unknown => c && [
  c.status, c.kind, c.title, c.body, c.action, c.n, c.needs_more, effectFigures(c),
  impactPoints(c.impact?.rating_points), c.focus_rank, c.example_ids.slice(0, MAX_EXAMPLES), c.game_ids.length,
];

/** The part of the report an answer uses, so a change elsewhere does not make it out of date. */
function factsOf(r: InsightsReport, ref: string): unknown {
  if (ref === '@focus') return r.focus.map((f) => f.claim_id);
  if (ref === '@accuracy') return [r.summary.recent_accuracy, r.summary.previous_accuracy].map((v) => v?.toFixed(1));
  if (ref === '@trends') return trendClaims(r).map((c) => c.id);
  if (ref === '@size') return [r.games_analysed, r.min_established_n];
  return claimFacts(r.claims.find((c) => c.id === ref));
}

function basisOf(r: InsightsReport, refs: string[]): string {
  return JSON.stringify([refs, ...refs.map((ref) => factsOf(r, ref) ?? null)]);
}

/** Whether the report still says what an answer was built from. */
export function stillHolds(r: InsightsReport, basis: string): boolean {
  const [refs] = JSON.parse(basis) as [string[]];
  return basisOf(r, refs) === basis;
}

/* ------------------------------------------------------------- which findings */

const MAX_EXAMPLES = 3;

const current = (c: Claim): boolean => c.status === 'established' || c.status === 'emerging';

/** Overview: the report's own priorities. Elsewhere: the findings of that view, those that still hold first. */
function agenda(r: InsightsReport, view: InsightsViewName): Claim[] {
  if (view === 'overview') {
    return r.focus.flatMap((f) => r.claims.find((c) => c.id === f.claim_id) ?? []);
  }
  const own = r.claims.filter((c) => claimView(c) === view);
  const rank = (c: Claim) => c.focus_rank ?? Infinity;
  return [
    ...own.filter(current).sort((a, b) => (rank(a) === rank(b) ? 0 : rank(a) - rank(b))),
    ...own.filter((c) => !current(c)),
  ];
}

function strength(r: InsightsReport, view: InsightsViewName): Claim | undefined {
  const own = r.claims.filter((c) => c.kind === 'strength' && current(c) && (view === 'overview' || claimView(c) === view));
  return own.find((c) => c.status === 'established') ?? own[0];
}

/** Findings about change over time that still hold. */
function trendClaims(r: InsightsReport): Claim[] {
  return r.claims.filter((c) => c.family === 'trends' && current(c));
}

/** Whether "Train this" can do something for a finding. */
export function canTrain(c: Claim): boolean {
  return c.kind === 'weakness' && current(c) && !!findingAdvice(c)
    // Advice on a trend points at the findings behind it, and an unknown cause has no exercises.
    && c.family !== 'trends' && claimCause(c.id) !== null;
}

/* ------------------------------------------------------------- the answers */

type Part = 'why' | 'sure' | 'games' | 'better' | 'train';

/** What each personality turns to first once a finding is on the table. */
const ORDER: Record<CoachPersona, readonly Part[]> = {
  classic: ['why', 'games', 'sure', 'train', 'better'],
  mentor: ['games', 'train', 'why', 'better', 'sure'],
  tactician: ['games', 'train', 'sure', 'why', 'better'],
  strategist: ['why', 'better', 'games', 'train', 'sure'],
  competitor: ['train', 'why', 'games', 'sure', 'better'],
};

interface Talk {
  r: InsightsReport;
  voice: TrainingVoice;
}

/** `needed` is always said: a finding is never quoted without its caveat. `more` follows the length setting. */
function compose({ voice }: Talk, needed: (string | null)[], more: (string | null)[] = []): string {
  const extra = more.filter(Boolean).slice(0, voice.detail === 'brief' ? 0 : voice.detail === 'normal' ? 1 : undefined);
  return [...needed.filter(Boolean), ...extra].join(' ');
}

function reply(talk: Talk, question: string, ask: MessageKey, answer: string, refs: string[], more: Partial<BuiltInReply> = {}): BuiltInReply {
  return { question, ask: t(ask), answer: [{ kind: 'text', text: answer }], basis: basisOf(talk.r, refs), ...more };
}

/** What has to be said with a finding that is not firm. */
function caveat(c: Claim): string | null {
  return c.status === 'established' ? null : t(`insightsCoach.caveat.${c.status}`);
}

function impactText(c: Claim): string | null {
  const impact = formatImpact(c.impact?.rating_points);
  return impact && t('insightsCoach.impact', { impact });
}

/** Why a finding has its place in the list, against its neighbour there. */
function why(talk: Talk, c: Claim): BuiltInReply | null {
  const { r } = talk;
  if (c.focus_rank == null) return null;
  const at = r.focus.findIndex((f) => f.claim_id === c.id);
  const near = r.claims.find((x) => x.id === r.focus[at === 0 ? 1 : at - 1]?.claim_id);
  let compared: string | null = null;
  if (near) {
    const title = findingTitle(near);
    const impact = formatImpact(near.impact?.rating_points);
    if (near.status !== c.status) compared = t(at === 0 ? 'insightsCoach.why.nextEarly' : 'insightsCoach.why.previousFirm', { title });
    else if (impact) compared = t(at === 0 ? 'insightsCoach.why.next' : 'insightsCoach.why.previous', { title, impact });
  }
  const answer = compose(talk, [t('insightsCoach.why.rule'), impactText(c), caveat(c)], [compared]);
  return reply(talk, 'why', 'insightsCoach.ask.why', answer, ['@focus', c.id, ...(near ? [near.id] : [])]);
}

function sure(talk: Talk, c: Claim): BuiltInReply {
  const n = amount(c.n, c.n_unit);
  const counted = c.basis === 'descriptive';
  const interval = formatInterval(c);
  const measured = interval && t(counted ? 'insightsCoach.sure.value' : 'insightsCoach.sure.difference', { effect: formatEffect(c), interval });
  const answer = c.status === 'resolved' || c.status === 'stale'
    ? compose(talk, [t(`insightsCoach.sure.${c.status}`)])
    : c.status === 'emerging'
      ? compose(talk, [t('insightsCoach.sure.early', { n }), c.needs_more > 0 ? t('insightsCoach.sure.needs', { n: missing(c, talk.r) }) : null])
      : compose(talk, [t(counted ? 'insightsCoach.sure.counted' : 'insightsCoach.sure.firm', { n })], [measured]);
  return reply(talk, 'sure', 'insightsCoach.ask.sure', answer, [c.id, '@size']);
}

function games(talk: Talk, c: Claim): BuiltInReply | null {
  const found = c.example_ids.filter((id) => talk.r.games[id]).slice(0, MAX_EXAMPLES)
    .map((id) => ({ id, label: briefLabel(talk.r.games[id], id) }));
  if (!found.length) return null;
  const answer = compose(talk, [
    tn('insightsCoach.games.count', c.game_ids.length),
    t('insightsCoach.games.examples', { games: list(found.map((g) => g.label)) }),
  ], [t('insightsCoach.games.look')]);
  return reply(talk, 'games', 'insightsCoach.ask.games', answer, [c.id], { games: found });
}

/** The average over the latest games against those before, as a plain fact. */
function accuracyText(r: InsightsReport): string | null {
  const change = accuracyChange(r.summary);
  if (!change) return null;
  // Less than a point between two averages of 20 games is not worth calling a change.
  const way = Math.abs(change.points) < 1 ? 'level' : change.points > 0 ? 'up' : 'down';
  return t(`insightsCoach.accuracy.${way}`, { recent: percent(r.summary.recent_accuracy!), previous: percent(r.summary.previous_accuracy!) });
}

function better(talk: Talk, c: Claim): BuiltInReply | null {
  // A finding about change already says so itself, and only a weakness can close.
  if (c.kind !== 'weakness' || c.family === 'trends' || c.status === 'stale') return null;
  const state = c.status === 'resolved' ? 'closed' : c.basis === 'descriptive' ? 'counted' : 'open';
  const answer = compose(talk, [t(`insightsCoach.better.${state}`)], [accuracyText(talk.r)]);
  return reply(talk, 'better', 'insightsCoach.ask.better', answer, [c.id, '@accuracy']);
}

function train(talk: Talk, c: Claim): BuiltInReply | null {
  if (!canTrain(c)) return null;
  const answer = compose(talk, [t(`insightsCoach.train.${talk.voice.persona}`), findingAdvice(c), caveat(c), t('insightsCoach.train.how')]);
  return reply(talk, 'train', 'insightsCoach.ask.train', answer, [c.id], { train: c.id });
}

const PARTS: Record<Part, (talk: Talk, c: Claim) => BuiltInReply | null> = { why, sure, games, better, train };

/** The questions about one finding. */
function parts(talk: Talk, c: Claim): BuiltInReply[] {
  return ORDER[talk.voice.persona].flatMap((part) => {
    const made = PARTS[part](talk, c);
    return made ? [{ ...made, subject: c.id }] : [];
  });
}

/** Put a finding on the table: from here on the questions are about it (see `insightsReplies`). */
function present(talk: Talk, question: 'first' | 'stands' | 'after' | 'well', c: Claim): BuiltInReply {
  const title = findingTitle(c);
  const lead = question === 'first' || question === 'well'
    ? t(`insightsCoach.${question}.${talk.voice.persona}`, { title })
    : t(`insightsCoach.${question}`, { title });
  const answer = compose(talk, [lead, caveat(c)], [findingBody(c), impactText(c)]);
  return reply(talk, question, `insightsCoach.ask.${question}`, answer, [...(question === 'first' || question === 'after' ? ['@focus'] : []), c.id], {
    subject: c.id,
    ...(canTrain(c) ? { train: c.id } : {}),
  });
}

/** Nothing is ranked: said plainly, with what is missing where the report knows it. */
function nothingFirst(talk: Talk): BuiltInReply | null {
  const { r } = talk;
  if (!r.games_analysed) return null;
  const need = gamesUntilGate(r);
  const answer = compose(talk, [
    tn('insightsCoach.none', r.games_analysed),
    need > 0 ? t('insightsCoach.noneYet', { min: amount(r.min_established_n, 'games'), more: formatNumber(need) }) : null,
  ]);
  return reply(talk, 'first', 'insightsCoach.ask.first', answer, ['@focus', '@size']);
}

function progress(talk: Talk): BuiltInReply | null {
  const { r } = talk;
  const accuracy = accuracyText(r);
  const trends = trendClaims(r);
  if (!accuracy && !trends.length) return null;
  const tested = trends.some((c) => c.id.startsWith('trends:accuracy:'));
  const [first, ...rest] = trends.map((c) => [findingBody(c), caveat(c)].filter(Boolean).join(' '));
  const answer = compose(talk, [accuracy, accuracy && !tested ? t('insightsCoach.accuracy.untested') : null, first ?? null], rest);
  return reply(talk, 'progress', 'insightsCoach.ask.progress', answer, ['@accuracy', '@trends', ...trends.map((c) => c.id)]);
}

/**
 * What the reader can ask on one view of the report. `subject` is the finding the conversation is
 * on. The questions about it are the follow-ups, and every third place leads on to something else.
 */
export function insightsReplies(r: InsightsReport, view: InsightsViewName, voice: TrainingVoice, subject?: string): BuiltInReply[] {
  const talk = { r, voice };
  const items = agenda(r, view);
  const [first] = items;
  const open = subject ? r.claims.find((c) => c.id === subject) : undefined;
  const following = open && items[items.indexOf(open) + 1];
  const top = first ? present(talk, view === 'overview' ? 'first' : 'stands', first) : view === 'overview' ? nothingFirst(talk) : null;
  const strong = strength(r, view);
  const well = strong && strong !== first ? present(talk, 'well', strong) : null;
  const trend = view === 'overview' || view === 'progress' ? progress(talk) : null;
  const after = following && following !== first ? present(talk, 'after', following) : null;
  const other = [after, ...(view === 'progress' ? [trend, top, well] : [top, well, trend])].filter((x) => x != null);
  if (!open) return other;
  const own = parts(talk, open);
  const out: BuiltInReply[] = [];
  while (own.length || other.length) out.push(...own.splice(0, 2), ...other.splice(0, 1));
  return out;
}

/* ------------------------------------------------------------- the conversation around it */

const filterKey = (f: InsightsFilters): string => [f.speed, f.colour, f.period].join('/');

/** What a question on this view is about: the report for these filters. */
export function insightsAbout(view: InsightsViewName, filters: InsightsFilters): CoachAbout {
  const named = [
    speedLabel(filters.speed),
    filters.colour ? t(filters.colour === 'w' ? 'summary.white' : 'summary.black') : '',
    filters.period === DEFAULT_INSIGHTS_FILTERS.period ? '' : periodLabel(filters.period),
  ].filter(Boolean).join(', ');
  return {
    key: `insights:${view}:${filterKey(filters)}`,
    label: named ? t('insightsCoach.aboutFiltered', { filters: named }) : t('insightsCoach.about'),
  };
}

/**
 * The conversation with the answers marked that the report no longer supports. An answer given
 * under other filters names them, so it is left alone.
 */
export function insightsTalk(state: CoachChatState, r: InsightsReport | null, filters: InsightsFilters): CoachChatState {
  if (!r) return state;
  const here = `:${filterKey(filters)}`;
  return markStale(state, (told, about) =>
    told.basis && about.key.endsWith(here) && !stillHolds(r, told.basis) ? t('insightsCoach.stale') : null);
}

/** Where the latest answer leads. */
function insightsActions(state: CoachChatState, r: InsightsReport | null): CoachAction[] {
  const answer = latestAnswer(state);
  if (!answer || answer.stale) return [];
  const told = answer.builtIn?.reply;
  const links = told ? told.games ?? [] : answer.games ?? [];
  const out: CoachAction[] = links.map((g) => ({ kind: 'game', gameId: g.id, label: briefLabel(r?.games[g.id], g.label) }));
  const claim = told?.train ? r?.claims.find((c) => c.id === told.train) : undefined;
  if (claim && canTrain(claim)) out.push({ kind: 'train-claim', claimId: claim.id });
  return out;
}

/** What the drawer shows around the conversation (already marked by `insightsTalk`). */
export function insightsCoachView(
  state: CoachChatState, r: InsightsReport | null, view: InsightsViewName, filters: InsightsFilters,
  settings: ReviewSettings, voice: TrainingVoice, canSetUp: boolean,
): CoachChatView {
  const about = insightsAbout(view, filters);
  const subject = state.messages.findLast((m) => m.role === 'assistant' && m.builtIn && m.about?.key === about.key)?.builtIn?.reply.subject;
  return {
    about,
    starters: [t('coachChat.ask.archiveFirst'), t('coachChat.ask.archiveStrength'), t('coachChat.ask.archiveGame')],
    actions: insightsActions(state, r),
    canSetUp,
    ...(r && coachTogether(settings) ? { builtIn: { replies: insightsReplies(r, view, voice, subject), cls: 'best' } } : {}),
  };
}
