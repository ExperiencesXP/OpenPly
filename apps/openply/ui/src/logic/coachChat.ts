import type { AppSource, CoachChatReply, CoachChatRequest, CoachChatTurn, CoachProgressEvent, CoachSkill, ReplySegment } from '../data/appTypes';
import type { Color, MoveClass, ReviewBundle, ReviewSettings, Span } from '../data/types';
import { t, type MessageKey } from '../i18n';
import { en } from '../i18n/messages';

/**
 * The conversation with the coach. Offered questions are answered at once from the stored
 * analysis, without a model. Typed ones go to the model the user configured, which sees only the
 * facts the desktop shell gathers and what the built-in coach has already said.
 */
/** What a question was about, fixed when it was asked: the board may move on while the coach thinks. */
export interface CoachAbout {
  /** Two questions with the same key are about the same thing. */
  key: string;
  /** How the answer names it, such as "14. Nf3". */
  label: string;
  ply?: number | null;
}

/**
 * A question with its stored answer, as it comes with a move (`replies`) or a game (`talk`). The
 * question is any string: an archive may hold ones this version has no wording for.
 */
export interface BuiltInReply {
  question: string;
  answer: Span[];
  /** The questions that follow this answer. */
  next?: BuiltInReply[];
  /** The move the question names. */
  about?: { san: string; uci: string; ply: number } | null;
  /** Not about a move of the reader's own, so the question must not say "I" (see `fromSeat`). */
  other?: boolean;
  /** The question's own words, for answers built in the interface (Insights and Analysis). */
  ask?: string;
  /** What the answer is about on a screen without moves, such as one finding of the report. */
  subject?: string;
  /** The facts the answer was built from. Once they differ, the answer is out of date. */
  basis?: string;
  /** Games the answer names. */
  games?: { id: string; label: string }[];
  /** The finding a training session can start from. */
  train?: string;
}

export interface CoachChatMessage {
  role: 'user' | 'assistant';
  /** The user's question, or the assistant reply as plain text (sent back as history). */
  text: string;
  /** Validated reply segments (assistant only). */
  segments?: ReplySegment[];
  /** Moves the model wrote that are not legal anywhere under discussion. */
  illegal?: string[];
  model?: string;
  about?: CoachAbout | null;
  /** The built-in coach's part: an offered question, or its answer from the stored analysis. */
  builtIn?: { reply: BuiltInReply; cls: MoveClass; bestUci?: string | null };
  /** Games an archive answer names (assistant only). */
  games?: { id: string; label: string }[];
  /** Why a built-in answer no longer holds. It stays readable, but nothing builds on it. */
  stale?: string;
}

/** What the coach has done so far for the pending question. */
export interface CoachChatProgress {
  stage: 'reading' | 'thinking' | 'writing';
  skills: CoachSkill[];
  /** The latest words of the model's reasoning; '' when the model shares none. */
  thinking: string;
}

export interface CoachChatState {
  open: boolean;
  busy: boolean;
  progress: CoachChatProgress;
  draft: string;
  error: string | null;
  messages: CoachChatMessage[];
}

/** Turns kept in the conversation shown (older ones scroll away). */
export const MAX_CHAT_MESSAGES = 30;

const NO_PROGRESS: CoachChatProgress = { stage: 'reading', skills: [], thinking: '' };

export function emptyCoachChat(): CoachChatState {
  return { open: false, busy: false, progress: NO_PROGRESS, draft: '', error: null, messages: [] };
}

/** A new game or view: keep whether the drawer is open, drop the conversation. */
export function resetCoachChatMessages(state: CoachChatState): CoachChatState {
  return { ...emptyCoachChat(), open: state.open };
}

/**
 * Whether Coach AI is set up enough to ask: a provider other than `off`, and for an
 * OpenAI-compatible endpoint a base URL and a model. The drawer is hidden otherwise.
 */
