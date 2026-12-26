import type { AppSource, OpeningTranslation, OpeningTranslationRequest } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';
import { t as tr } from '../i18n';
import { coachAiConfigured, coachErrorText, resolveCoachModel } from './coachChat';

type TranslationSource = Pick<AppSource, 'cachedOpeningTranslation' | 'translateOpening' | 'cancelOpeningTranslation'>;

/** The English text on screen, and what a translation of it would use. */
export interface TranslationContext {
  /** Names the opening for Rust, which takes the text from its own cache. */
  request: OpeningTranslationRequest;
  /** The text shown. A translation of any other text is dropped. */
  source: string;
  model: string;
}

export interface TranslationView {
  model: string;
  busy: boolean;
  error: string | null;
  translation: OpeningTranslation | null;
  /** The reader went back to the English text of a translated opening. */
  original: boolean;
}

export type TranslationAction = 'translate' | 'cancel' | 'toggle';

/** The model that translates, or null while the feature is off, not set up or not needed. */
export function translationModel(settings: ReviewSettings, language: string, source: TranslationSource): string | null {
  if (!source.translateOpening || !settings.coach_ai_translate_openings || language === 'en' || !coachAiConfigured(settings)) return null;
  return resolveCoachModel(settings, settings.coach_ai_translate_model);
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
    return { model: this.context.model, busy: this.running !== 0, error, translation, original };
  }

  /** Follow the text on screen. Another text, language or model drops what was on its way. */
  sync(context: TranslationContext | null): void {
    const key = context ? JSON.stringify([context.source, context.model, context.request.language, context.request.moves]) : '';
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
