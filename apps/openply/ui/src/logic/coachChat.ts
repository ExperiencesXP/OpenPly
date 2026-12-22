import type { CoachChatReply, CoachChatTurn, CoachProgressEvent, CoachSkill, ReplySegment } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';

/**
 * The opt-in "Ask Coach" drawer. The model never sees anything but the facts the desktop shell
 * gathers; this module only keeps the conversation and decides when the drawer may show.
 */
export interface CoachChatMessage {
  role: 'user' | 'assistant';
  /** The user's question, or the assistant reply as plain text (sent back as history). */
  text: string;
  /** Validated reply segments (assistant only). */
  segments?: ReplySegment[];
  /** Moves the model wrote that are not legal anywhere under discussion. */
  illegal?: string[];
  model?: string;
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

/** The conversation as the shell's `history` (plain text, oldest first). */
export function chatHistory(state: CoachChatState): CoachChatTurn[] {
  return state.messages.map((m) => ({ role: m.role, content: m.text }));
}

function capped(messages: CoachChatMessage[]): CoachChatMessage[] {
  return messages.length > MAX_CHAT_MESSAGES ? messages.slice(messages.length - MAX_CHAT_MESSAGES) : messages;
}

export function pushUserTurn(state: CoachChatState, question: string): CoachChatState {
  return {
    ...state,
    busy: true,
    progress: NO_PROGRESS,
    draft: '',
    error: null,
    messages: capped([...state.messages, { role: 'user', text: question }]),
  };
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
