import type { AppSource } from '../data/appTypes';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import { onLocaleChange, t as tr } from '../i18n';
import { CoachConversation, latestAnswer, lineActions, type CoachAction } from '../logic/coachChat';
import { traceLine } from '../logic/lineStudy';
import type { Route } from '../logic/router';
import { CoachChatDrawer } from './coachChat';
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

/** Ask Coach for Train: one drawer on `host`, for whichever section has just finished an exercise. */
export class TrainCoachPanel implements TrainCoach {
  private readonly chat: CoachConversation;
  /** Built with the first finished exercise. */
  private drawer: CoachChatDrawer | null = null;
  private exercise: CoachExercise | null = null;
  private lastKey = '';

  constructor(private readonly host: HTMLElement, private readonly deps: Deps) {
    this.chat = new CoachConversation(deps.source, () => this.paint());
    onLocaleChange(() => this.paint());
  }

  private build(): CoachChatDrawer {
    return new CoachChatDrawer(this.host, {
      toggle: (open) => this.chat.set({ ...this.chat.state, open }),
      ask: (question, model) => this.ask(question, model),
      clear: () => this.chat.reset(),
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
      this.chat.reset();
    } else this.paint();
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
    this.drawer?.update(this.chat.state, this.deps.getSettings?.() ?? DEFAULT_SETTINGS, !!x && !!this.deps.source.coachChat, {
      about: this.about(),
      starters: x?.solution.length
        ? [tr('coachChat.ask.exerciseWhy'), tr('coachChat.ask.exercisePattern'), tr('coachChat.ask.exerciseSpot')]
        : [tr('coachChat.ask.plan'), tr('coachChat.ask.threats'), tr('coachChat.ask.candidates')],
      actions,
    });
  }
}
