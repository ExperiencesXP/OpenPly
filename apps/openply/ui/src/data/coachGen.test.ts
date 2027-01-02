import { describe, expect, it } from 'vitest';
import { playUci } from './chessutil';
import { FixtureSource } from './fixtureSource';
import { spansToText, withBookExplanations, buildCoachNotes, headlineWithClass } from './coachGen';
import { DEFAULT_SETTINGS, retryEligible, type ReviewBundle, type MoveClass, type Score } from './types';
import { spansToPlain } from '../ui/format';

const source = new FixtureSource();
const textAt = (bundle: ReviewBundle, ply: number): string => spansToText(bundle.coach[ply - 1]?.why ?? []);

describe('position-aware book coaching', () => {
  it('explains central pawn moves with their actual squares and opened piece lines', async () => {
    const b = await source.getBundle('game-1');
    const e4 = textAt(b, 1);
    const c5 = textAt(b, 2);

    expect(e4).toContain('e4');
    expect(e4).toContain('d5');
    expect(e4).toContain('f5');
    expect(e4).toContain('queen');
    expect(e4).toContain('f1-bishop');
    expect(c5).toContain('c5');
    expect(c5).toContain('b4');
    expect(c5).toContain('d4');
    expect(c5).toContain('d8');
    expect(c5).not.toBe(e4);
    expect(e4).not.toMatch(/well-known opening move|Still in theory/i);
    expect(c5).not.toMatch(/well-known opening move|Still in theory/i);
  });

  it('explains knight development by its new controls and castling effect', async () => {
    const b = await source.getBundle('game-3');
    const nf3 = textAt(b, 3);
    const nc6 = textAt(await source.getBundle('game-1'), 6);

    expect(nf3).toContain('knight');
    expect(nf3).toContain('g1');
    expect(nf3).toContain('f3');
    expect(nf3).toContain('d4');
    expect(nf3).toContain('e5');
    expect(nf3).toContain('castl');
    expect(nc6).toContain('b8');
    expect(nc6).toContain('c6');
    expect(nc6).toContain('d4');
    expect(nc6).toContain('e5');
    expect(nc6).not.toBe(nf3);
  });

  it('explains central exchanges from the captured piece and resulting structure', async () => {
    const b = await source.getBundle('game-3');
    const cxd4 = textAt(b, 6);
    const nxd4 = textAt(b, 7);

    expect(cxd4).toContain('c-pawn');
    expect(cxd4).toContain('d4');
    expect(cxd4).toContain('c-file');
    expect(cxd4).toContain('half-open');
    expect(cxd4).toContain('flank pawn');
    expect(nxd4).toContain('knight');
    expect(nxd4).toContain('pawn');
    expect(nxd4).toContain('d4');
    expect(nxd4).toContain('central');
  });

  it('marks the transition out of book and never falls back to empty book filler', async () => {
    for (const id of ['game-1', 'game-2', 'game-3']) {
      const b = await source.getBundle(id);
      const books = b.analysis.plies.filter((p) => p.class === 'book');
      for (const p of books) {
        const text = textAt(b, p.ply);
        expect(text.length).toBeGreaterThan(45);
        expect(text).not.toMatch(/well-known opening move|Still in theory|^This follows /i);
      }
      const last = books.at(-1);
      if (last) {
        expect(textAt(b, last.ply)).toContain('last book move');
        expect(textAt(b, last.ply)).toContain(b.game.opening?.name ?? '');
      }
    }
  });

  it('upgrades generic backend notes while preserving non-book coaching', async () => {
    const b = await source.getBundle('game-1');
    const generic: ReviewBundle = {
      ...b,
      coach: b.coach.map((note, index) => note.class === 'book' ? {
        ...note,
        headline: [{ kind: 'move', san: b.analysis.plies[index]!.san, uci: b.analysis.plies[index]!.uci }, { kind: 'text', text: ' is ' }],
        why: [{ kind: 'text', text: 'A well-known opening move.' }],
      } : note),
    };
    const enhanced = withBookExplanations(generic);

    expect(spansToText(enhanced.coach[0]!.why)).toContain('f1-bishop');
    expect(spansToText(enhanced.coach[0]!.headline)).toBe('e4 is {class}');
    const other = generic.coach.findIndex((note) => note.class !== 'book');
    expect(enhanced.coach[other]!.why).toBe(generic.coach[other]!.why);
    expect(enhanced.analysis).toBe(b.analysis);
    expect(enhanced.game).toBe(b.game);
  });
});