export function coachAiConfigured(settings: ReviewSettings): boolean {
  const provider = settings.coach_ai_provider ?? 'off';
  if (provider === 'ollama') return true;
  if (provider === 'openai') {
    return Boolean(settings.coach_ai_base_url?.trim()) && Boolean(settings.coach_ai_model?.trim());
  }
  return false;
}

/**
 * Whether the built-in coach and the model share one conversation. Without a model there is
 * nothing to keep apart.
 */
export function coachTogether(settings: ReviewSettings): boolean {
  return !settings.coach_ai_separate || !coachAiConfigured(settings);
}

/** The local server's default model when none is set. */
export const DEFAULT_LOCAL_MODEL = 'qwen4:35b-a3b';

/** The configured default model for the active provider ('' while off or unset). */
export function coachAiDefaultModel(settings: ReviewSettings): string {
  const provider = settings.coach_ai_provider ?? 'off';
  if (provider === 'ollama') return settings.coach_ai_ollama_model?.trim() || DEFAULT_LOCAL_MODEL;
  if (provider === 'openai') return settings.coach_ai_model?.trim() ?? '';
  return '';
}

/** The pinned models of the active provider, as saved (without the default). */
export function coachAiPinned(settings: ReviewSettings): string[] {
  const provider = settings.coach_ai_provider ?? 'off';
  const list = provider === 'ollama' ? settings.coach_ai_ollama_pinned : provider === 'openai' ? settings.coach_ai_pinned : null;
  return (list ?? []).map((m) => m.trim()).filter(Boolean);
}

/** What each Ask Coach box's model picker offers: the default first, then the pinned models. */
export function coachAiModelChoices(settings: ReviewSettings): string[] {
  const out: string[] = [];
  for (const m of [coachAiDefaultModel(settings), ...coachAiPinned(settings)]) {
    if (m && !out.includes(m)) out.push(m);
  }
  return out;
}

/** A box's remembered pick, if it is still offered; otherwise the default. */
export function resolveCoachModel(settings: ReviewSettings, picked: string | null | undefined): string {
  const choices = coachAiModelChoices(settings);
  return picked && choices.includes(picked) ? picked : choices[0] ?? '';
}

export function coachAiProviderLabel(settings: ReviewSettings, model?: string | null): string {
  const provider = settings.coach_ai_provider ?? 'off';
  const name = model?.trim() || coachAiDefaultModel(settings);
  if (provider === 'ollama') return `Local · ${name}`;
  if (provider === 'openai') return name || 'OpenAI-compatible';
  return 'Off';
}

/**
 * The conversation as the shell's `history` (plain text, oldest first). Questions about something
 * other than `now` say so, or the model would read "this move" as the one on the board.
 */
export function chatHistory(state: CoachChatState, now: CoachAbout | null = null): CoachChatTurn[] {
  return state.messages.filter((m) => !m.stale).map((m) => ({
    role: m.role,
    content: m.role === 'user' && m.about && m.about.key !== now?.key ? `(About ${m.about.label}) ${m.text}` : m.text,
    ...(m.builtIn ? { built_in: true } : {}),
  }));
}

function capped(messages: CoachChatMessage[]): CoachChatMessage[] {
  return messages.length > MAX_CHAT_MESSAGES ? messages.slice(messages.length - MAX_CHAT_MESSAGES) : messages;
}

export function pushUserTurn(state: CoachChatState, question: string, about: CoachAbout | null = null): CoachChatState {
  return {
    ...state,
    busy: true,
    progress: NO_PROGRESS,
    draft: '',
    error: null,
    messages: capped([...state.messages, { role: 'user', text: question, about }]),
  };
}

/**
 * The questions as the reader would put them: marked where the move is not their own. `ply` is the
 * move the conversation belongs to; without one, each question goes by the move it names.
 */
