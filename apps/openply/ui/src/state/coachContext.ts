import type { CoachChatRequest } from '../data/appTypes';
import { retryEligible, type CoachNote, type ReviewBundle } from '../data/types';
import { t } from '../i18n';
import { coachTogether, fromSeat, latestAnswer, lineActions, retell, type BuiltInReply, type CoachAbout, type CoachAction, type CoachChatMessage, type CoachChatState, type CoachChatView } from '../logic/coachChat';
import { gameMoveLabel } from '../logic/guide';
import { isSpoilerHidden as isReplayHidden } from '../logic/spoilerFree';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { classLabel, spansToPlain } from '../ui/format';
import { activeFen, canRetry, displayPlies, effectivePlyAnalysis, effectivePlyNote, effectivePlyPosition, isSpoilerHidden, START_FEN, trainingKey } from './selectors';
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
  const p = target.about.ply ? effectivePlyAnalysis(s, target.about.ply) : null;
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
  const plies = named.filter((ply): ply is number => ply != null && retryEligible(effectivePlyAnalysis(s, ply)?.class ?? 'book'));
  return [...new Set(plies)].slice(0, MAX_GAME_MOVES);
}

/** The note the coach's card shows for `ply`. */
function shownNote(s: AppState, ply: number): CoachNote | null {
  return effectivePlyNote(s, ply);
}

/** The coach's answers about the whole game. Games built before it had any have none. */
export function gameTalk(bundle: ReviewBundle): BuiltInReply[] {
  return (bundle as { talk?: BuiltInReply[] }).talk ?? [];
}

/** What the built-in coach can answer about the move or game on the screen. */
function builtIn(s: AppState, target: CoachTarget): CoachChatView['builtIn'] {
  if (!s.bundle || !coachMayAnswer(s)) return undefined;
  const seatBundle = hasEngineAnalysis(s.bundle)
    ? s.bundle
    : { game: s.bundle.game, analysis: { plies: displayPlies(s) } };
  if (target.request.scope === 'game') return { replies: fromSeat(gameTalk(s.bundle), seatBundle), cls: 'best' };
  const note = target.about.ply ? shownNote(s, target.about.ply) : null;
  return { replies: fromSeat(note?.replies ?? [], seatBundle, target.about.ply ?? undefined), cls: note?.class ?? 'best' };
}

/**
 * The conversation without built-in answers about a grade that has changed since: a deeper analysis
 * may say the opposite, and the model is told to build on what is here.
 */
export function currentTalk(s: AppState): CoachChatState {
  const chat = s.coachChat;
  const facts = (reply: BuiltInReply) => JSON.stringify([reply.question, reply.basis, reply.about, reply.answer]);
  const matches = (choices: BuiltInReply[], saved: string): boolean =>
    choices.some((reply) => facts(reply) === saved || matches(reply.next ?? [], saved));
  const messages = chat.messages.filter(({ builtIn, about }) => {
    if (!builtIn || !about?.ply) return true;
    const note = shownNote(s, about.ply);
    if (!s.bundle || note?.class !== builtIn.cls) return false;
    if (builtIn.bestUci !== effectivePlyAnalysis(s, about.ply)?.best_uci) return false;
    return matches(note.replies ?? [], facts(builtIn.reply));
  });
  return messages.length === chat.messages.length ? chat : { ...chat, messages };
}

/** The conversation about the open game in the page's language (see `retell`). */
export function retoldTalk(s: AppState): CoachChatState {
  const { bundle } = s;
  if (!bundle) return s.coachChat;
  const seat = hasEngineAnalysis(bundle) ? bundle : { game: bundle.game, analysis: { plies: displayPlies(s) } };
  return retell(
    s.coachChat,
    (about) => fromSeat(about.key === 'game' ? gameTalk(bundle) : (about.ply ? shownNote(s, about.ply)?.replies : null) ?? [], seat, about.ply ?? undefined),
    (answer, cls) => spansToPlain(answer, cls, s.settings),
  );
}

/** Where a stored answer leads: the other moves it is about, or the line behind the one it names. */
function builtInActions(s: AppState, message: CoachChatMessage): CoachAction[] {
  const { reply } = message.builtIn!;
  const bundle = s.bundle!;
  const here = s.screen === 'summary' ? 0 : s.ply;
  const out: CoachAction[] = [];
  const named = reply.about;
  const pos = named ? effectivePlyPosition(s, named.ply) : null;
  const line = named && pos?.lines.find((l) => l.uci === named.uci);
  if (named && pos && line && bundle.game.moves[named.ply - 1]?.uci !== named.uci) {
    out.push({ kind: 'line', fen: pos.fen_before, line: line.pv.length ? line.pv : [line.uci], san: named.san });
  }
  const plies = named ? [named.ply] : [];
  // A talk about the game names its moves: each one that can only mean one moment leads there.
  if (message.about?.key === 'game') {
    for (const span of reply.answer) {
      if (span.kind !== 'move') continue;
      const at = bundle.game.moves.flatMap((m, i) => (m.uci === span.uci && m.san === span.san ? [i + 1] : []));
      if (at.length === 1) plies.push(at[0]!);
    }
  }
  for (const ply of [...new Set(plies)].filter((p) => p !== here && bundle.game.moves[p - 1]).slice(0, MAX_GAME_MOVES)) {
    out.push({ kind: 'goto', ply, label: gameMoveLabel(bundle, { ply, san: bundle.game.moves[ply - 1]!.san, color: ply % 2 ? 'w' : 'b' }) });
  }
  return out;
}

function actions(s: AppState, message: CoachChatMessage, canTrain: boolean): CoachAction[] {
  if (message.builtIn) return builtInActions(s, message);
  const out = lineActions(message);
  // The card around the conversation offers these for its own move already.
  const inCard = s.screen === 'review' && coachTogether(s.settings);
  for (const ply of errorPlies(s, message)) {
    if (inCard && ply === s.ply) continue;
    const analysis = effectivePlyAnalysis(s, ply);
    if (!analysis) continue;
    const label = gameMoveLabel(s.bundle!, analysis);
    if (canRetry({ ...s, ply })) out.push({ kind: 'retry', ply, label });
    if (canTrain && hasEngineAnalysis(s.bundle!) && !s.training[trainingKey(s.gameId, ply)]) out.push({ kind: 'train', ply, label });
  }
  return out;
}

export function reviewCoachView(s: AppState, canTrain: boolean): CoachChatView {
  const target = coachTarget(s);
  const answer = latestAnswer(currentTalk(s));
  const together = coachTogether(s.settings);
  return {
    ...(together ? {
      builtIn: builtIn(s, target),
      // A line played on the board is still part of the talk about its move.
      topics: s.screen === 'review' ? [...new Set([target.about.key, `ply:${s.ply}`])] : [target.about.key],
    } : {}),
    about: target.about,
    scope: target.request.scope,
    starters: starters(s, target),
    actions: answer && s.bundle ? actions(s, answer, canTrain) : [],
  };
}