describe('class label in backend headlines', () => {
  it('appends the class token to every bare "X is " headline, not only book moves', async () => {
    const b = await source.getBundle('game-1');
    const bare: ReviewBundle = {
      ...b,
      coach: b.coach.map((note, index) => ({
        ...note,
        headline: [{ kind: 'move', san: b.analysis.plies[index]!.san, uci: b.analysis.plies[index]!.uci }, { kind: 'text', text: ' is ' }],
      })),
    };
    const enhanced = withBookExplanations(bare);
    enhanced.coach.forEach((note, index) => {
      const p = b.analysis.plies[index]!;
      const expected = retryEligible(p.class) ? `${p.san} is {a:class}` : `${p.san} is {class}`;
      expect(spansToText(note.headline)).toBe(expected);
      expect(spansToPlain(note.headline, note.class, DEFAULT_SETTINGS)).not.toMatch(/ is\s*$/);
    });
  });

  it('reads the label aloud for a non-book move', () => {
    const headline = headlineWithClass([{ kind: 'move', san: 'Nh6', uci: 'g8h6' }, { kind: 'text', text: ' is ' }], 'inaccuracy');
    expect(spansToPlain(headline, 'inaccuracy', DEFAULT_SETTINGS)).toBe('Nh6 is an inaccuracy');
    const good = headlineWithClass([{ kind: 'move', san: 'Nf3', uci: 'g1f3' }, { kind: 'text', text: ' is ' }], 'good');
    expect(spansToPlain(good, 'good', DEFAULT_SETTINGS)).toBe('Nf3 is good');
  });

  it('leaves headlines that already name the class alone', () => {
    const h = [{ kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' is {class}' }] as const;
    expect(headlineWithClass([...h], 'book')).toEqual([...h]);
  });
});

describe('material-loss coaching', () => {
  it('names the pawn the opponent takes even when classification loss is below 0.10', async () => {
    const b = await source.getBundle('game-1');
    const before = 'r1bqkb1r/ppp1pppp/2n2n2/8/2pP4/2N1PN2/PP3PPP/R1BQKB1R b KQkq - 0 5';
    const afterB5 = 'r1bqkb1r/p1p1pppp/2n2n2/1p6/2pP4/2N1PN2/PP3PPP/R1BQKB1R w KQkq - 0 6';
    const afterNxb5 = 'r1bqkb1r/p1p1pppp/2n2n2/1N6/2pP4/4PN2/PP3PPP/R1BQKB1R b KQkq - 0 6';
    const game = {
      ...b.game,
      initial_fen: before,
      moves: [
        { ...b.game.moves[0]!, ply: 1, san: 'b5', uci: 'b7b5', fen_after: afterB5 },
        { ...b.game.moves[1]!, ply: 2, san: 'Nxb5', uci: 'c3b5', fen_after: afterNxb5 },
      ],
    };
    const analysis = {
      ...b.analysis,
      plies: [
        {
          ...b.analysis.plies[0]!,
          ply: 1,
          color: 'b' as const,
          san: 'b5',
          uci: 'b7b5',
          class: 'inaccuracy' as const,
          ep_loss: 0.0989204452148259,
          best_uci: 'e7e5',
          best_pv: ['e7e5'],
        },
        {
          ...b.analysis.plies[1]!,
          ply: 2,
          color: 'w' as const,
          san: 'Nxb5',
          uci: 'c3b5',
          class: 'best' as const,
          best_uci: 'c3b5',
          best_pv: ['c3b5'],
        },
      ],
    };
    const positions = [
      { ...b.positions[0]!, fen_before: before, fen_after: afterB5, lines: [] },
      { ...b.positions[1]!, fen_before: afterB5, fen_after: afterNxb5, lines: [] },
    ];
    const notes = buildCoachNotes(game, analysis, positions);
    const text = spansToText(notes[0]!.why);
    expect(text).toContain('pawn on b5');
    expect(text).toContain('Nxb5');
  });
});

