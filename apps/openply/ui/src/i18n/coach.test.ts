import { afterEach, describe, expect, it } from 'vitest';
import type { CoachQuestion } from '../data/types';
import { coachQuestionText } from './coach';
import { setLanguage } from './locale';
import { en } from './messages';

const QUESTIONS: Record<CoachQuestion, true> = {
  why: true, look_for: true, plan: true, what_if: true, threat: true, best_reply: true, answered: true,
  next_time: true, seen_before: true, what_worked: true, alternatives: true, what_next: true,
  turning_point: true, went_well: true, work_on: true, replay: true, what_happened: true,
  where_else: true, clock: true, comeback: true, streak: true, opening: true,
};
const plies = [{ ply: 1, color: 'white' }, { ply: 2, color: 'black' }];
const bundle = (user_color: 'white' | 'black' | null) => ({ game: { user_color }, analysis: { plies } }) as Parameters<typeof coachQuestionText>[1];
const about = { san: 'Nf3', uci: 'g1f3', ply: 1 };

afterEach(() => setLanguage('en'));

describe('coach question wording', () => {
  it('has wording for every question in every language, for both sides', () => {
    for (const language of ['en', 'es', 'de'] as const) {
      setLanguage(language);
      for (const question of Object.keys(QUESTIONS) as CoachQuestion[]) {
        for (const ply of [1, 2, undefined]) {
          const text = coachQuestionText({ question, about }, bundle('white'), ply);
          expect(text, `${language} ${question}`).toMatch(/\?$|plan/i);
          expect(text).not.toMatch(/[{}]/);
        }
      }
    }
  });

  it('says "I" only about the move of the reader', () => {
    const ask = (user: 'white' | 'black' | null, ply?: number) => coachQuestionText({ question: 'what_if', about }, bundle(user), ply);
    expect(ask('white', 1)).toBe('What if I had played Nf3?');
    expect(ask('black', 1)).toBe('What if Nf3 had been played?');
    expect(ask(null, 1)).toBe('What if Nf3 had been played?');
    expect(ask('white')).toBe('What if I had played Nf3?');
    expect(coachQuestionText({ question: 'next_time' }, bundle('white'))).toBe('How do I see this next time?');
  });

  it('skips a question it cannot word', () => {
    expect(coachQuestionText({ question: 'from_the_future' as CoachQuestion }, bundle('white'), 1)).toBeNull();
    expect(coachQuestionText({ question: 'what_if' }, bundle('white'), 1)).toBeNull();
  });

  it('has no wording without a question', () => {
    for (const key of Object.keys(en)) {
      const id = /^coachVoice\.ask(?:Other)?\.(.+)$/.exec(key)?.[1];
      if (id) expect(QUESTIONS).toHaveProperty(id);
    }
  });
});
