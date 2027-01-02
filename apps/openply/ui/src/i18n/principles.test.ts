import { afterEach, expect, it } from 'vitest';
import { catalogs, setLanguage, setLocale, type MessageKey } from './index';
import { principleName, principleRule, principleText } from './principles';

afterEach(() => {
  setLanguage('auto');
  setLocale('en-US');
});

const sources = import.meta.glob<string>('../../../../../crates/openply-principles/src/{lib,opening,middle,text}.rs', {
  query: '?raw',
  import: 'default',
  eager: true,
});

const literals = (files: RegExp): string[] =>
  Object.entries(sources)
    .filter(([file]) => files.test(file))
    .flatMap(([, source]) =>
      [...source.replace(/^\s*\/\/.*$/gm, '').matchAll(/"((?:[^"\\]|\\.)*)"/g)],
    )
    .map(([, text]) => text!.replace(/\\"/g, '"').replace(/\{[^}]*\}/g, '{}'));

const english = (prefix: string): string[] =>
  (Object.keys(catalogs.en) as MessageKey[])
    .filter((key) => key.startsWith(prefix))
    .map((key) => String(catalogs.en[key]).replace(/\{\w+\}/g, '{}'));

it('covers every title, explanation, advice, label and rule in openply-principles', () => {
  const libRust = new Set(literals(/lib\.rs$/));
  for (const text of english('insightsLabel.principle.')) expect(libRust.has(text), text).toBe(true);
  for (const text of english('insightsLabel.principleRule.')) expect(libRust.has(text), text).toBe(true);

  const rulesRust = new Set(literals(/(?:opening|middle|text)\.rs$/));
  expect(rulesRust.size).toBeGreaterThan(30);

  // Every title in English catalogs must exist verbatim in opening.rs / middle.rs.
  const titles = new Set(english('principleText.title.'));
  for (const title of titles) expect(rulesRust.has(title), title).toBe(true);

  // Every sentence-shaped literal in opening.rs and middle.rs must be matched by a template.
  const templates = new Set([
    ...titles,
    ...english('principleText.why.'),
    ...english('principleText.advice.'),
    ...english('principleText.withBest'),
    ...english('principleText.pieceOn'),
    ...english('principleText.joinAnd'),
    ...english('principleText.joinOr'),
    '{} point',
    '{} points',
  ]);
  const sentences = [...rulesRust].filter(
    (text) =>
      /^(?:[A-Z]|\{\})/.test(text) &&
      text.includes(' ') &&
      // Fragments combined inside opening.rs/middle.rs/text.rs into the full templates above:
      ![
        '{} {}',
        '{} {}.',
        '{} ({}) leaves {} of the {} shield pawns in front of the king on {} while the enemy {} already aim at it.',
        '{} Move a different piece only when something forces it.',
        '{} The engine preferred {}.',
        'Develop the {} on {} first.',
        '{} moves {}-{} away from the centre: you cover {} of the four centre squares, they cover {}; {}, and none of your pawns stands on d4, e4, d5 or e5.',
      ].includes(text),
  );
  for (const sentence of sentences) expect(templates.has(sentence), sentence).toBe(true);
});

const samples: [english: string, german: string][] = [
  ['Queen out before the minor pieces', 'Dame vor den Leichtfiguren im Spiel'],
  [
    '3. Qh5 brings the queen from d1 to h5 while 4 of 4 minor pieces still stand at home (knight on b1, bishop on c1, bishop on f1 and knight on g1).',
    '3. Qh5 zieht die Dame von d1 nach h5, während 4 von 4 Leichtfiguren noch auf ihren Ausgangsfeldern stehen (Springer auf b1, Läufer auf c1, Läufer auf f1 und Springer auf g1).',
  ],
  [
    'Develop the knight on b1 first. Move a different piece only when something forces it. The engine preferred Nf3.',
    'Entwickle zuerst den Springer auf b1. Zieh eine andere Figur nur, wenn etwas dich zwingt. Die Engine bevorzugte Nf3.',
  ],
  [
    '5. a4 moves a2-a4 away from the centre: you cover 1 of the four centre squares, they cover 4; their pawns hold d5 and e5, and none of your pawns stands on d4, e4, d5 or e5.',
    '5. a4 zieht a2-a4 weg vom Zentrum: du deckst 1 der vier Zentrumsfelder ab, der Gegner 4; seine Bauern besetzen d5 und e5 und keiner deiner Bauern steht auf d4, e4, d5 oder e5.',
  ],
  [
    '6. Kf1 leaves the king on e1 although O-O or O-O-O was legal, at least two minor pieces are out and you have no pawn left on the e-file.',
    '6. Kf1 lässt den König auf e1, obwohl O-O oder O-O-O legal war, mindestens zwei Leichtfiguren entwickelt sind und du keinen Bauern mehr auf der e-Linie hast.',
  ],
  [
    '14. Bxa6 takes the knight on a6 with the bishop from b5, but the exchange on a6 loses 2 points once they recapture.',
    '14. Bxa6 schlägt den Springer auf a6 mit dem Läufer von b5, doch der Abtausch auf a6 verliert nach dem Zurückschlagen 2 Punkte.',
  ],
  [
    '18. Re1 puts the rook on the e-file, where your own pawn on e2 blocks it, although the open d-file was available (Rd1).',
    '18. Re1 stellt den Turm auf die e-Linie, wo ihn dein eigener Bauer auf e2 blockiert, obwohl die offene d-Linie frei war (Rd1).',
  ],
  [
    '22. axb3 doubles your pawns on the b-file (b2 and b3).',
    '22. axb3 verdoppelt deine Bauern auf der b-Linie (b2 und b3).',
  ],
];

it('translates principle names, rules and violation sentences in German and Spanish', () => {
  setLanguage('de');
  setLocale('de-DE');
  expect(principleName('develop')).toBe('Figuren entwickeln');
  expect(principleRule('rooks')).toBe('Stell Türme auf Linien ohne eigene Bauern und halte sie von geschlossenen Linien fern.');
  for (const [source, german] of samples) expect(principleText(source)).toBe(german);

  setLanguage('es');
  setLocale('es-ES');
  expect(principleName('develop')).toBe('Desarrolla las piezas');
  for (const [source] of samples) {
    const out = principleText(source);
    expect(out).not.toBe(source);
    expect(out).not.toMatch(/[{}]/);
  }
});

it('leaves English and unknown sentences untouched', () => {
  setLanguage('en');
  for (const [source] of samples) expect(principleText(source)).toBe(source);
  setLanguage('de');
  expect(principleText('A principle from a future release.')).toBe('A principle from a future release.');
  expect(principleText('')).toBe('');
});