describe('only-move coaching', () => {
  it('describes a Best check evasion as a defence, not a Great highlight', async () => {
    const b = await source.getBundle('game-1');
    const fenBefore = 'k3r3/8/8/8/8/8/8/4K3 w - - 0 1';
    const fenAfter = 'k3r3/8/8/8/8/8/8/3K4 b - - 0 1';
    const game = {
      ...b.game,
      initial_fen: fenBefore,
      moves: [{ ...b.game.moves[0]!, san: 'Kd1', uci: 'e1d1', fen_after: fenAfter }],
    };
    const analysis = {
      ...b.analysis,
      plies: [{
        ...b.analysis.plies[0]!,
        san: 'Kd1',
        uci: 'e1d1',
        class: 'best' as const,
        best_uci: 'e1d1',
        best_pv: ['e1d1'],
      }],
    };
    const positions = [{ ...b.positions[0]!, fen_before: fenBefore, fen_after: fenAfter, lines: [] }];
    const notes = buildCoachNotes(game, analysis, positions);
    const text = spansToText(notes[0]!.why);
    expect(text).toContain('check');
    expect(text).not.toContain('Great');
  });

  it('keeps the generic Best note when a position cannot be rebuilt', async () => {
    const b = await source.getBundle('game-1');
    const game = {
      ...b.game,
      initial_fen: 'not-a-fen',
      moves: [{ ...b.game.moves[0]!, san: 'Kd1', uci: 'e1d1', fen_after: '' }],
    };
    const analysis = {
      ...b.analysis,
      plies: [{ ...b.analysis.plies[0]!, san: 'Kd1', uci: 'e1d1', class: 'best' as const }],
    };
    const positions = [{ ...b.positions[0]!, fen_before: 'not-a-fen', fen_after: '', lines: [] }];
    expect(() => buildCoachNotes(game, analysis, positions)).not.toThrow();
  });

  it('shares the best move for good moves but not for excellent moves', async () => {
    const b = await source.getBundle('game-1');
    const fenBefore = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
    const fenAfter = 'rnbqkbnr/pppppppp/8/8/8/4P3/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    const make = (cls: 'good' | 'excellent') => {
      const game = {
        ...b.game,
        initial_fen: fenBefore,
        moves: [{ ...b.game.moves[0]!, ply: 1, san: 'e3', uci: 'e2e3', fen_after: fenAfter }],
      };
      const analysis = {
        ...b.analysis,
        plies: [{ ...b.analysis.plies[0]!, ply: 1, san: 'e3', uci: 'e2e3', class: cls, best_uci: 'e2e4', best_pv: ['e2e4'] }],
      };
      const positions = [{ ...b.positions[0]!, fen_before: fenBefore, fen_after: fenAfter, lines: [] }];
      return buildCoachNotes(game, analysis, positions)[0]!;
    };
    expect(spansToText(make('good').better)).toContain('e4');
    expect(make('excellent').better).toHaveLength(0);
  });
});