export function fromSeat(
  replies: BuiltInReply[],
  bundle: { game: Pick<ReviewBundle['game'], 'user_color'>; analysis: { plies: readonly { ply: number; color: Color }[] } },
  ply?: number,
): BuiltInReply[] {
  const owner = bundle.game.user_color;
  return replies.map((reply) => {
    const at = ply ?? reply.about?.ply;
    const mover = at === undefined ? owner : bundle.analysis.plies.find((p) => p.ply === at)?.color;
    return { ...reply, other: !owner || mover !== owner, ...(reply.next ? { next: fromSeat(reply.next, bundle, ply) } : {}) };
  });
}

/** What an offered question says, or null when this version has no words for it. */
export function builtInQuestion(reply: BuiltInReply): string | null {
  if (reply.ask) return reply.ask;
  const other = `coachVoice.askOther.${reply.question}`;
  const key = reply.other && Object.hasOwn(en, other) ? other : `coachVoice.ask.${reply.question}`;
  if (!Object.hasOwn(en, key)) return null;
  const text = t(key as MessageKey, { san: reply.about?.san ?? '', ply: reply.about?.ply ?? '' });
  // Wording that names a move is useless without one.
  return !reply.about && (en[key as MessageKey] as string).includes('{san}') ? null : text;
}

function plain(spans: Span[]): string {
  return spans.map((s) => (s.kind === 'move' ? s.san : s.text)).join('');
}

/** Offered at once: enough to steer, not a menu. */
export const MAX_OFFERS = 3;

/**
 * The questions to offer now about `key`: what follows the latest answer, then the others not
 * asked yet. No question is offered twice while its answer is in the conversation.
 */
export function builtInOffers(messages: CoachChatMessage[], replies: BuiltInReply[], key: string): BuiltInReply[] {
  const told = messages.flatMap((m) => (m.role === 'assistant' && m.builtIn && !m.stale && m.about?.key === key ? [m.builtIn.reply] : [])).reverse();
  const id = (r: BuiltInReply) => JSON.stringify([builtInQuestion(r), plain(r.answer)]);
  const asked = new Set(told.map(id));
  const out: BuiltInReply[] = [];
  const words = new Set<string>();
  for (const reply of [...(told[0]?.next ?? []), ...replies, ...told.slice(1).flatMap((r) => r.next ?? [])]) {
    const text = builtInQuestion(reply);
    if (!text || !reply.answer?.length || asked.has(id(reply)) || words.has(text)) continue;
    words.add(text);
    out.push(reply);
    if (out.length === MAX_OFFERS) break;
  }
  return out;
}

/**
 * Add an offered question and its stored answer. A typed question the model is still working on
 * stays last, so its answer follows it.
 */
export function tellBuiltIn(state: CoachChatState, reply: BuiltInReply, answer: string, cls: MoveClass, about: CoachAbout, bestUci?: string | null): CoachChatState {
  const question = builtInQuestion(reply);
  if (!question) return state;
  const builtIn = { reply, cls, bestUci };
  const pending = state.busy ? state.messages.slice(-1) : [];
  const before = state.busy ? state.messages.slice(0, -1) : state.messages;
  return {
    ...state,
    messages: capped([
      ...before,
      { role: 'user', text: question, about, builtIn },
      { role: 'assistant', text: answer, about, builtIn },
      ...pending,
    ]),
  };
}

/**
 * The conversation with the built-in answers marked that no longer hold: `why` says what changed
 * since, or null while an answer still stands. An answer being read is never taken away.
 */
export function markStale(state: CoachChatState, why: (reply: BuiltInReply, about: CoachAbout) => string | null): CoachChatState {
  let changed = false;
  const messages = state.messages.map((m) => {
    if (!m.builtIn || !m.about) return m;
    const stale = why(m.builtIn.reply, m.about) ?? undefined;
    if (stale === m.stale) return m;
    changed = true;
    return { ...m, stale };
  });
  return changed ? { ...state, messages } : state;
}

/** The moves, squares and scores of an answer. They are the same in every language. */
const facts = (answer: Span[]) => answer.flatMap((s) => (s.kind === 'text' ? [] : [s.kind === 'move' ? `${s.san} ${s.uci}` : s.text])).sort().join('|');

