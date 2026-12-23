import type { CoachChatRequest } from '../data/appTypes';
import { retryEligible } from '../data/types';
import { t } from '../i18n';
import { latestAnswer, lineActions, type CoachAbout, type CoachAction, type CoachChatMessage, type CoachChatView } from '../logic/coachChat';
import { gameMoveLabel } from '../logic/guide';
import { isSpoilerHidden as isReplayHidden } from '../logic/spoilerFree';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { classLabel } from '../ui/format';
import { activeFen, canRetry, isSpoilerHidden, plyAnalysis, START_FEN, trainingKey } from './selectors';
import type { AppState } from './store';

/** What an Ask Coach question in Review is about, and how the answer will name it. */
export interface CoachTarget {
  request: Pick<CoachChatRequest, 'scope' | 'gameId' | 'ply' | 'fen'>;
  about: CoachAbout;
}

/** Offers for a whole-game answer: enough to act on, not a second move list. */
const MAX_GAME_MOVES = 2;

/** A position without the move counters, which chat lines and bundles may write differently. */
const place = (fen: string) => fen.split(' ').slice(0, 4).join(' ');

/** The reviewed move played from `fen`, if the game passed through it. */
export function plyFrom(s: AppState, fen: string): number | null {
  const at = s.bundle?.positions.find((p) => place(p.fen_before) === place(fen));
  return at?.ply ?? null;
}

export function coachTarget(s: AppState): CoachTarget {
  const gameId = s.bundle?.game.id ?? null;
  if (s.bundle && s.screen === 'summary') {
    return { request: { scope: 'game', gameId }, about: { key: 'game', label: t('coachChat.aboutGame') } };
  }
  if (s.bundle && !s.explore && !s.variation && !s.compare && !s.threat && !s.playout && s.ply >= 1) {
    const pos = s.bundle.positions[s.ply - 1];
    const move = s.bundle.game.moves[s.ply - 1];
    if (pos && move) {
      const label = gameMoveLabel(s.bundle, { ply: s.ply, san: move.san, color: s.ply % 2 ? 'w' : 'b' });
      return { request: { scope: 'position', gameId, ply: s.ply, fen: pos.fen_before }, about: { key: `ply:${s.ply}`, label, ply: s.ply } };
    }
  }
  const request = s.whyNot
    ? { scope: 'position' as const, gameId, ply: s.whyNot.ply, fen: s.whyNot.fen }
    : { scope: 'position' as const, gameId, ply: null, fen: activeFen(s) };
  const start = place(request.fen) === place(START_FEN);
  return { request, about: { key: `fen:${place(request.fen)}`, label: t(start ? 'coachChat.aboutStart' : 'coachChat.aboutBoard') } };
}

/** Whether Ask Coach may show here: never where an answer would give away what the user is finding. */
export function coachMayAnswer(s: AppState): boolean {
  if (!s.bundle || isSpoilerHidden(s) || isReplayHidden(s) || s.guess) return false;
  if (s.retry && (s.retry.status === 'try' || s.retry.status === 'wrong')) return false;
  return s.screen === 'review' || (hasEngineAnalysis(s.bundle) && s.bundle.analysis.plies.length > 0);
}

function starters(s: AppState, target: CoachTarget): string[] {
  if (target.request.scope === 'game') {
    return [t('coachChat.ask.gameDecided'), t('coachChat.ask.gameLesson'), t('coachChat.ask.gameOpening')];
  }
  const p = target.about.ply ? plyAnalysis(s, target.about.ply) : null;
  if (!p) return [t('coachChat.ask.plan'), t('coachChat.ask.threats'), t('coachChat.ask.candidates')];
  const move = p.san;
  const owner = s.bundle?.game.user_color;
  const error = retryEligible(p.class);
  // Only the player can have spotted it; for the opponent's error the idea is what matters.
  const spot = error && (!owner || owner === p.color) ? [t('coachChat.ask.spot')] : [];
  if (s.guide) return [t('coachChat.ask.guideCost', { move }), t(error ? 'coachChat.ask.bestIdea' : 'coachChat.ask.plan'), ...spot];
  if (error) return [t('coachChat.ask.whyClass', { move, grade: classLabel(s.settings, p.class) }), t('coachChat.ask.bestIdea'), ...spot];
  if (p.class === 'book') return [t('coachChat.ask.moveIdea', { move }), t('coachChat.ask.opening'), t('coachChat.ask.plan')];
  return [t('coachChat.ask.moveIdea', { move }), t('coachChat.ask.plan'), t('coachChat.ask.threats')];
}

/** The errors an answer talks about: its own move, or for the whole game the moments it names. */
function errorPlies(s: AppState, message: CoachChatMessage): number[] {
  const named = message.about?.key === 'game'
    ? (message.segments ?? []).flatMap((seg) => (seg.kind === 'move' && seg.check === 'engine' && seg.fen ? [plyFrom(s, seg.fen)] : []))
    : [message.about?.ply ?? null];
  const plies = named.filter((ply): ply is number => ply != null && retryEligible(plyAnalysis(s, ply)?.class ?? 'book'));
  return [...new Set(plies)].slice(0, MAX_GAME_MOVES);
}

function actions(s: AppState, message: CoachChatMessage, canTrain: boolean): CoachAction[] {
  const out = lineActions(message);
  for (const ply of errorPlies(s, message)) {
    const label = gameMoveLabel(s.bundle!, plyAnalysis(s, ply)!);
    if (canRetry({ ...s, ply })) out.push({ kind: 'retry', ply, label });
    if (canTrain && !s.training[trainingKey(s.gameId, ply)]) out.push({ kind: 'train', ply, label });
  }
  return out;
}

export function reviewCoachView(s: AppState, canTrain: boolean): CoachChatView {
  const target = coachTarget(s);
  const answer = latestAnswer(s.coachChat);
  return {
    about: target.about,
    scope: target.request.scope,
    starters: starters(s, target),
    actions: answer && s.bundle ? actions(s, answer, canTrain) : [],
  };
}