describe('position-aware move ideas', () => {
  async function noteFor(fen: string, uci: string, cls: MoveClass = 'best', best = uci) {
    const b = await source.getBundle('game-1');
    const { chess, move } = playUci(fen, uci)!;
    const ply = { ...b.analysis.plies[0]!, color: move.color, san: move.san, uci, class: cls, best_uci: best };
    const position = { ...b.positions[0]!, fen_before: fen, fen_after: chess.fen(), lines: [] };
    return buildCoachNotes(b.game, { ...b.analysis, plies: [ply] }, [position])[0]!;
  }

  it.each([
    ['4k3/8/8/8/8/6P1/8/4KB2 w - - 0 1', 'f1g2', 'kingside', 'e4'],
    ['4k3/8/8/8/8/1P6/8/2B1K3 w - - 0 1', 'c1b2', 'queenside', 'd4'],
    ['4kb2/8/6p1/8/8/8/8/4K3 b - - 0 1', 'f8g7', 'kingside', 'e5'],
    ['2b1k3/8/1p6/8/8/8/8/4K3 b - - 0 1', 'c8b7', 'queenside', 'd5'],
  ])('names the fianchetto completed by %s %s', async (fen, uci, wing, centre) => {
    for (const cls of ['book', 'excellent'] as const) {
      const why = spansToText((await noteFor(fen, uci, cls)).why);
      expect(why).toContain(`completing the ${wing} fianchetto on the long diagonal`);
      expect(why).toContain(`Its line reaches ${centre}.`);
    }
  });

  it('distinguishes preparation, a blocked long diagonal and a bishop retreat', async () => {
    const setup = await noteFor('4k3/8/8/8/8/8/1P6/2B1K3 w - - 0 1', 'b2b3');
    expect(spansToText(setup.why)).toContain('possible queenside fianchetto');
    const blocked = await noteFor('4k3/8/8/8/8/5NP1/8/4KB2 w - - 0 1', 'f1g2');
    expect(spansToText(blocked.why)).toContain('knight on f3 currently blocks the diagonal');
    expect(spansToText(blocked.why)).not.toContain('e4');
    const retreat = await noteFor('4k3/8/8/8/8/5BP1/8/4K3 w - - 0 1', 'f3g2');
    expect(spansToText(retreat.why)).not.toContain('fianchetto');
  });

  it('names the attacker and targets of a checking fork and offers matching arrows', async () => {
    const note = await noteFor('r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1', 'd5c7');
    expect(spansToText(note.why)).toContain('knight on c7 forks the king on e8 and the rook on a8');
    expect(note.buttons.find(b => b.action === 'show_fork')?.arrows.map(a => a.to)).toEqual(['e8', 'a8']);
  });

  it('recognises a pawn fork of both rooks without check', async () => {
    const note = await noteFor('7k/8/2r1r3/8/3P4/8/5PPP/5RK1 w - - 0 1', 'd4d5');
    expect(spansToText(note.why)).toContain('pawn on d5 forks the rook on c6 and the rook on e6');
    expect(note.buttons.find(b => b.action === 'show_fork')?.arrows.map(a => a.to)).toEqual(['c6', 'e6']);
  });

  it('requires both a sound move grade and a fork that survives the reply', async () => {
    for (const note of [
      await noteFor('4k3/8/2n1b3/8/3P4/8/8/4K3 w - - 0 1', 'd4d5'),
      await noteFor('r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1', 'd5c7', 'mistake'),
    ]) {
      expect(spansToText(note.why)).not.toMatch(/fork/i);
      expect(note.buttons.some(b => b.action === 'show_fork')).toBe(false);
    }
  });

  it('describes a missed fork in the recommended move', async () => {
    const note = await noteFor('r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1', 'e1f1', 'mistake', 'd5c7');
    expect(spansToText(note.better)).toMatch(/Nc7\+ was better.*forks the king on e8 and the rook on a8/);
    expect(spansToText(note.why)).not.toMatch(/fork/i);
  });

  it('distinguishes absolute and relative pins and skips an existing pin', async () => {
    const absolute = await noteFor('4k3/8/2n5/8/8/8/4B3/4K3 w - - 0 1', 'e2b5', 'book');
    expect(spansToText(absolute.why)).toContain('knight on c6 in an absolute pin to the king on e8');
    const relative = await noteFor('3qk3/8/5n2/8/8/8/8/2B1K3 w - - 0 1', 'c1g5');
    expect(spansToText(relative.why)).toContain('knight on f6 in a relative pin to the queen on d8');
    const rookPin = await noteFor('3rk3/8/5n2/8/8/8/8/2B1K3 w - - 0 1', 'c1g5');
    expect(spansToText(rookPin.why)).toContain('knight on f6 in a relative pin to the rook on d8');
    const existing = await noteFor('4k3/8/2n5/8/B7/8/8/4K3 w - - 0 1', 'a4b5');
    expect(spansToText(existing.why)).not.toMatch(/pin/i);
    const pinnedBishop = await noteFor('4r2k/8/6q1/3B1n2/8/8/8/4K3 w - - 0 1', 'd5e4');
    expect(spansToText(pinnedBishop.why)).not.toMatch(/relative pin/i);
    const exchange = await noteFor('r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4', 'b5c6', 'book');
    expect(spansToText(exchange.why)).not.toMatch(/pin/i);
  });
});

