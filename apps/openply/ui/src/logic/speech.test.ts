import { afterEach, describe, expect, it } from 'vitest';
import { setLanguage } from '../i18n';
import { DEFAULT_SETTINGS, type Span } from '../data/types';
import { spansToHtml } from '../ui/format';
import {
  chunkForSpeech,
  evalToSpeech,
  joinSentences,
  pickVoice,
  rankVoices,
  proseToSpeech,
  sanToSpeech,
  spansToSpeech,
  voiceQuality,
  type VoiceLike,
} from './speech';

const v = (name: string, lang = 'en-US', extra: Partial<VoiceLike> = {}): VoiceLike => ({ name, lang, localService: true, default: false, ...extra });

describe('sanToSpeech', () => {
  it.each([
    ['e4', 'e4'],
    ['Nh6', 'knight h6'],
    ['Nxe5+', 'knight takes e5, check'],
    ['exd5', 'e takes d5'],
    ['Nbd7', 'knight b to d7'],
    ['R1xe1', 'rook 1 takes e1'],
    ['O-O', 'castles kingside'],
    ['O-O-O+', 'castles queenside, check'],
    ['e8=Q#', 'e8 promotes to queen, checkmate'],
    ['Qh5!?', 'queen h5'],
  ])('%s -> %s', (san, spoken) => {
    expect(sanToSpeech(san)).toBe(spoken);
  });
});

describe('evalToSpeech', () => {
  it.each([
    ['+1.20', 'plus 1 point 2'],
    ['−0.50', 'minus 0 point 5'],
    ['-0.05', 'minus 0 point 0 5'],
    ['+12.34', 'plus 12 point 3 4'],
    ['+2.00', 'plus 2'],
    ['0.00', 'level'],
    ['-0.00', 'level'],
    ['#3', 'mate in 3'],
    ['M4', 'mate in 4'],
    ['#-2', 'mated in 2'],
    ['-M2', 'mated in 2'],
  ])('%s -> %s', (text, spoken) => {
    expect(evalToSpeech(text)).toBe(spoken);
  });
});

describe('spansToSpeech', () => {
  it('says the class label and spells out moves and scores', () => {
    const headline: Span[] = [{ kind: 'move', san: 'Nh6', uci: 'g8h6' }, { kind: 'text', text: ' is {a:class}' }];
    expect(spansToSpeech(headline, 'inaccuracy', DEFAULT_SETTINGS)).toBe('knight h6 is an inaccuracy');
    const why: Span[] = [{ kind: 'text', text: 'After ' }, { kind: 'move', san: 'Bxf7+', uci: 'c4f7' }, { kind: 'text', text: ' it is ' }, { kind: 'eval', text: '+2.40' }, { kind: 'text', text: '.' }];
    expect(spansToSpeech(why, 'mistake', DEFAULT_SETTINGS)).toBe('After bishop takes f7, check it is plus 2 point 4.');
  });

  it.each([
    ['After Kd2, consider Bb5.', 'After king d2, consider bishop b5.'],
    ['The line is O-O Nxe5+ e8=Q#.', 'The line is castles kingside knight takes e5, check e8 promotes to queen, checkmate.'],
    ['Control e4 in the B12 opening.', 'Control e4 in the B12 opening.'],
  ])('reads %s aloud while preserving the displayed notation', (text, spoken) => {
    const spans: Span[] = [{ kind: 'text', text }];
    expect(spansToSpeech(spans, 'good', DEFAULT_SETTINGS)).toBe(spoken);
    expect(spansToHtml(spans, 'good', DEFAULT_SETTINGS)).toBe(text);
  });

  it.each([
    ['+1.8', 'plus 1 point 8'],
    ['-1.8', 'minus 1 point 8'],
  ])('reads the best-move score %s aloud', (score, spoken) => {
    const spans: Span[] = [
      { kind: 'text', text: 'Your score would have been ' },
      { kind: 'eval', text: score },
      { kind: 'text', text: '.' },
    ];
    expect(spansToSpeech(spans, 'mistake', DEFAULT_SETTINGS)).toBe(`Your score would have been ${spoken}.`);
    expect(spansToHtml(spans, 'mistake', DEFAULT_SETTINGS)).toContain(`>${score}<`);
  });

  it('uses custom class names', () => {
    const s = { ...DEFAULT_SETTINGS, class_labels: { blunder: 'Clown' } };
    expect(spansToSpeech([{ kind: 'move', san: 'Qd1', uci: 'd8d1' }, { kind: 'text', text: ' is {a:class}' }], 'blunder', s)).toBe('queen d1 is a Clown');
  });
});

describe('proseToSpeech', () => {
  it.each([
    ['After 1. e4 c5 2. Nf3 Black plays 2...Nc6.', 'en', 'After 1 e4 c5 2 knight f3 Black plays 2 knight c6.'],
    ['Better was Nxe5+ (+1.20).\nMate follows: #3', 'en', 'Better was knight takes e5, check (plus 1 point 2). Mate follows: mate in 3.'],
    ['Opening\n\nSicilian Defence\n', 'en', 'Opening. Sicilian Defence.'],
    ['It was played in 2020. The 3 pawns stay.', 'en', 'It was played in 2020. The 3 pawns stay.'],
    ['Sf3 ist kein Zug, Nf3 schon: −0,50', 'de', 'Sf3 ist kein Zug, Springer f3 schon: minus 0 Komma 5.'],
    ['Juega 12. O-O', 'es', 'Juega 12 enroque corto.'],
  ] as const)('reads %j in %s', (text, language, spoken) => {
    expect(proseToSpeech(text, language)).toBe(spoken);
  });
});

