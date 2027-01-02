import { afterEach, expect, it } from 'vitest';
import { causeOf } from '../logic/blunderCauses';
import { findingText, insightsLabel, insightsUnit, ladderLabel, platformLabel } from './findings';
import { catalogs, setLanguage, setLocale, type MessageKey } from './index';

afterEach(() => {
  setLanguage('auto');
  setLocale('en-US');
});

const sources = import.meta.glob<string>('../../../../../crates/openply-insights/src/**/*.rs',
  { query: '?raw', import: 'default', eager: true });
/** Every string literal of a Rust file, without its tests, with `{…}` for each argument. */
const literals = (files: RegExp): string[] => Object.entries(sources).filter(([file]) => files.test(file))
  .flatMap(([, source]) => [...source.split('#[cfg(test)]')[0]!.replace(/^\s*\/\/.*$/gm, '').matchAll(/"((?:[^"\\]|\\.)*)"/g)])
  .map(([, text]) => text!.replace(/\\"/g, '"').replace(/\{[^}]*\}/g, '{}'));
const english = (prefix: string): string[] => (Object.keys(catalogs.en) as MessageKey[])
  .filter((key) => key.startsWith(prefix)).map((key) => String(catalogs.en[key]).replace(/\{\w+\}/g, '{}'));

const detectors = /detect\/(errors|conversion|openings|phases|splits|time|trends)\.rs$/;

it('has a template for every sentence openply-insights writes, and none it does not', () => {
  const rust = new Set(literals(detectors));
  expect(rust.size).toBeGreaterThan(100);
  const mine = new Set(english('insightsFinding.'));
  // One sentence there ends in either word, and one title in either colour.
  const either = (text: string) => text.replace(/, \{\} (?:lower|higher)\.$/, ', {} {}.').replace(/ended on time\.$/, 'ended on time.{}');
  for (const text of mine) expect(rust.has(text) || rust.has(either(text)), text).toBe(true);
  const covered = new Set([...mine].flatMap((text) => [text, either(text)]));
  // Sentences and titles: a capital or an argument first, then words.
  const sentences = [...rust].filter((text) => /^(?:[A-Z]|\{\}| In )/.test(text) && text.replace(/[^ ]/g, '').length >= 3
    && !causeOf(text));
  for (const text of sentences) expect(covered.has(text), text).toBe(true);
});

it('knows the labels openply-insights gives', () => {
  const rust = new Set(literals(/(?:detect\/(?:errors|motifs|quality|splits|phases|mod|trends)|model)\.rs$/));
  for (const group of ['axis', 'band', 'bandText', 'pressure', 'motif', 'speed', 'phase', 'hour', 'hourSpan', 'colour', 'platform']) {
    for (const text of english(`insightsLabel.${group}.`)) expect(rust.has(text), text).toBe(true);
  }
  for (const label of ['hung a piece', 'fell for a pin or skewer', 'Dropped a pawn', 'let a pawn promote']) expect(causeOf(label), label).toBeTruthy();
});

const samples: [english: string, german: string][] = [
  ['Italian Game is costing you points as Black', 'Italian Game kostet dich mit Schwarz Punkte'],
  ['As White you score 31% in the Italian Game (13 games, 1 win, 6 draws, 6 losses) against 52% in your other White games, 21 points lower.',
    'Mit Weiß holst du 31\u00a0% in Italian Game (13 Partien, 1 Sieg, 6 Remis, 6 Niederlagen), in deinen anderen Partien mit Weiß 52\u00a0%: 21 Punkte weniger.'],
  ['Allowed a fork drives your blunders', 'Hauptursache deiner Patzer: Gabel zugelassen'],
  ['42% of your 50 blunders (21 blunders) fall under "hung a piece". They come from 1 game.',
    '42\u00a0% deiner 50 Patzer (21 Patzer) gehören zu „Figur eingestellt“. Sie stammen aus 1 Partie.'],
  ['Your endgame is your weakest phase', 'Deine schwächste Phase: Endspiel'],
  ['Across 25 analysed games your endgame accuracy runs 9.4 accuracy points below your accuracy in the other phases of the same game.',
    'In 25 analysierten Partien liegt deine Genauigkeit in der Phase Endspiel 9,4 Genauigkeitspunkte unter der in den anderen Phasen derselben Partie.'],
  ['Blitz is your weakest time control', 'Deine schwächste Bedenkzeit: Blitz'],
  ['You play worse in the night', 'Deine schwächste Tageszeit: Nacht'],
  ['You score 40% between midnight and 06:00 (20 games) against 55% in your other games, 15 points lower.',
    'Du holst 40\u00a0% zwischen Mitternacht und 06:00 Uhr (20 Partien), in deinen anderen Partien 55\u00a0%: 15 Punkte weniger.'],
  ['You score 60% on chess.com (20 games) against 45% in your other games, 15 points higher.',
    'Du holst 60\u00a0% bei chess.com (20 Partien), in deinen anderen Partien 45\u00a0%: 15 Punkte mehr.'],
  ['9 of your 20 losses (45%) ended on time. In 4 of them the evaluation was still at least equal on your last move.',
    '9 deiner 20 Niederlagen (45\u00a0%) endeten durch Zeitüberschreitung. In 4 davon war die Bewertung bei deinem letzten Zug noch mindestens ausgeglichen.'],
  ['9 of your 20 losses (45%) ended on time. In 3 of the 4 analysed the evaluation was still at least equal on your last move.',
    '9 deiner 20 Niederlagen (45\u00a0%) endeten durch Zeitüberschreitung. In 3 der 4 analysierten war die Bewertung bei deinem letzten Zug noch mindestens ausgeglichen.'],
  ['9 of your 20 losses (45%) ended on time.', '9 deiner 20 Niederlagen (45\u00a0%) endeten durch Zeitüberschreitung.'],
  ['Your blitz rating is down 45', 'Deine Wertung ist um 45 gefallen (Blitz)'],
  ['Your rapid rating on Lichess is up 60', 'Deine Wertung bei Lichess ist um 60 gestiegen (Schnellschach)'],
  ['Over 30 rapid games on chess.com (90 days) your rating moved from about 1500 to about 1560.',
    'In 30 Partien bei chess.com (Schnellschach, 90 Tage) ging deine Wertung von etwa 1.500 auf etwa 1.560.'],
];

it('writes findings in the interface language with their own figures', () => {
  setLanguage('de');
  setLocale('de-DE');
  for (const [source, german] of samples) expect(findingText(source)).toBe(german);
  setLanguage('es');
  setLocale('es-ES');
  for (const [source] of samples) {
    const text = findingText(source);
    expect(text).not.toBe(source);
    expect(text).not.toMatch(/[{}]/);
  }
});

it('leaves English as it is, and a sentence it does not know', () => {
  setLanguage('en');
  for (const [source] of samples) expect(findingText(source)).toBe(source);
  setLanguage('de');
  expect(findingText('A finding from a newer version.')).toBe('A finding from a newer version.');
  expect(findingText('Something new drives your blunders')).toBe('Something new drives your blunders');
  expect(findingText('')).toBe('');
});

it('translates labels and units, and keeps unknown ones', () => {
  setLanguage('de');
  expect(insightsLabel('motif', 'pin_absolute', 'Absolute pin')).toBe('Absolute Fesselung');
  expect(insightsLabel('motif', 'zugzwang', 'Zugzwang')).toBe('Zugzwang');
  expect(platformLabel('over the board')).toBe('Partien am Brett');
  expect(ladderLabel(-3)).toBe('-3 Bauern im Rückstand');
  expect(insightsUnit('losses', 1)).toBe('Niederlage');
  expect(insightsUnit('studies', 2)).toBe('studies');
});
