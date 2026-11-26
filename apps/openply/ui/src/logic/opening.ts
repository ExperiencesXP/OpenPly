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
const DESCRIPTIONS: Readonly<Record<string, string>> = {
  "King's Pawn Game": 'Open games begin with 1.e4, contesting the centre and freeing the queen and a bishop for rapid development.',
  "Queen's Pawn Game": 'Closed games begin with 1.d4, building a durable central presence before deciding which flank to develop first.',
  'Sicilian Defense': 'The Sicilian answers 1.e4 with 1...c5, fighting for d4 from the flank and creating unbalanced counterplay.',
  'Scandinavian Defense': 'The Scandinavian challenges 1.e4 immediately with 1...d5, forcing an early central exchange and clear development plans.',
  'French Defense': 'The French builds a solid d5-e6 chain, accepting a constrained queenside bishop in exchange for central resilience.',
  'Caro-Kann Defense': 'The Caro-Kann supports ...d5 with ...c6, aiming for a sound structure and harmonious development before counterattacking.',
  'Ruy Lopez': 'The Ruy Lopez pressures the knight defending e5, combining long-term central influence with flexible piece play.',
  'Italian Game': 'The Italian develops the king’s bishop to c4, pointing at f7 while preparing rapid castling and central action.',
  'Four Knights Game': 'Both sides develop their knights early, leading to a balanced struggle over the central squares.',
  'Three Knights Opening': 'White develops a third minor piece toward the centre while leaving Black a broad choice of defensive setups.',
  'Vienna Game': 'The Vienna develops the queenside knight before committing the central pawns, keeping attacking and positional options open.',
  "Petrov's Defense": 'Petrov’s Defense mirrors White’s knight attack on e5, inviting immediate central simplification and symmetrical play.',
  'Philidor Defense': 'The Philidor supports e5 with ...d6, favouring a compact structure over immediate space.',
  'Pirc Defense': 'The Pirc allows White a broad centre, then attacks it with a fianchettoed king’s bishop and timely pawn breaks.',
  'Modern Defense': 'The Modern fianchettoes early and delays central occupation, aiming to undermine White’s expanded centre later.',
  'Alekhine Defense': 'Alekhine’s Defense provokes White’s pawns forward with ...Nf6, planning to attack their overextended centre.',
  'Nimzowitsch Defense': 'The Nimzowitsch develops the queen’s knight at once, accepting flexibility in exchange for less forced central play.',
  'Queen’s Gambit': 'The Queen’s Gambit offers c4 to deflect Black’s d-pawn and seize durable central control.',
  "Queen's Gambit": 'The Queen’s Gambit offers c4 to deflect Black’s d-pawn and seize durable central control.',
  'Queen’s Gambit Declined': 'Black supports d5 with ...e6, keeping a strong centre while accepting a temporarily restricted queenside bishop.',
  "Queen's Gambit Declined": 'Black supports d5 with ...e6, keeping a strong centre while accepting a temporarily restricted queenside bishop.',
  'Queen’s Gambit Accepted': 'Black takes on c4, giving up central occupation temporarily in return for freer piece development.',
  "Queen's Gambit Accepted": 'Black takes on c4, giving up central occupation temporarily in return for freer piece development.',
  'Slav Defense': 'The Slav reinforces d5 with ...c6, keeping the position solid without locking in the queenside bishop.',
  'Semi-Slav Defense': 'The Semi-Slav combines ...c6 and ...e6, creating a resilient centre rich in pawn-break possibilities.',
  'London System': 'The London uses a repeatable Bf4, Nf3 and e3 setup, prioritising harmonious development over early theoretical debate.',
  "King's Indian Defense": 'The King’s Indian fianchettoes and castles before challenging the centre, often producing dynamic pawn-chain battles.',
  'Grünfeld Defense': 'The Grünfeld lets White build a broad centre, then attacks it with ...d5 and pressure along the long diagonal.',
  'Nimzo-Indian Defense': 'The Nimzo-Indian pins the knight on c3, fighting for e4 while accepting possible doubled c-pawns.',
  "Queen's Indian Defense": 'The Queen’s Indian fianchettoes the queenside bishop to contest e4 and the long diagonal.',
  'Bogo-Indian Defense': 'The Bogo-Indian checks with ...Bb4+, provoking concessions before choosing a central setup.',
  'Dutch Defense': 'The Dutch plays ...f5 to control e4 and generate kingside chances, at the cost of some king shelter.',
  'English Opening': 'The English plays c4 to contest d5 from the flank, retaining flexible transpositions into many structures.',
  'Réti Opening': 'The Réti develops the king’s knight and fianchettoes, delaying central commitments while pressuring the centre from a distance.',
  'Zukertort Opening': 'The Zukertort begins with Nf3, keeping every central pawn break available while Black chooses a setup.',
  'Bird Opening': 'The Bird plays f4 to control e5 and prepare kingside development, with the From and Dutch patterns close by.',
  'Barnes Opening': 'The Barnes advances the f-pawn at once, an uncommon choice that leaves familiar opening structures behind.',
  'Benoni Defense': 'The Benoni accepts an asymmetrical d5-e6 centre, giving Black queenside play and a long-diagonal bishop in return for space.',
  'Benko Gambit': 'The Benko sacrifices a queenside pawn for lasting pressure on the a- and b-files and rapid development.',
  'Budapest Gambit': 'The Budapest sacrifices a central pawn for quick development and active piece play against White’s centre.',
  'Trompowsky Attack': 'The Trompowsky pins the knight on f6 with Bg5, sidestepping mainline theory and shaping the centre early.',
  'Catalan Opening': 'The Catalan combines a queenside fianchetto with central pressure, aiming for a stable space advantage and long-diagonal control.',
};

/** Short, licence-clean family copy; unknown families still get a useful, honest state. */
export function openingDescription(opening: Opening | null): string {
  if (!opening) return 'This position is outside the embedded opening book.';
  const family = openingFamily(opening);
  return DESCRIPTIONS[opening.name]
    ?? DESCRIPTIONS[family]
    ?? `This is a line in the ${family} family. Step through the named moves to see where your game leaves the book.`;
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
