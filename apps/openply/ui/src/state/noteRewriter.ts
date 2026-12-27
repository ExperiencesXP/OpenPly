import type { AppSource, ReplySegment } from '../data/appTypes';
import { documentLanguage } from '../i18n';
import { coachAiConfigured, coachAiDefaultModel } from '../logic/coachChat';
import { coachMayAnswer } from './coachContext';
import { cloudGradeAt, effectivePlyAnalysis, effectivePlyNote, effectivePlyPosition, plyAnalysis } from './selectors';
import type { AppState, Store } from './store';

/** A built-in note in the user's model's words. The shell has checked every move in it. */
export interface RichNote {
  segments: ReplySegment[];
  model: string;
}

/** Stepping through a game must not ask about every move on the way. */
export const REWRITE_DELAY_MS = 600;
/** Kept for going back and forth; a session through many games starts over. */
const MAX_NOTES = 300;

/**
 * Identifies the note on the coach's card, or null where there is none to rewrite: the setting is
 * off, grades are hidden, something else is on the card, or a running analysis may still change it.
 */
export function richNoteKey(s: AppState): string | null {
  const { settings, bundle } = s;
  if (!settings.coach_ai_rewrite_notes || !coachAiConfigured(settings) || !bundle) return null;
  if (s.screen !== 'review' || !coachMayAnswer(s)) return null;
  if (s.retry || s.variation || s.explore || s.compare || s.threat || s.playout) return null;
  const local = plyAnalysis(s);
  const p = effectivePlyAnalysis(s);
  const note = effectivePlyNote(s);
  const pos = effectivePlyPosition(s);
  if (!p || !note || !(note.why.length || note.better.length)) return null;
  if (!local && cloudGradeAt(s, s.ply)?.confirmed !== true) return null;
  return JSON.stringify([
    bundle.game.id,
    s.ply,
    p.class,
    note.headline,
    note.why,
    note.better,
    pos?.depth ?? 0,
    settings.coach_persona ?? 'classic',
    settings.coach_ai_provider,
    coachAiDefaultModel(settings),
    documentLanguage(),
  ]);
}

/**
 * Asks for a rewrite of the note the user has stopped at, one at a time. The built-in note stays on
 * the card until the answer is there, and for good when the shell refuses it.
 */
export class NoteRewriter {
  private wanted: string | null = null;
  private busy = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private waiting: { key: string; done: (note: RichNote | null | undefined) => void }[] = [];
  /** Notes the model got wrong: asking again would only cost time. */
  private readonly refused = new Set<string>();

  constructor(private readonly store: Store, private readonly source: Pick<AppSource, 'coachChat'>) {}

  /** Called on every state change; null while Review is not on screen. */
  follow(s: AppState | null): void {
    const key = s && this.source.coachChat && !s.richNotesHidden ? richNoteKey(s) : null;
    if (key === this.wanted) return;
    this.wanted = key;
    this.settle((at) => at !== key, undefined);
    this.schedule();
  }

  /**
   * The rewrite of `key`, for the voice: null when there will be none, a promise while it may still
   * come. The promise gives undefined when another note took this one's place.
   */
  expect(key: string): RichNote | null | Promise<RichNote | null | undefined> {
    const known = this.store.state.richNotes[key];
    if (known) return known;
    if (!this.source.coachChat || this.refused.has(key)) return null;
    // Asked already, and the server did not answer.
    if (key === this.wanted && !this.busy && this.timer === undefined) return null;
    return new Promise((done) => this.waiting.push({ key, done }));
  }

  private settle(which: (key: string) => boolean, note: RichNote | null | undefined): void {
    const done = this.waiting.filter((w) => which(w.key));
    this.waiting = this.waiting.filter((w) => !which(w.key));
    for (const w of done) w.done(note);
  }

  private schedule(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    const key = this.wanted;
    if (!key || this.busy || key in this.store.state.richNotes || this.refused.has(key)) return;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.rewrite(key);
    }, REWRITE_DELAY_MS);
  }

  private async rewrite(key: string): Promise<void> {
    const s = this.store.state;
    const position = effectivePlyPosition(s);
    if (!this.source.coachChat || !position || richNoteKey(s) !== key) return this.settle((at) => at === key, null);
    this.busy = true;
    try {
      const reply = await this.source.coachChat({
        scope: 'position',
        task: 'rewrite_note',
        gameId: s.bundle!.game.id,
        ply: s.ply,
        fen: position.fen_before,
        history: [],
        question: '',
        language: documentLanguage(),
      });
      if (this.wanted !== key || richNoteKey(this.store.state) !== key) return;
      const kept = this.store.state.richNotes;
      const others = Object.keys(kept).length < MAX_NOTES ? kept : {};
      const note = { segments: reply.reply.segments, model: reply.model };
      this.store.set({ richNotes: { ...others, [key]: note } });
      this.settle((at) => at === key, note);
    } catch (e) {
      // The built-in note is already there; a server that was away may answer for the next one.
      if (/does not check out/.test(e instanceof Error ? e.message : String(e))) this.refused.add(key);
    } finally {
      this.busy = false;
      this.settle((at) => at === key, null);
      if (this.wanted !== key) this.schedule();
    }
  }
}