/**
 * The conversation with the built-in coach's part in the page's language, after it has changed.
 * `now` gives the same questions again for what a turn was about. What the reader and the model
 * wrote stays as it is, and so does an answer the coach no longer gives.
 */
export function retell(state: CoachChatState, now: (about: CoachAbout) => BuiltInReply[], say: (answer: Span[], cls: MoveClass) => string): CoachChatState {
  const all = (replies: BuiltInReply[]): BuiltInReply[] => replies.flatMap((r) => [r, ...all(r.next ?? [])]);
  const known = new Map<string, BuiltInReply[]>();
  const messages = state.messages.map((m) => {
    if (!m.builtIn || !m.about || m.stale) return m;
    const { reply: old, cls } = m.builtIn;
    if (!known.has(m.about.key)) known.set(m.about.key, all(now(m.about)));
    const same = known.get(m.about.key)!.filter((r) => r.question === old.question && r.basis === old.basis && r.about?.ply === old.about?.ply && r.about?.uci === old.about?.uci);
    const reply = same.find((r) => facts(r.answer) === facts(old.answer)) ?? same[0];
    if (!reply) return m;
    const text = m.role === 'user' ? builtInQuestion(reply) ?? m.text : say(reply.answer, cls);
    return { ...m, text, builtIn: { ...m.builtIn, reply, cls } };
  });
  return { ...state, messages };
}

/** Fold one progress event into the pending question; anything after the answer is ignored. */
export function applyCoachProgress(state: CoachChatState, event: CoachProgressEvent): CoachChatState {
  if (!state.busy) return state;
  const now = state.progress;
  switch (event.kind) {
    case 'skills': return { ...state, progress: { ...now, stage: 'thinking', skills: event.skills } };
    case 'thinking': return { ...state, progress: { ...now, stage: 'thinking', thinking: event.text } };
    case 'writing': return { ...state, progress: { ...now, stage: 'writing', thinking: '' } };
  }
}

export function replyText(segments: ReplySegment[]): string {
  return segments.map((s) => s.text).join('');
}

export function pushAssistantTurn(state: CoachChatState, reply: CoachChatReply): CoachChatState {
  return {
    ...state,
    busy: false,
    error: null,
    messages: capped([
      ...state.messages,
      {
        role: 'assistant',
        text: replyText(reply.reply.segments),
        segments: reply.reply.segments,
        illegal: reply.reply.illegal_moves,
        model: reply.model,
        about: state.messages[state.messages.length - 1]?.about ?? null,
        games: reply.games ?? [],
      },
    ]),
  };
}

/** A failed request: the question stays in the box so it can be sent again. */
export function failCoachTurn(state: CoachChatState, error: string): CoachChatState {
  const last = state.messages[state.messages.length - 1];
  const messages = last?.role === 'user' ? state.messages.slice(0, -1) : state.messages;
  return { ...state, busy: false, error, draft: last?.role === 'user' ? last.text : state.draft, messages };
}

/**
 * A failure in the user's words: what to do about it, not what the HTTP client said. The shell's
 * messages are matched by their stable parts; an unknown one is shown as it is.
 */
export function coachErrorText(raw: string): string {
  const text = raw.replace(/^Coach AI: /, '');
  const status = Number(/ answered (\d{3})\b/.exec(text)?.[1] ?? 0);
  if (/Coach AI is off/.test(text)) return t('coachChat.error.off');
  if (/stays on this computer/.test(text)) return t('coachChat.error.screenshot');
  if (/not (been )?analysed/i.test(text)) return t('coachChat.error.notAnalysed');
  if (/could not reach (Ollama|the local server)/i.test(text)) return t('coachChat.error.unreachableLocal');
  if (/could not reach/i.test(text)) return t('coachChat.error.unreachable');
  if (/in time\b/.test(text)) return t('coachChat.error.slow');
  if (/not JSON|had no message|could not be read/.test(text)) return t('coachChat.error.answer');
  const known = status === 401 || status === 403 ? t('coachChat.error.key')
    : status === 404 ? t('coachChat.error.model')
      : status === 429 ? t('coachChat.error.busy')
        : status >= 500 ? t('coachChat.error.server') : '';
  if (!known) return text;
  // The server's own words often name the model or the limit; keep them after the advice.
  const detail = text.replace(/^.*? answered \d{3}[^:]*:?\s*/, '').trim();
  return detail ? `${known} ${t('coachChat.error.detail', { detail })}` : known;
}

