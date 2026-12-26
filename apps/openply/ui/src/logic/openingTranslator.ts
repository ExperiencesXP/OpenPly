import type { AppSource, OpeningTranslation, OpeningTranslationRequest } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';
import { languages, t as tr, type Language } from '../i18n';
import { coachAiConfigured, coachErrorText, resolveCoachModel } from './coachChat';

type TranslationSource = Pick<AppSource, 'cachedOpeningTranslation' | 'translateOpening' | 'cancelOpeningTranslation'>;

/** The English text on screen, and what a translation of it would use. */
export interface TranslationContext {
  /** Names the opening for Rust, which takes the text from its own cache. */
  request: OpeningTranslationRequest;
  /** The text shown. A translation of any other text is dropped. */
  source: string;
  target: TranslationTarget;
}

/** What a translation would be made with, and into which language. */
export interface TranslationTarget {
  model: string;
  /** The language as the reader typed it, or the name of the interface language. */
  language: string;
  /** Typed in Settings, so its language code is not known. */
  typed: boolean;
}

export interface TranslationView {
  target: TranslationTarget;
  busy: boolean;
  error: string | null;
  translation: OpeningTranslation | null;
  /** The reader went back to the English text of a translated opening. */
  original: boolean;
}

export type TranslationAction = 'translate' | 'cancel' | 'toggle';

/** Null while the feature is off or not set up, or in English without another language typed. */
export function translationTarget(settings: ReviewSettings, language: Language, source: TranslationSource): TranslationTarget | null {
  if (!source.translateOpening || !settings.coach_ai_translate_openings || !coachAiConfigured(settings)) return null;
  const model = resolveCoachModel(settings, settings.coach_ai_translate_model);
  const typed = settings.coach_ai_translate_language?.trim();
  if (typed) return { model, language: typed, typed: true };
  return language === 'en' ? null : { model, language: languages[language], typed: false };
}

function errorText(raw: string): string {
  if (/changed the chess moves/.test(raw)) return tr('openingTranslation.errorMoves');
  if (/not a translation|no opening text/.test(raw)) return tr('openingTranslation.errorAnswer');
  return coachErrorText(raw);
}

/** Never restarts, so an old request cannot be mistaken for a new one. */
let lastId = 0;

/**
 * Translates the Wikibooks text on the Analysis board when asked to. Following the board only
 * looks for a stored translation; {@link act} with `translate` is the one place that asks a model.
 */
export class OpeningTranslator {
  private context: TranslationContext | null = null;
  private key = '';
  /** The request on its way, or 0. */
  private running = 0;
  private translation: OpeningTranslation | null = null;
  private original = false;
  private error: string | null = null;

  constructor(private readonly source: TranslationSource, private readonly changed: () => void) {}

  get view(): TranslationView | null {
    if (!this.context) return null;
    const { translation, original, error } = this;
    return { target: this.context.target, busy: this.running !== 0, error, translation, original };
  }

  /** Follow the text on screen. Another text, language or model drops what was on its way. */
  sync(context: TranslationContext | null): void {
    const key = context ? JSON.stringify([context.source, context.target, context.request.language, context.request.moves]) : '';
    this.context = context;
    if (key === this.key) return;
    this.stop();
    this.key = key;
    this.translation = null;
    this.original = false;
    this.error = null;
    if (!context) return;
    void this.source.cachedOpeningTranslation?.(context.request)
      .then((found) => {
        if (key !== this.key || this.running || this.translation || found?.source !== context.source) return;
        this.translation = found;
        this.changed();
      })
      // The button is still there without a stored translation.
      .catch(() => undefined);
  }

  act(action: TranslationAction): void {
    if (action === 'translate') void this.translate();
    else if (action === 'cancel') this.stop();
    else this.original = !this.original;
    this.changed();
  }

  private stop(): void {
    if (!this.running) return;
    void this.source.cancelOpeningTranslation?.(this.running).catch(() => undefined);
    this.running = 0;
  }

  private async translate(): Promise<void> {
    const { context } = this;
    if (!context || this.running || !this.source.translateOpening) return;
    const id = ++lastId;
    this.running = id;
    this.error = null;
    try {
      const made = await this.source.translateOpening(id, context.request);
      if (id !== this.running) return;
      if (made.source === context.source) {
        this.translation = made;
        this.original = false;
      } else {
        this.error = tr('openingTranslation.errorAnswer');
      }
    } catch (e) {
      if (id !== this.running) return;
      this.error = errorText(e instanceof Error ? e.message : String(e));
    }
    this.running = 0;
    this.changed();
  }
}
