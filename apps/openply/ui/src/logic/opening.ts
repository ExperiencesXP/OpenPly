import { t as tr, type MessageKey } from '../i18n';
import { Chess } from 'chess.js';
import type { Game, Opening } from '../data/types';

export interface OpeningAtPly {
  opening: Opening | null;
  /** Ply of the exact or most recent named position. */
  ply: number | null;
  /** True only when the stepped-to position itself is in the book. */
  exact: boolean;
}

/** Exact position first, then the most recent named position as Lichess keeps showing after theory. */
export function openingAtPly(history: readonly (Opening | null)[] | undefined, ply: number): OpeningAtPly {
  const rows = history ?? [];
  const exact = rows[ply] ?? null;
  if (exact) return { opening: exact, ply, exact: true };
  for (let index = Math.min(ply, rows.length - 1); index >= 0; index -= 1) {
    const opening = rows[index] ?? null;
    if (opening) return { opening, ply: index, exact: false };
  }
  return { opening: null, ply: null, exact: false };
}

export function openingFamily(opening: Opening): string {
  return opening.family || opening.name.split(':')[0]?.trim() || opening.name;
}

// Original OpenPly copy, written for this feature. No Wikibooks text is bundled or fetched.
const DESCRIPTIONS: Readonly<Partial<Record<string, MessageKey>>> = {
  "King's Pawn Game": 'boardView.opening.openGamesBeginWith1E4',
  "Queen's Pawn Game": 'boardView.opening.closedGamesBeginWith1D4',
  'Sicilian Defense': 'boardView.opening.theSicilianAnswers1E4With',
  'Scandinavian Defense': 'boardView.opening.theScandinavianChallenges1E4Immediately',
  'French Defense': 'boardView.opening.theFrenchBuildsASolidD5',
  'Caro-Kann Defense': 'boardView.opening.theCaroKannSupportsD5With',
  'Ruy Lopez': 'boardView.opening.theRuyLopezPressuresTheKnight',
  'Italian Game': 'boardView.opening.theItalianDevelopsTheKingS',
  'Four Knights Game': 'boardView.opening.bothSidesDevelopTheirKnightsEarly',
  'Three Knights Opening': 'boardView.opening.whiteDevelopsAThirdMinorPiece',
  'Vienna Game': 'boardView.opening.theViennaDevelopsTheQueensideKnight',
  "Petrov's Defense": 'boardView.opening.petrovSDefenseMirrorsWhiteS',
  'Philidor Defense': 'boardView.opening.thePhilidorSupportsE5WithD6',
  'Pirc Defense': 'boardView.opening.thePircAllowsWhiteABroad',
  'Modern Defense': 'boardView.opening.theModernFianchettoesEarlyAndDelays',
  'Alekhine Defense': 'boardView.opening.alekhineSDefenseProvokesWhiteS',
  'Nimzowitsch Defense': 'boardView.opening.theNimzowitschDevelopsTheQueenS',
  'Queen’s Gambit': 'boardView.opening.theQueenSGambitOffersC4',
  "Queen's Gambit": 'boardView.opening.theQueenSGambitOffersC4',
  'Queen’s Gambit Declined': 'boardView.opening.blackSupportsD5WithE6Keeping',
  "Queen's Gambit Declined": 'boardView.opening.blackSupportsD5WithE6Keeping',
  'Queen’s Gambit Accepted': 'boardView.opening.blackTakesOnC4GivingUp',
  "Queen's Gambit Accepted": 'boardView.opening.blackTakesOnC4GivingUp',
  'Slav Defense': 'boardView.opening.theSlavReinforcesD5WithC6',
  'Semi-Slav Defense': 'boardView.opening.theSemiSlavCombinesC6And',
  'London System': 'boardView.opening.theLondonUsesARepeatableBf4',
  "King's Indian Defense": 'boardView.opening.theKingSIndianFianchettoesAnd',
  'Grünfeld Defense': 'boardView.opening.theGrNfeldLetsWhiteBuild',
  'Nimzo-Indian Defense': 'boardView.opening.theNimzoIndianPinsTheKnight',
  "Queen's Indian Defense": 'boardView.opening.theQueenSIndianFianchettoesThe',
  'Bogo-Indian Defense': 'boardView.opening.theBogoIndianChecksWithBb4',
  'Dutch Defense': 'boardView.opening.theDutchPlaysF5ToControl',
  'English Opening': 'boardView.opening.theEnglishPlaysC4ToContest',
  'Réti Opening': 'boardView.opening.theRTiDevelopsTheKing',
  'Zukertort Opening': 'boardView.opening.theZukertortBeginsWithNf3Keeping',
  'Bird Opening': 'boardView.opening.theBirdPlaysF4ToControl',
  'Barnes Opening': 'boardView.opening.theBarnesAdvancesTheFPawn',
  'Benoni Defense': 'boardView.opening.theBenoniAcceptsAnAsymmetricalD5',
  'Benko Gambit': 'boardView.opening.theBenkoSacrificesAQueensidePawn',
  'Budapest Gambit': 'boardView.opening.theBudapestSacrificesACentralPawn',
  'Trompowsky Attack': 'boardView.opening.theTrompowskyPinsTheKnightOn',
  'Catalan Opening': 'boardView.opening.theCatalanCombinesAQueensideFianchetto',
};

