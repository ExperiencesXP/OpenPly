import type { AppSource } from '../data/appTypes';
import { DEFAULT_SETTINGS, type CoachNote, type ReviewSettings } from '../data/types';
import { onLocaleChange, t as tr } from '../i18n';
import { CoachConversation, coachTogether, fromSeat, latestAnswer, lineActions, type BuiltInReply, type CoachAbout, type CoachAction } from '../logic/coachChat';
import { gameMoveLabel } from '../logic/guide';
import { traceLine } from '../logic/lineStudy';
import type { Route } from '../logic/router';
import { CoachChatDrawer } from './coachChat';
import { spansToPlain } from './format';
import { openLineStudy } from './lineStudy';

/** An exercise the user is done with: solved, or its solution is on the screen. */
export interface CoachExercise {
  /** The same key keeps the conversation (a second attempt); another one starts a new one. */
  key: string;
  /** The position to solve, and the solution from it (UCI). Empty where there is no single one. */
  fen: string;
  solution: readonly string[];
  solved: boolean;
  /** The reviewed game it came from. */
  gameId?: string | null;
  ply?: number | null;
  /** Start the exercise over. */
  again?(): void;
}

/** What a Train section sees of the coach. Call `show` only when nothing is left to give away. */
export interface TrainCoach {
  show(exercise: CoachExercise): void;
  hide(): void;
}

interface Deps {
  source: AppSource;
  getSettings?(): ReviewSettings;
  go(route: Route): void;
}

const place = (fen: string) => fen.split(' ').slice(0, 4).join(' ');

/**
 * The coach for Train: one conversation on `host`, for whichever section has just finished an
 * exercise. An exercise from a reviewed game starts with the coach's note on the move played there.
 */
export class TrainCoachPanel implements TrainCoach {
  private readonly chat: CoachConversation;
  /** Built with the first finished exercise. */
  private drawer: CoachChatDrawer | null = null;
  private exercise: CoachExercise | null = null;
  private lastKey = '';
  /** The stored note on the move played in the game, and what the coach calls that move. */
  private note: { key: string; note: CoachNote; replies: BuiltInReply[]; about: CoachAbout } | null = null;

  constructor(private readonly host: HTMLElement, private readonly deps: Deps) {
    this.chat = new CoachConversation(deps.source, () => this.paint());
    onLocaleChange(() => this.paint());
  }

  private build(): CoachChatDrawer {
    return new CoachChatDrawer(this.host, {
      toggle: (open) => this.chat.set({ ...this.chat.state, open }),
      ask: (question, model) => this.ask(question, model),
      tell: (reply) => {
        if (this.note) this.chat.tell(reply, this.plain(reply.answer, this.note.note), this.note.note.class, this.note.about);
      },
      clear: () => {
        this.chat.reset();
        this.open();
      },
      playLine: (fen, line, label) => openLineStudy({
        fen,
        orientation: fen.split(' ')[1] === 'b' ? 'b' : 'w',
        lines: [{ name: label, steps: traceLine(fen, line) }],
      }),
      act: (action) => this.act(action),
    }, { scope: 'position', box: 'train', placeholder: () => tr('coachChat.placeholderExercise') });
  }

  show(exercise: CoachExercise): void {
    this.exercise = exercise;
    this.drawer ??= this.build();
    if (exercise.key !== this.lastKey) {
      // One exercise's questions never travel with the next: it may be from a screenshot.
      this.lastKey = exercise.key;
      this.note = null;
      this.chat.reset();
      void this.recall(exercise);
    } else this.paint();
  }

  private settings(): ReviewSettings {
    return this.deps.getSettings?.() ?? DEFAULT_SETTINGS;
  }

  private plain(spans: CoachNote['why'], note: CoachNote): string {
    return spansToPlain(spans, note.class, this.settings());
  }

  /** Look up what the coach said about this moment in the game. Stays on this computer. */
  private async recall({ key, fen, gameId, ply }: CoachExercise): Promise<void> {
    if (!gameId || !ply) return;
    try {
      const bundle = await this.deps.source.getBundle(gameId);
      const move = bundle.game.moves[ply - 1];
      const at = bundle.positions[ply - 1];
      const note = bundle.coach[ply - 1];
      if (key !== this.lastKey || !move || !note || !at || place(at.fen_before) !== place(fen)) return;
      this.note = { key, note, replies: fromSeat(note.replies ?? [], bundle, ply), about: { key, label: gameMoveLabel(bundle, { ply, san: move.san, color: ply % 2 ? 'w' : 'b' }) } };
      this.open();
    } catch {
      // The game is gone or was never analysed: there is nothing to recall.
    }
  }

  /** The note opens the conversation; the questions about it follow. */
  private open(): void {
    const known = this.note;
    if (!known || !coachTogether(this.settings()) || this.chat.state.messages.length) return this.paint();
    const { note, about } = known;
    const answer = [note.headline, note.why, note.better].filter((part) => part.length)
      .flatMap((part, i): CoachNote['why'] => (i ? [{ kind: 'text', text: ' ' }, ...part] : [...part, { kind: 'text', text: '.' }]));
    this.chat.set({
      ...this.chat.state,
      messages: [{ role: 'assistant', text: this.plain(answer, note), about, builtIn: { reply: { question: 'note', answer, next: known.replies }, cls: note.class } }],
    });
  }

  hide(): void {
    if (!this.exercise) return;
    this.exercise = null;
    this.paint();
  }

  private about() {
    return { key: this.lastKey, label: tr('coachChat.aboutExercise') };
  }

  private ask(question: string, model: string): void {
    const x = this.exercise;
    if (!x) return;
    void this.chat.ask(question, this.about(), {
      scope: 'position',
      fen: x.fen,
      gameId: x.gameId ?? null,
      ply: x.ply ?? null,
      exercise: x.solution.length ? { solution: [...x.solution], solved: x.solved } : null,
      model: model || null,
    });
  }

  private act(action: CoachAction): void {
    if (action.kind === 'again') this.exercise?.again?.();
    else if (action.kind === 'game') this.deps.go({ name: 'review', gameId: action.gameId, ...(action.ply ? { ply: action.ply } : {}) });
  }

  private paint(): void {
    const x = this.exercise;
    const answer = latestAnswer(this.chat.state);
    const actions: CoachAction[] = answer ? lineActions(answer) : [];
    if (answer && x?.again) actions.push({ kind: 'again' });
    if (answer && x?.gameId) actions.push({ kind: 'game', gameId: x.gameId, ply: x.ply ?? null });
    const settings = this.settings();
    const note = x && coachTogether(settings) ? this.note : null;
    this.drawer?.update(this.chat.state, settings, !!x && !!this.deps.source.coachChat, {
      about: this.about(),
      ...(note ? { builtIn: { replies: note.note.replies ?? [], cls: note.note.class } } : {}),
      canSetUp: !!this.deps.source.coachChat,
      starters: x?.solution.length
        ? [tr('coachChat.ask.exerciseWhy'), tr('coachChat.ask.exercisePattern'), tr('coachChat.ask.exerciseSpot')]
        : [tr('coachChat.ask.plan'), tr('coachChat.ask.threats'), tr('coachChat.ask.candidates')],
      actions,
    });
  }
}
