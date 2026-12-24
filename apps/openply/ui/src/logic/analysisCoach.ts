import type { PositionEvaluation, PositionReply, ReviewSettings } from '../data/types';
import { t, type MessageKey } from '../i18n';
import { en } from '../i18n/messages';
import { coachTogether, latestAnswer, lineActions, markStale, type BuiltInReply, type CoachAbout, type CoachAction, type CoachChatState, type CoachChatView } from './coachChat';

/**
 * The built-in coach on the Analysis board. The answers come from Rust, built from searches the
 * board already has; this file words the questions, keeps track of what still holds and says where
 * an answer leads.
 */

/** What an answer leads on to. */
const FOLLOW: Record<string, PositionReply['question'][]> = {
  tried: ['danger', 'best_move', 'standing'],
  standing: ['best_move', 'danger', 'line'],
  danger: ['best_move', 'line', 'standing'],
  best_move: ['line', 'danger', 'standing'],
  line: ['standing', 'danger', 'best_move'],
};

/** Moves of a line shown on the board; the answer names as many. */
const LINE_MOVES = 6;

const askedAs = (reply: PositionReply): string | null => {
  const key = `analysisCoach.ask.${reply.question}`;
  return Object.hasOwn(en, key) ? t(key as MessageKey, { san: reply.about?.san ?? '' }) : null;
};

/** The answers told about this position, latest first. */
function told(state: CoachChatState, key: string): BuiltInReply[] {
  return state.messages.flatMap((m) => (m.role === 'assistant' && m.builtIn && !m.stale && m.about?.key === key ? [m.builtIn.reply] : [])).reverse();
}

/**
 * The questions for the position. A deeper search that sees the same words an answer a little
 * differently; as long as its basis stands, the one already given counts and is not offered again.
 */
export function analysisReplies(talk: PositionReply[], state: CoachChatState, about: CoachAbout): BuiltInReply[] {
  const given = told(state, about.key);
  const replies = talk.flatMap((r): BuiltInReply[] => {
    const ask = askedAs(r);
    if (!ask) return [];
    const same = given.find((g) => g.question === r.question && g.basis === r.basis);
    return [{ question: r.question, ask, answer: same?.answer ?? r.answer, basis: r.basis, about: r.about ? { ...r.about, ply: about.ply ?? 0 } : null }];
  });
  const lead = given[0] ? FOLLOW[given[0].question] ?? [] : [];
  const rank = (r: BuiltInReply) => (lead as string[]).indexOf(r.question);
  return [
    ...replies.filter((r) => rank(r) >= 0).sort((a, b) => rank(a) - rank(b)),
    ...replies.filter((r) => rank(r) < 0),
  ];
}

/** Mark the answers the engine no longer stands behind. `talks` holds the newest talk by position. */
export function analysisTalk(state: CoachChatState, talks: ReadonlyMap<string, PositionReply[]>): CoachChatState {
  return markStale(state, (reply, about) => {
    const now = reply.basis ? talks.get(about.key)?.find((r) => r.question === reply.question) : undefined;
    return now && now.basis !== reply.basis ? t('analysisCoach.stale') : null;
  });
}

/** Where the latest answer leads: the engine's move or line, shown on the board. */
function analysisActions(state: CoachChatState, about: CoachAbout, fen: string, evaluation: PositionEvaluation | null): CoachAction[] {
  const answer = latestAnswer(state);
  if (!answer) return [];
  const reply = answer.builtIn?.reply;
  if (!reply) return lineActions(answer);
  const best = evaluation?.lines[0];
  // The move it is built around comes first in both answers.
  const first = reply.answer.find((s) => s.kind === 'move');
  if (answer.stale || answer.about?.key !== about.key || !best || first?.uci !== best.uci) return [];
  if (reply.question === 'best_move') return [{ kind: 'line', fen, line: [best.uci], san: first.san }];
  if (reply.question === 'line') return [{ kind: 'line', fen, line: best.pv.slice(0, LINE_MOVES), san: first.san }];
  return [];
}

/** What the drawer shows around the conversation (already marked by `analysisTalk`). */
export function analysisCoachView(
  state: CoachChatState, talk: PositionReply[] | undefined, about: CoachAbout, fen: string,
  evaluation: PositionEvaluation | null, settings: ReviewSettings, canSetUp: boolean,
): CoachChatView {
  return {
    about,
    starters: [t('coachChat.ask.plan'), t('coachChat.ask.threats'), t('coachChat.ask.candidates')],
    actions: analysisActions(state, about, fen, evaluation),
    canSetUp,
    ...(talk && coachTogether(settings) ? { builtIn: { replies: analysisReplies(talk, state, about), cls: 'best' } } : {}),
  };
}