describe('what a note says about the position', () => {
  const cp = (value: number): Score => ({ kind: 'cp', value });
  /** One graded move, with the best line and the best answer when the note needs them. */
  async function noteOn(fen: string, uci: string, cls: MoveClass, o: {
    ply?: number; best?: string; lines?: Score[]; after?: Score; reply?: string; userColor?: 'w' | 'b' | null;
  } = {}) {
    const b = await source.getBundle('game-1');
    const ply = o.ply ?? 1;
    const played = playUci(fen, uci)!;
    const plies = [{
      ...b.analysis.plies[0]!, ply, color: played.move.color, san: played.move.san, uci, class: cls, ep_loss: 0.2,
      best_uci: o.best ?? uci, best_pv: [o.best ?? uci], score_before: o.lines?.[0] ?? cp(0), score_after: o.after ?? cp(0),
    }];
    const positions = [{
      ...b.positions[0]!, fen_before: fen, fen_after: played.chess.fen(),
      lines: (o.lines ?? []).map((score, index) => ({ ...b.positions[0]!.lines[0]!, multipv: index + 1, score })),
    }];
    if (o.reply) {
      const answer = playUci(played.chess.fen(), o.reply)!;
      plies.push({ ...b.analysis.plies[1]!, ply: ply + 1, color: answer.move.color, san: answer.move.san, uci: o.reply, class: 'best', best_uci: o.reply, best_pv: [o.reply] });
      positions.push({ ...b.positions[1]!, fen_before: played.chess.fen(), fen_after: answer.chess.fen(), lines: [] });
    }
    const game = { ...b.game, initial_fen: fen, user_color: o.userColor ?? null };
    return buildCoachNotes(game, { ...b.analysis, plies }, positions)[0]!;
  }

  it('gives Black a plus when the sentence names Black as the one who is ahead', async () => {
    const fen = 'r3k3/6P1/8/8/8/8/8/6K1 b - - 0 1';
    const options = { best: 'e8f7', lines: [cp(500)], after: cp(0) };
    expect(spansToText((await noteOn(fen, 'a8a2', 'mistake', options)).better)).toContain("Black’s score would have been +5.0");
    expect(spansToText((await noteOn(fen, 'a8a2', 'mistake', { ...options, userColor: 'b' })).better)).toContain('your score would have been +5.0');
    for (const ply of [1, 2]) {
      const great = spansToText((await noteOn(fen, 'e8f7', 'great', { ply, lines: [cp(500), cp(-120)], after: cp(500) })).why);
      expect(great).toContain('leaves Black at \u22121.2');
      const brilliant = spansToText((await noteOn(fen, 'e8f7', 'brilliant', { ply, after: cp(500) })).why);
      expect(brilliant).toContain('+5.0');
    }
  });

  it('calls a recapture a trade, not a hanging queen', async () => {
    for (const ply of [1, 2, 3]) {
      const note = await noteOn('3qk3/7p/8/8/8/8/8/3QK3 w - - 0 1', 'd1d8', 'mistake', { ply, best: 'e1e2', reply: 'e8d8' });
      const why = spansToText(note.why);
      expect(why).toContain('This is a trade: Qxd8+ takes the queen, and Kxd8 recaptures, taking the queen.');
      expect(why).not.toMatch(/hang|wins it|winning/);
    }
  });

  it('claims balance for a check evasion only in a level position', async () => {
    for (const ply of [1, 3, 6]) {
      const fen = '4k3/8/8/8/8/8/5q2/4KQ2 w - - 0 1';
      expect(spansToText((await noteOn(fen, 'f1f2', 'best', { ply, after: cp(900) })).why)).not.toMatch(/balance|level|together/);
      expect(spansToText((await noteOn(fen, 'f1f2', 'best', { ply, after: cp(0) })).why)).toMatch(/balance|level|together/);
    }
  });

  it('says a pawn opens lines only when it leaves its home square', async () => {
    const advance = spansToText((await noteOn('rnbqkbnr/ppp2ppp/4p3/3p4/3PP3/8/PPP2PPP/RNBQKBNR w KQkq - 0 3', 'e4e5', 'book')).why);
    expect(advance).toContain('occupies the centre on e5');
    expect(advance).not.toContain('opens');
  });

  it('names the piece a quiet brilliant move leaves on offer', async () => {
    const fen = 'r4rk1/4qppp/p1p2b2/2Pp1b2/1P1P4/P1N1P3/3QB1PP/R4RK1 b - - 0 17';
    for (const ply of [1, 2]) {
      const why = spansToText((await noteOn(fen, 'f6g5', 'brilliant', { ply, after: cp(-1) })).why);
      expect(why).toContain('offers the bishop on f5');
      expect(why).not.toContain('nothing yet');
    }
  });
});

describe('coach addressing modes', () => {
  it('distinguishes you from your opponent and supports colors and usernames', async () => {
    const b = await source.getBundle('game-3');
    const game = {
      ...b.game,
      white: { ...b.game.white, name: 'Alice' },
      black: { ...b.game.black, name: 'Bob' },
      user_color: 'w' as const,
    };
    const youNotes = buildCoachNotes(game, b.analysis, b.positions, 'you');
    const colorNotes = buildCoachNotes(game, b.analysis, b.positions, 'colors');
    const nameNotes = buildCoachNotes(game, b.analysis, b.positions, 'names');

    // Ply 6 is Black's c-pawn capture cxd4 (book move): mentions who gets the half-open c-file.
    expect(spansToText(youNotes[5]!.why)).toContain('for your opponent.');
    expect(spansToText(youNotes[5]!.why)).not.toContain('for you.');
    expect(spansToText(colorNotes[5]!.why)).toContain('for Black.');
    expect(spansToText(nameNotes[5]!.why)).toContain('for Bob.');

    // When neither side is marked as you, 'you' mode falls back to White & Black.
    const neutralNotes = buildCoachNotes({ ...game, user_color: null }, b.analysis, b.positions, 'you');
    expect(spansToText(neutralNotes[5]!.why)).toContain('for Black.');
  });
});

