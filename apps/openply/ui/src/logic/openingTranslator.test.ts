import { afterEach, describe, expect, it, vi } from 'vitest';
import type { OpeningTranslation, OpeningTranslationRequest } from '../data/appTypes';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import { setLanguage } from '../i18n';
import { OpeningTranslator, translationTarget, type TranslationContext } from './openingTranslator';

const context = (over: Partial<TranslationContext> = {}, language = 'de', moves = ['e4', 'c5']): TranslationContext => ({
  request: { moves, fen: 'f', game_id: null, language },
  source: 'Invented text.',
  target: { model: 'tiny', language: 'Deutsch', typed: false },
  ...over,
});
const made = (text: string, source = 'Invented text.'): OpeningTranslation => ({ text, model: 'tiny', source });
const settle = () => new Promise((resolve) => setTimeout(resolve));

function setup(stored: OpeningTranslation | null = null) {
  const pending: { resolve: (t: OpeningTranslation) => void; reject: (e: unknown) => void }[] = [];
  const source = {
    cachedOpeningTranslation: vi.fn(async (_request: OpeningTranslationRequest) => stored),
    translateOpening: vi.fn((_id: number, _request: OpeningTranslationRequest) =>
      new Promise<OpeningTranslation>((resolve, reject) => pending.push({ resolve, reject }))),
    cancelOpeningTranslation: vi.fn(async (_id: number) => undefined),
  };
  const changed = vi.fn();
  return { source, pending, changed, translator: new OpeningTranslator(source, changed) };
}

afterEach(() => setLanguage('auto'));

describe('translationTarget', () => {
  const on: ReviewSettings = { ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama', coach_ai_ollama_model: 'tiny', coach_ai_ollama_pinned: ['other'], coach_ai_translate_openings: true };
  const { source } = setup();

  it('is null while off, not set up, in English or without the desktop shell', () => {
    expect(translationTarget(on, 'de', source)).toEqual({ model: 'tiny', language: 'Deutsch', typed: false });
    expect(translationTarget(DEFAULT_SETTINGS, 'de', source)).toBeNull();
    expect(translationTarget({ ...on, coach_ai_translate_openings: false }, 'de', source)).toBeNull();
    expect(translationTarget({ ...on, coach_ai_provider: 'off' }, 'de', source)).toBeNull();
    expect(translationTarget({ ...on, coach_ai_provider: 'openai' }, 'de', source)).toBeNull();
    expect(translationTarget(on, 'en', source)).toBeNull();
    expect(translationTarget(on, 'de', {})).toBeNull();
  });

  it('takes any typed language, in the English interface too', () => {
    const typed = { ...on, coach_ai_translate_language: ' 日本語 ' };
    for (const language of ['en', 'de'] as const) {
      expect(translationTarget(typed, language, source)).toEqual({ model: 'tiny', language: '日本語', typed: true });
    }
    expect(translationTarget({ ...on, coach_ai_translate_language: ' ' }, 'en', source)).toBeNull();
  });

  it('uses the picked model while it is still offered', () => {
    expect(translationTarget({ ...on, coach_ai_translate_model: 'other' }, 'es', source)?.model).toBe('other');
    expect(translationTarget({ ...on, coach_ai_translate_model: 'gone' }, 'es', source)?.model).toBe('tiny');
  });
});

describe('OpeningTranslator', () => {
  it('asks the model only when told to, whatever the board does', async () => {
    const { source, translator } = setup();
    translator.sync(null);
    for (const c of [context(), context(), context({ source: 'Other.' }), context({ target: { model: 'other', language: 'Deutsch', typed: false } }), context({ target: { model: 'tiny', language: 'Français', typed: true } }), context({}, 'es'), context({}, 'de', ['d4'])]) {
      translator.sync(c);
      await settle();
    }
    expect(source.cachedOpeningTranslation).toHaveBeenCalledTimes(6);
    expect(source.translateOpening).not.toHaveBeenCalled();
    translator.act('translate');
    translator.act('translate');
    expect(source.translateOpening).toHaveBeenCalledTimes(1);
    expect(translator.view?.busy).toBe(true);
  });

  it('shows a stored translation without a request, but not one of another text', async () => {
    const hit = setup(made('Gespeichert.'));
    hit.translator.sync(context());
    await settle();
    expect(hit.translator.view?.translation?.text).toBe('Gespeichert.');
    expect(hit.changed).toHaveBeenCalledTimes(1);
    expect(hit.source.translateOpening).not.toHaveBeenCalled();

    const old = setup(made('Veraltet.', 'An older text.'));
    old.translator.sync(context());
    await settle();
    expect(old.translator.view?.translation).toBeNull();
  });

  it('switches to the original and back, and translates again', async () => {
    const { translator, pending } = setup(made('Eins.'));
    translator.sync(context());
    await settle();
    translator.act('toggle');
    expect(translator.view?.original).toBe(true);
    translator.act('translate');
    expect(translator.view?.translation?.text).toBe('Eins.');
    pending[0]!.resolve(made('Zwei.'));
    await settle();
    expect(translator.view).toMatchObject({ busy: false, original: false, translation: { text: 'Zwei.' } });
  });

  it('cancels on request and when the text is no longer shown, and drops late answers', async () => {
    const { source, translator, pending } = setup();
    translator.sync(context());
    translator.act('translate');
    const [first] = source.translateOpening.mock.lastCall!;
    translator.act('cancel');
    expect(source.cancelOpeningTranslation).toHaveBeenLastCalledWith(first);
    expect(translator.view).toMatchObject({ busy: false, error: null });

    translator.act('translate');
    const [second] = source.translateOpening.mock.lastCall!;
    expect(second).not.toBe(first);
    pending[0]!.resolve(made('Zu spät.'));
    await settle();
    expect(translator.view).toMatchObject({ busy: true, translation: null });

    translator.sync(context({}, 'de', ['d4']));
    expect(source.cancelOpeningTranslation).toHaveBeenLastCalledWith(second);
    pending[1]!.reject(new Error('Coach AI: translation cancelled'));
    await settle();
    expect(translator.view).toMatchObject({ busy: false, error: null, translation: null });

    translator.act('translate');
    translator.sync(null);
    expect(source.cancelOpeningTranslation).toHaveBeenCalledTimes(3);
    expect(translator.view).toBeNull();
  });

  it('keeps what was shown when a translation fails, and says why', async () => {
    setLanguage('en');
    const { translator, pending } = setup(made('Eins.'));
    translator.sync(context());
    await settle();
    for (const [i, raw, shown] of [
      [0, 'Coach AI: the translation changed the chess moves', 'changed the chess moves. The previous text is kept'],
      [1, 'Coach AI: the model\'s answer was not a translation of the text', 'usable translation'],
      [2, 'Coach AI: could not reach Ollama', 'Nothing answered'],
    ] as const) {
      translator.act('translate');
      expect(translator.view?.error).toBeNull();
      pending[i]!.reject(raw);
      await settle();
      expect(translator.view).toMatchObject({ busy: false, translation: { text: 'Eins.' } });
      expect(translator.view?.error).toContain(shown);
    }
  });
});