/** Short, licence-clean family copy; unknown families still get a useful, honest state. */
export function openingDescription(opening: Opening | null): string {
  if (!opening) return tr('boardView.opening.thisPositionIsOutsideTheEmbedded');
  const family = openingFamily(opening);
  const key = DESCRIPTIONS[opening.name] ?? DESCRIPTIONS[family];
  return key ? tr(key) : tr('boardView.opening.thisIsALineInThe', { value: family });
}

function named(eco: string, name: string, bookPlies: number): Opening {
  const [family = name, variation] = name.split(':').map((part) => part.trim());
  return { eco, name, family, variation: variation ?? null, book_plies: bookPlies, book_version: 'preview-book' };
}

const PREVIEW_LINES: [string, Opening][] = [
  ['f3', named('A00', 'Barnes Opening', 1)],
  ['e4', named('B00', "King's Pawn Game", 1)],
  ['e4 c5', named('B20', 'Sicilian Defense', 2)],
  ['e4 d5', named('B01', 'Scandinavian Defense', 2)],
  ['e4 d5 exd5 Qxd5', named('B01', 'Scandinavian Defense: Mieses-Kotrč Variation', 4)],
  ['d4', named('A40', "Queen's Pawn Game", 1)],
  ['Nf3', named('A04', 'Zukertort Opening', 1)],
  ['c4', named('A10', 'English Opening', 1)],
  ['e4 e5 Nf3 Nc6 Bb5', named('C60', 'Ruy Lopez', 5)],
  ['e4 e5 Nf3 Nc6 Bb5 a6', named('C70', 'Ruy Lopez: Morphy Defense', 6)],
  ['e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6', named('B90', 'Sicilian Defense: Najdorf Variation', 10)],
];

function key(fen: string, fields: number): string {
  return fen.split(/\s+/).slice(0, fields).join(' ');
}

const PREVIEW_BOOK = new Map<string, Opening>();
for (const [line, opening] of PREVIEW_LINES) {
  const chess = new Chess();
  for (const san of line.split(' ')) chess.move(san);
  PREVIEW_BOOK.set(key(chess.fen(), 4), opening);
  PREVIEW_BOOK.set(key(chess.fen(), 3), opening);
}

function previewLookup(fen: string): Opening | null {
  return PREVIEW_BOOK.get(key(fen, 4)) ?? PREVIEW_BOOK.get(key(fen, 3)) ?? null;
}

export function previewOpeningAt(fen: string): Opening | null {
  return previewLookup(fen);
}

/** Small deterministic book for the browser preview; desktop bundles use the full embedded book. */
export function previewOpeningHistory(game: Game): (Opening | null)[] {
  return [game.initial_fen, ...game.moves.map((move) => move.fen_after)].map(previewLookup);
}
