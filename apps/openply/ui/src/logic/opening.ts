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
  "King's Pawn Opening": 'boardView.opening.openGamesBeginWith1E4',
  "King's Knight Opening": 'boardView.opening.openGamesBeginWith1E4',
  "Queen's Pawn Game": 'boardView.opening.closedGamesBeginWith1D4',
  'Sicilian Defense': 'boardView.opening.theSicilianAnswers1E4With',
  'Sicilian Defense: Najdorf Variation': 'boardView.opening.sicilianNajdorf',
  'Sicilian Defense: Dragon Variation': 'boardView.opening.sicilianDragon',
  'Sicilian Defense: Accelerated Dragon': 'boardView.opening.sicilianAcceleratedDragon',
  'Sicilian Defense: Alapin Variation': 'boardView.opening.sicilianAlapin',
  'Sicilian Defense: Closed': 'boardView.opening.sicilianClosed',
  'Sicilian Defense: Smith-Morra Gambit': 'boardView.opening.sicilianSmithMorra',
  'Sicilian Defense: Smith-Morra Gambit Accepted': 'boardView.opening.sicilianSmithMorra',
  'Sicilian Defense: Nyezhmetdinov-Rossolimo Attack': 'boardView.opening.sicilianRossolimo',
  'Scandinavian Defense': 'boardView.opening.theScandinavianChallenges1E4Immediately',
  'French Defense': 'boardView.opening.theFrenchBuildsASolidD5',
  'French Defense: Advance Variation': 'boardView.opening.frenchAdvance',
  'French Defense: Winawer Variation': 'boardView.opening.frenchWinawer',
  'Caro-Kann Defense': 'boardView.opening.theCaroKannSupportsD5With',
  'Caro-Kann Defense: Advance Variation': 'boardView.opening.caroKannAdvance',
  'Ruy Lopez': 'boardView.opening.theRuyLopezPressuresTheKnight',
  'Ruy Lopez: Morphy Defense': 'boardView.opening.ruyLopezMorphy',
  'Ruy Lopez: Berlin Defense': 'boardView.opening.ruyLopezBerlin',
  'Ruy Lopez: Exchange Variation': 'boardView.opening.ruyLopezExchange',
  'Italian Game': 'boardView.opening.theItalianDevelopsTheKingS',
  'Italian Game: Giuoco Piano': 'boardView.opening.italianGiuocoPiano',
  'Italian Game: Two Knights Defense': 'boardView.opening.italianTwoKnights',
  'Italian Game: Evans Gambit': 'boardView.opening.italianEvansGambit',
  'Italian Game: Evans Gambit Accepted': 'boardView.opening.italianEvansGambit',
  'Four Knights Game': 'boardView.opening.bothSidesDevelopTheirKnightsEarly',
  'Three Knights Opening': 'boardView.opening.whiteDevelopsAThirdMinorPiece',
  'Scotch Game': 'boardView.opening.scotchGame',
  "Bishop's Opening": 'boardView.opening.bishopsOpening',
  'Vienna Game': 'boardView.opening.theViennaDevelopsTheQueensideKnight',
  'Vienna Gambit': 'boardView.opening.theViennaDevelopsTheQueensideKnight',
  "King's Gambit": 'boardView.opening.kingsGambit',
  "King's Gambit Accepted": 'boardView.opening.kingsGambit',
  "King's Gambit Declined": 'boardView.opening.kingsGambit',
  'Center Game': 'boardView.opening.centerGame',
  'Center Game Accepted': 'boardView.opening.centerGame',
  'Danish Gambit': 'boardView.opening.danishGambit',
  'Danish Gambit Accepted': 'boardView.opening.danishGambit',
  'Danish Gambit Declined': 'boardView.opening.danishGambit',
  'Ponziani Opening': 'boardView.opening.ponzianiOpening',
  'Latvian Gambit': 'boardView.opening.latvianGambit',
  'Latvian Gambit Accepted': 'boardView.opening.latvianGambit',
  'Elephant Gambit': 'boardView.opening.elephantGambit',
  "Petrov's Defense": 'boardView.opening.petrovSDefenseMirrorsWhiteS',
  'Russian Game': 'boardView.opening.petrovSDefenseMirrorsWhiteS',
  'Philidor Defense': 'boardView.opening.thePhilidorSupportsE5WithD6',
  'Pirc Defense': 'boardView.opening.thePircAllowsWhiteABroad',
  'Modern Defense': 'boardView.opening.theModernFianchettoesEarlyAndDelays',
  'Alekhine Defense': 'boardView.opening.alekhineSDefenseProvokesWhiteS',
  'Nimzowitsch Defense': 'boardView.opening.theNimzowitschDevelopsTheQueenS',
  'Owen Defense': 'boardView.opening.owenDefense',
  'St. George Defense': 'boardView.opening.stGeorgeDefense',
  "Queen's Gambit": 'boardView.opening.theQueenSGambitOffersC4',
  "Queen's Gambit Declined": 'boardView.opening.blackSupportsD5WithE6Keeping',
  "Queen's Gambit Declined: Exchange Variation": 'boardView.opening.qgdExchange',
  "Queen's Gambit Declined: Ragozin Defense": 'boardView.opening.qgdRagozin',
  "Queen's Gambit Accepted": 'boardView.opening.blackTakesOnC4GivingUp',
  'Slav Defense': 'boardView.opening.theSlavReinforcesD5WithC6',
  'Semi-Slav Defense': 'boardView.opening.theSemiSlavCombinesC6And',
  'Semi-Slav Defense Accepted': 'boardView.opening.theSemiSlavCombinesC6And',
  'Tarrasch Defense': 'boardView.opening.tarraschDefense',
  'London System': 'boardView.opening.theLondonUsesARepeatableBf4',
  "Queen's Pawn Game: London System": 'boardView.opening.theLondonUsesARepeatableBf4',
  'Indian Defense: London System': 'boardView.opening.theLondonUsesARepeatableBf4',
  'Indian Defense: Accelerated London System': 'boardView.opening.theLondonUsesARepeatableBf4',
  'Colle System': 'boardView.opening.colleSystem',
  "Queen's Pawn Game: Colle System": 'boardView.opening.colleSystem',
  'Rapport-Jobava System': 'boardView.opening.rapportJobavaSystem',
  'Torre Attack': 'boardView.opening.torreAttack',
  'Richter-Veresov Attack': 'boardView.opening.richterVeresovAttack',
  'Blackmar-Diemer Gambit': 'boardView.opening.blackmarDiemerGambit',
  'Blackmar-Diemer Gambit Accepted': 'boardView.opening.blackmarDiemerGambit',
  'Blackmar-Diemer Gambit Declined': 'boardView.opening.blackmarDiemerGambit',
  'Englund Gambit': 'boardView.opening.englundGambit',
  'Englund Gambit Declined': 'boardView.opening.englundGambit',
  'Indian Defense': 'boardView.opening.indianDefense',
  "King's Indian Defense": 'boardView.opening.theKingSIndianFianchettoesAnd',
  'Old Indian Defense': 'boardView.opening.oldIndianDefense',
  'Grünfeld Defense': 'boardView.opening.theGrNfeldLetsWhiteBuild',
  'Neo-Grünfeld Defense': 'boardView.opening.neoGrunfeldDefense',
  'Nimzo-Indian Defense': 'boardView.opening.theNimzoIndianPinsTheKnight',
  "Queen's Indian Defense": 'boardView.opening.theQueenSIndianFianchettoesThe',
  'Bogo-Indian Defense': 'boardView.opening.theBogoIndianChecksWithBb4',
  'Dutch Defense': 'boardView.opening.theDutchPlaysF5ToControl',
  'English Opening': 'boardView.opening.theEnglishPlaysC4ToContest',
  'English Defense': 'boardView.opening.englishDefense',
  'Réti Opening': 'boardView.opening.theRTiDevelopsTheKing',
  'Zukertort Opening': 'boardView.opening.theZukertortBeginsWithNf3Keeping',
  "King's Indian Attack": 'boardView.opening.kingsIndianAttack',
  'Bird Opening': 'boardView.opening.theBirdPlaysF4ToControl',
  'Nimzo-Larsen Attack': 'boardView.opening.nimzoLarsenAttack',
  'Polish Opening': 'boardView.opening.polishOpening',
  'Hungarian Opening': 'boardView.opening.hungarianOpening',
  'Grob Opening': 'boardView.opening.grobOpening',
  'Van Geet Opening': 'boardView.opening.vanGeetOpening',
  'Barnes Opening': 'boardView.opening.theBarnesAdvancesTheFPawn',
  'Benoni Defense': 'boardView.opening.theBenoniAcceptsAnAsymmetricalD5',
  'Benko Gambit': 'boardView.opening.theBenkoSacrificesAQueensidePawn',
  'Benko Gambit Accepted': 'boardView.opening.theBenkoSacrificesAQueensidePawn',
  'Benko Gambit Declined': 'boardView.opening.theBenkoSacrificesAQueensidePawn',
  'Blumenfeld Countergambit': 'boardView.opening.blumenfeldCountergambit',
  'Blumenfeld Countergambit Accepted': 'boardView.opening.blumenfeldCountergambit',
  'Budapest Gambit': 'boardView.opening.theBudapestSacrificesACentralPawn',
  'Trompowsky Attack': 'boardView.opening.theTrompowskyPinsTheKnightOn',
  'Catalan Opening': 'boardView.opening.theCatalanCombinesAQueensideFianchetto',
  'Pterodactyl Defense': 'boardView.opening.pterodactylDefense',
  'Rat Defense': 'boardView.opening.ratDefense',
  'Hippopotamus Defense': 'boardView.opening.hippopotamusDefense',
};