describe('joinSentences and chunkForSpeech', () => {
  it('ends each part with a full stop and capitalises it', () => {
    expect(joinSentences(['knight h6 is good', '', 'it develops.'])).toBe('Knight h6 is good. It develops.');
    expect(joinSentences(['e4 is book'])).toBe('e4 is book.');
  });

  it('keeps chunks under the limit and splits on sentences first', () => {
    const text = 'One short sentence. Another short sentence. ' + 'word '.repeat(80).trim() + '. Last.';
    const chunks = chunkForSpeech(text, 60);
    expect(chunks.every((c) => c.length <= 60)).toBe(true);
    expect(chunks[0]).toBe('One short sentence. Another short sentence.');
    expect(chunks.join(' ').replace(/\s+/g, ' ')).toBe(text.replace(/\s+/g, ' '));
  });
});

describe('voice ranking', () => {
  it('rates natural and enhanced voices above standard and robotic ones', () => {
    expect(voiceQuality(v('Microsoft Aria Online (Natural) - English (United States)'))).toBe('natural');
    expect(voiceQuality(v('Samantha (Enhanced)'))).toBe('enhanced');
    expect(voiceQuality(v('Google US English'))).toBe('enhanced');
    expect(voiceQuality(v('Microsoft David - English (United States)'))).toBe('standard');
    expect(voiceQuality(v('eSpeak English'))).toBe('basic');
    expect(voiceQuality(v('Zarvox'))).toBe('basic');
  });

  it('puts the best English voice first and drops other languages', () => {
    const voices = [
      v('eSpeak English', 'en'),
      v('Microsoft David - English (United States)', 'en-US', { default: true }),
      v('Thomas', 'fr-FR'),
      v('Daniel (Enhanced)', 'en-GB'),
      v('Microsoft Aria Online (Natural) - English (United States)', 'en-US', { localService: false }),
    ];
    const ranked = rankVoices(voices, 'en-US').map((x) => x.name);
    expect(ranked[0]).toBe('Microsoft Aria Online (Natural) - English (United States)');
    expect(ranked).not.toContain('Thomas');
    expect(ranked[ranked.length - 1]).toBe('eSpeak English');
    // A British reader gets the British voice first.
    expect(rankVoices(voices, 'en-GB')[0]!.name).toBe('Daniel (Enhanced)');
    // A reader in another language still gets English, since the coach writes English.
    expect(rankVoices(voices, 'fr-FR')[0]!.name).toBe('Microsoft Aria Online (Natural) - English (United States)');
  });

  it('keeps the saved voice when it exists, else falls back to the best', () => {
    const voices = [v('Fred'), v('Samantha (Enhanced)')];
    expect(pickVoice(voices, 'Fred')!.name).toBe('Fred');
    expect(pickVoice(voices, 'Gone')!.name).toBe('Samantha (Enhanced)');
    expect(pickVoice(voices, null)!.name).toBe('Samantha (Enhanced)');
    expect(pickVoice([], null)).toBeNull();
  });
});

describe('Spanish and German', () => {
  afterEach(() => setLanguage('en'));

  it.each([
    ['Nxe5+', 'caballo captura en e5, jaque', 'Springer schlägt e5, Schach'],
    ['exd5', 'e captura en d5', 'e schlägt d5'],
    ['Nbd7', 'caballo de b a d7', 'Springer von b nach d7'],
    ['R1xe1', 'torre de 1 captura en e1', 'Turm von 1 schlägt e1'],
    ['O-O', 'enroque corto', 'kurze Rochade'],
    ['O-O-O+', 'enroque largo, jaque', 'lange Rochade, Schach'],
    ['e8=Q#', 'e8, promoción a dama, jaque mate', 'e8, Umwandlung in Dame, Schachmatt'],
  ])('%s', (san, es, de) => {
    expect(sanToSpeech(san, 'es')).toBe(es);
    expect(sanToSpeech(san, 'de')).toBe(de);
  });

  it.each([
    ['+1.20', 'más 1 coma 2', 'plus 1 Komma 2'],
    ['-0.5', 'menos 0 coma 5', 'minus 0 Komma 5'],
    ['0.0', 'igualdad', 'ausgeglichen'],
    ['M3', 'mate en 3', 'Matt in 3'],
    ['-M2', 'mate en 2 para el otro bando', 'Matt in 2 für die andere Seite'],
  ])('%s', (text, es, de) => {
    expect(evalToSpeech(text, 'es')).toBe(es);
    expect(evalToSpeech(text, 'de')).toBe(de);
  });

  it('reads a headline and its sentence without any English', () => {
    setLanguage('de');
    const headline: Span[] = [{ kind: 'move', san: 'Nxe5', uci: 'f3e5' }, { kind: 'text', text: ' is {class}' }];
    expect(spansToSpeech(headline, 'blunder', DEFAULT_SETTINGS)).toBe('Springer schlägt e5: Grober Fehler');
    expect(spansToSpeech([{ kind: 'text', text: 'nach Nf3 folgt Qh5+.' }], 'blunder', DEFAULT_SETTINGS)).toBe('nach Springer f3 folgt Dame h5, Schach.');
  });

  it('offers and picks only voices of the language', () => {
    const all = [v('Aria', 'en-US'), v('Helena', 'es-ES'), v('Sabina', 'es-MX'), v('Katja', 'de-DE')];
    expect(rankVoices(all, 'es-MX', 'es').map((x) => x.name)).toEqual(['Sabina', 'Helena']);
    expect(rankVoices(all, 'en-US', 'de').map((x) => x.name)).toEqual(['Katja']);
    expect(pickVoice(all, 'Aria', 'en-US', 'de')?.name).toBe('Katja');
    expect(pickVoice(all, 'Katja', 'en-US', 'en')?.name).toBe('Aria');
    expect(pickVoice([v('Aria')], 'Aria', 'en-US', 'es')).toBeNull();
  });
});