/** One conversation outside Review: its state, its pending request and what to repaint. */
export class CoachConversation {
  state = emptyCoachChat();
  private token = 0;

  constructor(private readonly source: Pick<AppSource, 'coachChat'>, private readonly changed: () => void) {}

  set(next: CoachChatState): void {
    this.state = next;
    this.changed();
  }

  /** Forget the conversation; an answer still on its way is dropped. */
  reset(): void {
    this.token++;
    this.set(resetCoachChatMessages(this.state));
  }

  /** Answer an offered question from the stored analysis. */
  tell(reply: BuiltInReply, answer: string, cls: MoveClass, about: CoachAbout): void {
    this.set(tellBuiltIn(this.state, reply, answer, cls, about));
  }

  async ask(question: string, about: CoachAbout | null, request: Omit<CoachChatRequest, 'question' | 'history'>): Promise<void> {
    const text = question.trim();
    if (!text || this.state.busy || !this.source.coachChat) return;
    const history = chatHistory(this.state, about);
    const token = ++this.token;
    this.set(pushUserTurn(this.state, text, about));
    try {
      const reply = await this.source.coachChat({ ...request, history, question: text }, (event) => {
        if (token === this.token) this.set(applyCoachProgress(this.state, event));
      });
      if (token === this.token) this.set(pushAssistantTurn(this.state, reply));
    } catch (e) {
      if (token === this.token) this.set(failCoachTurn(this.state, e instanceof Error ? e.message : String(e)));
    }
  }
}

/**
 * What the user can do with an answer. The interface derives these from moves the shell checked and
 * from the open game, never from the model's prose, and nothing runs until one is clicked.
 */
export type CoachAction =
  | { kind: 'line'; fen: string; line: string[]; san: string }
  | { kind: 'retry' | 'train'; ply: number; label: string }
  | { kind: 'again' }
  | { kind: 'goto'; ply: number; label: string }
  | { kind: 'game'; gameId: string; ply?: number | null; label?: string }
  | { kind: 'train-claim'; claimId: string };

/** The first engine line in an answer, ready to be shown on the board. */
export function lineActions(message: CoachChatMessage): CoachAction[] {
  for (const seg of message.segments ?? []) {
    if (seg.kind === 'move' && seg.check === 'engine' && seg.fen && seg.line.length) {
      return [{ kind: 'line', fen: seg.fen, line: seg.line, san: seg.san ?? seg.text }];
    }
  }
  return [];
}

/** What the drawer shows around the conversation for the screen it is on. */
export interface CoachChatView {
  /** What the next question is about. */
  about: CoachAbout | null;
  starters: string[];
  /** Offers under the latest answer. */
  actions: CoachAction[];
  /** What the built-in coach can answer here. Absent where the two are kept apart. */
  builtIn?: { replies: BuiltInReply[]; cls: MoveClass };
  /**
   * Part of the coach's own card or panel, always open: turns about anything but these topics are
   * folded away, so the move on the board keeps the room.
   */
  topics?: string[];
  /** A model could be set up here. */
  canSetUp?: boolean;
  /** Replaces the box's placeholder and privacy line where one drawer serves two screens. */
  scope?: CoachChatRequest['scope'];
}

/** The latest answer, when nothing newer is pending. */
export function latestAnswer(state: CoachChatState): CoachChatMessage | null {
  const last = state.messages[state.messages.length - 1];
  return !state.busy && last?.role === 'assistant' ? last : null;
}