function normaliseOpeningKey(text: string): string {
  return text.replace(/’/g, "'").trim();
}

/** Short, licence-clean variation and family copy; unknown families still get a useful fallback. */
export function openingDescription(opening: Opening): string {
  const family = openingFamily(opening);
  const fullName = normaliseOpeningKey(opening.name);
  const primaryLine = normaliseOpeningKey(opening.name.split(',')[0] ?? '');
  const normFamily = normaliseOpeningKey(family);
  const baseFamily = normaliseOpeningKey(family.split(',')[0] ?? '');
  const key =
    DESCRIPTIONS[fullName]
    ?? DESCRIPTIONS[primaryLine]
    ?? DESCRIPTIONS[normFamily]
    ?? DESCRIPTIONS[baseFamily];
  return key ? tr(key) : tr('boardView.opening.thisIsALineInThe', { value: family });
}

function named(eco: string, name: string, bookPlies: number): Opening {
  const [family = name, variation] = name.split(':').map((part) => part.trim());
  return { eco, name, family, variation: variation ?? null, book_plies: bookPlies, book_version: 'preview-book' };
}

const PREVIEW_LINES: [string, Opening][] = [
  ['f3', named('A00', 'Barnes Opening', 1)],
  ['e4', named('B00', "King's Pawn Game", 1)],
  ['e4 e5', named('C20', "King's Pawn Game", 2)],
  ['e4 e5 Nf3', named('C40', "King's Knight Opening", 3)],
  ['e4 e5 Nf3 Nc6', named('C44', "King's Knight Opening: Normal Variation", 4)],
  ['e4 e5 Nf3 Nf6', named('C42', "Petrov's Defense", 4)],
  ['e4 e5 Nf3 Nc6 Bb5', named('C60', 'Ruy Lopez', 5)],
  ['e4 e5 Nf3 Nc6 Bb5 a6', named('C70', 'Ruy Lopez: Morphy Defense', 6)],
  ['e4 e5 Nf3 Nc6 Bb5 Nf6', named('C65', 'Ruy Lopez: Berlin Defense', 6)],
  ['e4 e5 Nf3 Nc6 Bc4', named('C50', 'Italian Game', 5)],
  ['e4 e5 Nf3 Nc6 Bc4 Bc5', named('C50', 'Italian Game: Giuoco Piano', 6)],
  ['e4 e5 Nf3 Nc6 Bc4 Nf6', named('C55', 'Italian Game: Two Knights Defense', 6)],
  ['e4 e5 Nf3 Nc6 Bc4 Bc5 b4', named('C51', 'Italian Game: Evans Gambit', 7)],
  ['e4 e5 Nf3 Nc6 d4', named('C44', 'Scotch Game', 5)],
  ['e4 e5 f4', named('C30', "King's Gambit", 3)],
  ['e4 e5 Nc3', named('C25', 'Vienna Game', 3)],
  ['e4 c5', named('B20', 'Sicilian Defense', 2)],
  ['e4 c5 c3', named('B22', 'Sicilian Defense: Alapin Variation', 3)],
  ['e4 c5 Nf3', named('B27', 'Sicilian Defense', 3)],
  ['e4 c5 Nf3 d6', named('B50', 'Sicilian Defense', 4)],
  ['e4 c5 Nf3 d6 d4', named('B50', 'Sicilian Defense: Open', 5)],
  ['e4 c5 Nf3 d6 d4 cxd4', named('B50', 'Sicilian Defense: Open', 6)],
  ['e4 c5 Nf3 d6 d4 cxd4 Nxd4', named('B50', 'Sicilian Defense: Open', 7)],
  ['e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6', named('B54', 'Sicilian Defense: Open', 8)],
  ['e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3', named('B56', 'Sicilian Defense: Open', 9)],
  ['e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6', named('B90', 'Sicilian Defense: Najdorf Variation', 10)],
  ['e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 g6', named('B70', 'Sicilian Defense: Dragon Variation', 10)],
  ['e4 e6', named('C00', 'French Defense', 2)],
  ['e4 e6 d4 d5', named('C00', 'French Defense', 4)],
  ['e4 e6 d4 d5 e5', named('C02', 'French Defense: Advance Variation', 5)],
  ['e4 c6', named('B10', 'Caro-Kann Defense', 2)],
  ['e4 c6 d4 d5', named('B12', 'Caro-Kann Defense', 4)],
  ['e4 c6 d4 d5 e5', named('B12', 'Caro-Kann Defense: Advance Variation', 5)],
  ['e4 d5', named('B01', 'Scandinavian Defense', 2)],
  ['e4 d5 exd5 Qxd5', named('B01', 'Scandinavian Defense: Mieses-Kotrč Variation', 4)],
  ['d4', named('A40', "Queen's Pawn Game", 1)],
  ['d4 d5', named('D00', "Queen's Pawn Game", 2)],
  ['d4 d5 c4', named('D06', "Queen's Gambit", 3)],
  ['d4 d5 c4 e6', named('D30', "Queen's Gambit Declined", 4)],
  ['d4 d5 c4 dxc4', named('D20', "Queen's Gambit Accepted", 4)],
  ['d4 d5 c4 c6', named('D10', 'Slav Defense', 4)],
  ['d4 d5 Bf4', named('D00', "Queen's Pawn Game: London System", 3)],
  ['d4 Nf6', named('A45', 'Indian Defense', 2)],
  ['d4 Nf6 c4 g6', named('E60', "King's Indian Defense", 4)],
  ['d4 Nf6 c4 e6 Nc3 Bb4', named('E20', 'Nimzo-Indian Defense', 6)],
  ['Nf3', named('A04', 'Zukertort Opening', 1)],
  ['c4', named('A10', 'English Opening', 1)],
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
