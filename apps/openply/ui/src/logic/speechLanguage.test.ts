import { describe, expect, it } from 'vitest';
import { evalToSpeech, proseToSpeech, rankVoices, sanToSpeech } from './speech';
import { SPEECH_LANGUAGES, speechLanguage, speechLanguageName, speechLanguageNamed } from './speechLanguage';

describe('languages to read aloud', () => {
  it('knows a language by its tag', () => {
    expect([speechLanguage('fr-CA'), speechLanguage('pt_BR'), speechLanguage('tlh'), speechLanguage(''), speechLanguage(null)]).toEqual(['fr', 'pt', null, null, null]);
  });

  it('knows a typed language by its own name or a common one', () => {
    for (const code of SPEECH_LANGUAGES) expect(speechLanguageNamed(` ${speechLanguageName(code).toUpperCase()} `)).toBe(code);
    expect([speechLanguageNamed('french'), speechLanguageNamed('Portuguese (Brazil)'), speechLanguageNamed('Klingon'), speechLanguageNamed('')]).toEqual(['fr', 'pt', null, null]);
  });
});

describe('moves in other languages', () => {
  it('are spelled out where the words are known', () => {
    expect(sanToSpeech('Nxe5+', 'fr')).toBe('cavalier prend en e5, échec');
    expect(sanToSpeech('O-O-O', 'it')).toBe('arrocco lungo');
    expect(sanToSpeech('Rad1', 'nl')).toBe('toren van a naar d1');
    expect(sanToSpeech('e8=Q#', 'pl')).toBe('e8, promocja: hetman, mat');
    expect(evalToSpeech('+1.20', 'pt')).toBe('mais 1 vírgula 2');
  });

  it('name the files in Cyrillic, which a Russian voice can say', () => {
    expect(sanToSpeech('Bxf7+', 'ru')).toBe('слон берёт на эф 7, шах');
    expect(proseToSpeech('Після 1. e4 c5 білі грають Nf3.', 'uk')).toBe('Після 1 е4 це 5 білі грають кінь еф 3.');
  });

  it('are read as written elsewhere, in sentences the language ends its own way', () => {
    expect(proseToSpeech('白棋走 Nf3。', 'zh')).toBe('白棋走 Nf3。');
    expect(sanToSpeech('Nf3', 'ja')).toBe('Nf3');
  });
});

it('ranks system voices of any of the languages', () => {
  const voice = (name: string, lang: string) => ({ name, lang, localService: true, default: false });
  expect(rankVoices([voice('A', 'pt-PT'), voice('B', 'pt-BR'), voice('C', 'en-US')], 'en-US', 'pt').map((v) => v.name)).toEqual(['B', 'A']);
});
