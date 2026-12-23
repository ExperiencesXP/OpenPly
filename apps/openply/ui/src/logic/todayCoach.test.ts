import { afterEach, describe, expect, it } from 'vitest';
import { COACH_PERSONAS, DEFAULT_SETTINGS, type CoachDetail, type CoachPersona } from '../data/types';
import { languages, setLanguage, type MessageKey } from '../i18n';
import { catalogs, en } from '../i18n/messages';
import { SessionReactions, sessionClosing, sessionOpening, trainingVoice, type SessionFacts, type SessionResult, type TrainingEvent } from './puzzleCoach';

const nothing: SessionFacts = { attempts: 0, due: 0, mistakes: 0, lesson: false, endgame: false, waiting: false, focus: false };
const busy: SessionFacts = { ...nothing, attempts: 9, due: 2, mistakes: 1, opponent: 'Rival', weak: 'fork', lesson: true, waiting: true };
const session: SessionResult = {
  exercises: 4, attempted: 4, answered: 4, right: 2, kept: 1, returns: [Date.UTC(2026, 0, 20, 12), Date.UTC(2026, 0, 10, 12)],
  improved: { theme: 'fork', before: 40, after: 60 },
};
const voice = (persona: CoachPersona, detail: CoachDetail = 'normal') => ({ persona, detail });
const name = (theme: string) => theme.toUpperCase();
const react = (events: TrainingEvent[], detail: CoachDetail = 'normal') => {
  const reactions = new SessionReactions();
  return events.map((event) => reactions.next(event, voice('classic', detail), 'Fork', Date.UTC(2026, 0, 10, 12)));
};

afterEach(() => setLanguage('auto'));

describe('the coach in Today', () => {
  it('greets a new player, and explains a returning one\'s session by what each personality notices', () => {
    expect(sessionOpening(nothing, voice('classic'), name)).toBe(en['todayCoach.open.classic.new']);
    expect(sessionOpening({ ...nothing, attempts: 3 }, voice('classic'), name)).toBe(en['todayCoach.open.classic.steady']);
    expect(sessionOpening(busy, voice('classic'), name)).toContain('2 positions due');
    expect(sessionOpening(busy, voice('mentor'), name)).toContain('1 moment from your own games');
    expect(sessionOpening(busy, voice('mentor'), name)).toContain('against Rival');
    expect(sessionOpening(busy, voice('tactician'), name)).toContain('“FORK” got away');
    expect(sessionOpening({ ...busy, focus: true }, voice('classic'), name)).toContain(en['todayCoach.open.classic.focus']);
  });

  it('says as much as the reader asked for', () => {
    const lengths = (['brief', 'normal', 'detailed'] as const).map((detail) => [
      sessionOpening(busy, voice('classic', detail), name).length,
      sessionClosing(session, voice('classic', detail), name).length,
    ]);
    for (const i of [0, 1]) {
      expect(lengths[0]![i]!).toBeLessThan(lengths[1]![i]!);
      expect(lengths[1]![i]!).toBeLessThan(lengths[2]![i]!);
    }
    expect(react(['solved'], 'brief')).toEqual(['']);
    expect(react(['missed'], 'brief')[0]).not.toBe('');
  });

  it('notices streaks and comebacks, and varies its praise', () => {
    const lines = react(['solved', 'solved', 'solved', 'missed', 'retried', 'solved']);
    expect(lines[0]).not.toBe(lines[1]);
    expect(lines[2]).toContain('3 in a row');
    expect(lines[4]).toBe(en['todayCoach.react.classic.retried']);
    expect(lines[5]).toBe(en['todayCoach.react.classic.recovered']);
  });

  it('names the idea only once the solution is out', () => {
    const [missed, shown] = react(['missed', 'shown'], 'detailed');
    expect(missed).not.toContain('Fork');
    expect(shown).toContain('Fork');
  });

  it('closes with what improved and what comes back, earliest first', () => {
    const text = sessionClosing(session, voice('classic'), name);
    expect(text).toContain('“FORK” went from 40% to 60%.');
    expect(text).toMatch(/2 positions come back, the first on .*10/);
  });

  it('matches the ending to the session', () => {
    const ending = (change: Partial<SessionResult>) =>
      sessionClosing({ ...session, kept: 0, returns: [], improved: undefined, ...change }, voice('classic'), name);
    expect(ending({ right: 4 })).toBe(en['todayCoach.close.classic.all']);
    expect(ending({ attempted: 2, answered: 2, right: 2 })).toBe(en['todayCoach.close.classic.mixed']);
    expect(ending({ right: 0 })).toBe(en['todayCoach.close.classic.tough']);
    expect(ending({ attempted: 0, answered: 0, right: 0 })).toBe(en['todayCoach.close.classic.light']);
    expect(ending({ attempted: 1, answered: 0, right: 0 })).toBe(en['todayCoach.close.classic.mixed']);
  });

  it('falls back to the default voice for a personality this build lacks', () => {
    expect(trainingVoice({ ...DEFAULT_SETTINGS, coach_persona: 'pirate' as CoachPersona })).toEqual(voice('classic'));
    expect(trainingVoice()).toEqual(voice('classic'));
  });

  it('leaves no placeholder open, under every personality and length, in every language', () => {
    for (const language of Object.keys(languages) as (keyof typeof languages)[]) {
      setLanguage(language);
      for (const persona of COACH_PERSONAS) for (const detail of ['brief', 'normal', 'detailed'] as const) {
        const v = voice(persona, detail);
        const lines = [nothing, busy, { ...busy, due: 0, endgame: true }, { ...busy, due: 0, mistakes: 0 }, { ...busy, focus: true }]
          .map((facts) => sessionOpening(facts, v, name));
        const reactions = new SessionReactions();
        for (const event of ['solved', 'solved', 'solved', 'missed', 'missed', 'shown', 'retried', 'solved', 'played'] as const) {
          lines.push(reactions.next(event, v, 'X', 1));
        }
        lines.push(sessionClosing(session, v, name));
        for (const line of lines) expect(line, `${language} ${persona} ${detail}`).not.toMatch(/[{}]|undefined|todayCoach/);
      }
    }
  });

  it('never scolds or counts days away', () => {
    const scolding = /\b(wrong|bad|careless|lazy|should have|days? (off|away|missed)|finally)\b/i;
    for (const key of Object.keys(en) as MessageKey[]) {
      if (key.startsWith('todayCoach.')) expect(JSON.stringify(catalogs.en[key]), key).not.toMatch(scolding);
    }
  });
});
