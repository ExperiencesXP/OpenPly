import { afterEach, describe, expect, it } from 'vitest';
import { buildPreviewInsights, type PreviewFact } from '../data/previewInsights';
import type { Claim, InsightsReport } from '../data/insightsTypes';
import { COACH_PERSONAS, DEFAULT_SETTINGS } from '../data/types';
import { setLanguage } from '../i18n';
import { builtInOffers, chatHistory, emptyCoachChat, tellBuiltIn, type BuiltInReply, type CoachChatState } from './coachChat';
import { canTrain, insightsAbout, insightsCoachView, insightsReplies, insightsTalk } from './insightsCoach';
import { briefLabel, claimView, DEFAULT_INSIGHTS_FILTERS, formatEffect, formatImpact, formatInterval } from './insightsModel';
import { INSIGHTS_VIEWS, type InsightsViewName } from './router';

afterEach(() => setLanguage('en'));

const NOW = 1_750_000_000_000;
const DAY = 86_400_000;
const ALL = DEFAULT_INSIGHTS_FILTERS;
const NORMAL = { persona: 'classic', detail: 'normal' } as const;
const FULL = { persona: 'classic', detail: 'detailed' } as const;

function facts(n: number): PreviewFact[] {
  return Array.from({ length: n }, (_, i) => ({
    id: `chesscom:${i}`, t: NOW - i * DAY, color: i % 2 ? 'b' : 'w',
    outcome: i % 4 === 1 ? 'loss' : i % 3 === 0 ? 'loss' : 'win',
    opening: ['Italian Game', 'Scandinavian Defense: Main Line'][i % 2]!, eco: 'B01',
    speed: i % 3 ? 'blitz' : 'rapid', platform: 'chesscom', analysed: i % 5 !== 3,
    opponent: `opp${String.fromCharCode(97 + (i % 26))}`, opponentRating: 1500, rating: 1600 + n - i,
  }));
}
const report = (n: number, mode: Parameters<typeof buildPreviewInsights>[3] = ''): InsightsReport =>
  buildPreviewInsights(facts(n), {}, NOW, mode, n);

const claim = (over: Partial<Claim>): Claim => ({
  id: 'phases:accuracy:endgame', family: 'phases', kind: 'weakness', status: 'established', basis: 'tested',
  title: 'TITLE', body: 'BODY.', action: 'ADVICE.', n: 41, n_unit: 'games', needs_more: 0, unit: 'accuracy_points',
  effect: -9.4, ci_low: -13, ci_high: -5.8, baseline: null, value: null, p_value: 0.001, q_value: 0.01,
  impact: { score_per_game: 0.05, rating_points: 38 }, game_ids: ['chesscom:1', 'chesscom:2'], example_ids: ['chesscom:1', 'chesscom:2'],
  first_game_at: null, last_game_at: null, focus_rank: null, ...over,
});

/** A report with exactly these findings; the weaknesses are ranked in the order given. */
function withClaims(claims: Claim[], ranked = claims.filter((c) => c.impact)): InsightsReport {
  const r = report(60);
  ranked.forEach((c, i) => { c.focus_rank = i + 1; });
  return {
    ...r, claims,
    focus: ranked.map((c, i) => ({ rank: i + 1, claim_id: c.id, headline: c.title, reason: c.body, action: c.action, rating_points: c.impact?.rating_points ?? null, example_ids: c.example_ids })),
  };
}

const text = (r: BuiltInReply | undefined): string => (r?.answer ?? []).map((s) => (s.kind === 'text' ? s.text : '')).join('');
const find = (list: BuiltInReply[] | undefined, question: string) => list?.find((x) => x.question === question);

/** The conversation as the screen runs it: offers for the finding on the table, then the rest. */
function screen(r: InsightsReport, state: CoachChatState, view: InsightsViewName = 'overview', voice: Parameters<typeof insightsReplies>[2] = NORMAL) {
  const marked = insightsTalk(state, r, ALL);
  const shown = insightsCoachView(marked, r, view, ALL, DEFAULT_SETTINGS, voice, true);
  return { state: marked, shown, offers: builtInOffers(marked.messages, shown.builtIn!.replies, shown.about!.key) };
}
function pick(r: InsightsReport, state: CoachChatState, question: string, view: InsightsViewName = 'overview'): CoachChatState {
  const now = screen(r, state, view);
  const reply = now.offers.find((o) => o.question === question)
    ?? now.shown.builtIn!.replies.find((o) => o.question === question);
  expect(reply, question).toBeDefined();
  return tellBuiltIn(now.state, reply!, text(reply), 'best', now.shown.about!);
}

/** The answer to one question about the first finding of the view. */
const about = (r: InsightsReport, question: string, voice: Parameters<typeof insightsReplies>[2] = NORMAL, view: InsightsViewName = 'overview') => {
  const [first] = insightsReplies(r, view, voice);
  return find(insightsReplies(r, view, voice, first!.subject), question);
};

const numbers = (s: string): string[] => s.replace(/\u2212/g, '-').match(/\d+(?:[.,]\d+)*/g) ?? [];

describe('every number comes from the report', () => {
  // What the coach's own wording says without looking it up: the size of the accuracy windows, the
  // 95% interval and the age at which a finding counts as old. All three are fixed in the report's code.
  const FIXED = ['20', '95', '90'];
  for (const mode of ['', 'few', 'unanalysed'] as const) {
    for (const n of [0, 3, 9, 24, 60, 200]) {
      it(`${n} games ${mode}`, () => {
        const r = report(n, mode);
        for (const persona of COACH_PERSONAS) for (const detail of ['brief', 'normal', 'detailed'] as const) for (const view of INSIGHTS_VIEWS) {
          for (const subject of [undefined, ...r.claims.map((c) => c.id)]) {
            for (const reply of insightsReplies(r, view, { persona, detail }, subject)) {
              const used = r.claims.filter((c) => reply.basis!.includes(JSON.stringify(c.id)));
              const known = new Set([
                ...FIXED, String(r.games_analysed), String(Math.max(0, r.min_established_n - r.games_analysed)),
                ...(['recent_accuracy', 'previous_accuracy'] as const).map((k) => r.summary[k]?.toFixed(1) ?? ''),
                ...used.flatMap((c) => [
                  c.title, c.body, c.action, String(c.n), String(c.needs_more), String(c.game_ids.length),
                  formatEffect(c), formatInterval(c) ?? '', formatImpact(c.impact?.rating_points) ?? '',
                ].flatMap(numbers)),
              ]);
              for (const number of numbers(text(reply))) expect(known, `${reply.question}: ${text(reply)}`).toContain(number);
              expect(text(reply)).not.toMatch(/undefined|null|NaN|\{|\}| {2}/);
            }
          }
        }
      });
    }
  }
});

describe('what the coach claims about a finding', () => {
  it('names the top priority of the report first', () => {
    for (const n of [24, 60, 200]) {
      const r = report(n);
      const first = insightsReplies(r, 'overview', FULL)[0]!;
      const top = r.claims.find((c) => c.id === r.focus[0]!.claim_id)!;
      expect(first.question).toBe('first');
      expect(text(first)).toContain(top.title);
      expect(text(first)).toContain(top.body);
      expect(text(first)).toContain(formatImpact(top.impact!.rating_points)!);
    }
  });

  it('calls a weak finding weak, whatever the length and wherever it is quoted', () => {
    const weak = claim({ status: 'emerging', n: 9, needs_more: 11 });
    const r = withClaims([weak]);
    for (const persona of COACH_PERSONAS) for (const detail of ['brief', 'normal', 'detailed'] as const) {
      const voice = { persona, detail };
      expect(text(insightsReplies(r, 'overview', voice)[0])).toContain('only an early sign');
      expect(text(about(r, 'why', voice))).toContain('only an early sign');
      expect(text(about(r, 'train', voice))).toContain('only an early sign');
      expect(text(about(r, 'sure', voice))).toContain('Not sure yet. Data behind it: 9 games.');
      expect(text(about(r, 'sure', voice))).toContain('11 games');
    }
    const firm = withClaims([claim({})]);
    expect(text(insightsReplies(firm, 'overview', FULL)[0])).not.toContain('early sign');
    expect(text(about(firm, 'sure', FULL))).toMatch(/^Fairly sure\. Data behind it: 41 games\..*check against chance/);
  });

  it('asks for more games when there are moves enough but from too few games', () => {
    const r = withClaims([claim({ status: 'emerging', n: 240, n_unit: 'moves', needs_more: 8 })]);
    expect(text(about(r, 'sure', NORMAL))).toContain('Data behind it: 240 moves.');
    expect(text(about(r, 'sure', NORMAL))).toMatch(/established: 8 games\.$/);
  });

  it('does not call a counted value a tested one', () => {
    const r = withClaims([claim({ basis: 'descriptive', unit: 'share', effect: 0.42, ci_low: 0.36, ci_high: 0.48, q_value: null })]);
    const sure = text(about(r, 'sure', FULL));
    expect(sure).toContain('has not tested');
    expect(sure).not.toContain('chance');
    expect(sure).toContain('42%');
  });

  it('explains the ranking by what really decided it', () => {
    const early = claim({ id: 'time:x', family: 'time', title: 'EARLY', status: 'emerging', impact: { score_per_game: 0.1, rating_points: 90 } });
    const second = claim({ id: 'errors:x', family: 'errors', title: 'SECOND', impact: { score_per_game: 0.02, rating_points: 12 } });
    const r = withClaims([claim({}), second, early]);
    const why = (id: string) => text(find(insightsReplies(r, 'overview', NORMAL, id), 'why'));
    expect(why('phases:accuracy:endgame')).toContain('“SECOND” comes after it, with an estimate of about +12 rating');
    expect(why('errors:x')).toContain('“TITLE” comes before it, with an estimate of about +40 rating');
    // Its own estimate is larger, so only the status explains the place.
    expect(why('time:x')).toContain('“SECOND” comes before it, because that one is already established');
  });

  it('never says a weakness is improving unless the report resolved it', () => {
    const open = withClaims([claim({})]);
    expect(text(about(open, 'better', NORMAL))).toMatch(/^Not as far as the report can see/);
    const counted = withClaims([claim({ basis: 'descriptive' })]);
    expect(text(about(counted, 'better', NORMAL))).toMatch(/can’t say/);
    const closed = withClaims([claim({ status: 'resolved', impact: null, action: '' })]);
    expect(text(insightsReplies(closed, 'tactics', NORMAL)[0])).toContain('the gap has closed');
    expect(text(about(closed, 'better', NORMAL, 'tactics'))).toMatch(/^Yes\./);
    expect(about(closed, 'train', NORMAL, 'tactics')).toBeUndefined();
  });

  it('compares accuracy without overstating it', () => {
    const say = (recent: number | null, previous: number | null, claims: Claim[] = []) => {
      const r = withClaims(claims);
      r.summary = { ...r.summary, recent_accuracy: recent, previous_accuracy: previous };
      return text(find(insightsReplies(r, 'overview', NORMAL), 'progress'));
    };
    expect(say(80, 74.95)).toMatch(/higher lately: 80\.0% .* against 75\.0%.*can be chance/);
    expect(say(74, 80)).toMatch(/lower lately/);
    expect(say(80.4, 80)).toMatch(/about the same/);
    expect(say(80, null)).toBe('');
    const trend = claim({ id: 'trends:accuracy:blitz', family: 'trends', kind: 'strength', body: 'Up 6.2.', impact: null });
    expect(say(80, 74, [trend])).toContain('Up 6.2.');
    expect(say(80, 74, [trend])).not.toContain('can be chance');
    expect(say(80, 74, [{ ...trend, status: 'stale' }])).not.toContain('Up 6.2.');
  });

  it('offers training only where a session can be built', () => {
    expect(canTrain(claim({}))).toBe(true);
    expect(canTrain(claim({ kind: 'strength' }))).toBe(false);
    expect(canTrain(claim({ status: 'stale' }))).toBe(false);
    expect(canTrain(claim({ id: 'errors:cause:from_the_future', family: 'errors' }))).toBe(false);
    expect(canTrain(claim({ id: 'errors:cause:hung_piece', family: 'errors' }))).toBe(true);
    expect(canTrain(claim({ id: 'trends:blunders:recent', family: 'trends' }))).toBe(false);
  });

  it('keeps to the findings of the open view', () => {
    const r = report(200);
    for (const view of INSIGHTS_VIEWS) {
      if (view === 'overview') continue;
      for (const reply of insightsReplies(r, view, NORMAL)) {
        if (reply.subject) expect(claimView(r.claims.find((c) => c.id === reply.subject)!)).toBe(view);
      }
    }
  });

  it('says nothing where there is nothing to say', () => {
    for (const view of INSIGHTS_VIEWS) expect(insightsReplies(report(0), view, NORMAL)).toEqual([]);
    const bare = { ...withClaims([]), games_analysed: 7 };
    bare.summary = { ...bare.summary, recent_accuracy: 70, previous_accuracy: null };
    const only = insightsReplies(bare, 'overview', NORMAL);
    expect(only.map((x) => x.question)).toEqual(['first']);
    expect(text(only[0])).toBe('The report ranks no weakness in these 7 analysed games. A finding needs at least 20 games before it counts as established, so analyse 13 more.');
    expect(insightsReplies(bare, 'openings', NORMAL)).toEqual([]);
  });
});

describe('the conversation', () => {
  it('leads from a finding to an example game and to training', () => {
    const r = report(60);
    const top = r.claims.find((c) => c.id === r.focus[0]!.claim_id)!;
    let chat = pick(r, emptyCoachChat(), 'first');
    expect(screen(r, chat).offers.map((o) => o.question)).toEqual(['why', 'games', 'after']);
    chat = pick(r, chat, 'games');
    expect(screen(r, chat).shown.actions).toEqual(top.example_ids.slice(0, 3).map((id) => ({ kind: 'game', gameId: id, label: briefLabel(r.games[id], id) })));
    for (const id of top.example_ids.slice(0, 3)) expect(chat.messages.at(-1)!.text).toContain(briefLabel(r.games[id], id));
    chat = pick(r, chat, 'train');
    expect(chat.messages.at(-1)!.text).toContain(top.action);
    expect(screen(r, chat).shown.actions).toEqual([{ kind: 'train-claim', claimId: top.id }]);
  });

  it('moves on through the list, and the questions follow the finding on the table', () => {
    const r = report(60);
    let chat = pick(r, emptyCoachChat(), 'first');
    chat = pick(r, chat, 'after');
    const second = r.claims.find((c) => c.id === r.focus[1]!.claim_id)!;
    expect(chat.messages.at(-1)!.text).toContain(second.title);
    chat = pick(r, chat, 'games');
    expect(chat.messages.at(-1)!.builtIn!.reply.subject).toBe(second.id);
    chat = pick(r, chat, 'after');
    expect(chat.messages.at(-1)!.builtIn!.reply.subject).toBe(r.focus[2]!.claim_id);
    expect(screen(r, chat).shown.builtIn!.replies.some((x) => x.question === 'after')).toBe(false);
  });

  it('keeps an answer the report no longer supports, marked, and asks again', () => {
    const r = report(60);
    const chat = pick(r, pick(r, emptyCoachChat(), 'first'), 'sure');
    // The same report computed again changes nothing.
    expect(insightsTalk(chat, { ...report(60), generated_at: NOW + 5 }, ALL)).toBe(chat);
    const top = r.focus[0]!.claim_id;
    const later = { ...r, claims: r.claims.map((c) => (c.id === top ? { ...c, status: 'emerging' as const, n: 12, needs_more: 8 } : c)) };
    const now = screen(later, chat);
    expect(now.state.messages.map((m) => !!m.stale)).toEqual([true, true, true, true]);
    expect(now.shown.actions).toEqual([]);
    expect(chatHistory(now.state)).toEqual([]);
    expect(pick(later, now.state, 'sure').messages.at(-1)!.text).toContain('Data behind it: 12 games.');
    // Back to what it was: the answer stands again.
    expect(insightsTalk(now.state, r, ALL).messages.some((m) => m.stale)).toBe(false);
  });

  it('names the filters an answer was about, and leaves it alone when they change', () => {
    const r = report(60);
    const chat = pick(r, emptyCoachChat(), 'first');
    const blitz = { ...ALL, speed: 'blitz' as const, colour: 'w' as const };
    expect(insightsAbout('overview', blitz).label).toBe('the report (Blitz, White)');
    const filtered = buildPreviewInsights(facts(60), { speed: 'blitz', color: 'w' }, NOW, '', 60);
    expect(insightsTalk(chat, filtered, blitz)).toBe(chat);
    expect(insightsCoachView(chat, filtered, 'overview', blitz, DEFAULT_SETTINGS, NORMAL, true).builtIn!.replies[0]!.question).toBe('first');
  });

  it('stays out of Ask Coach where the two are kept apart', () => {
    const apart = { ...DEFAULT_SETTINGS, coach_ai_separate: true, coach_ai_provider: 'ollama' as const };
    expect(insightsCoachView(emptyCoachChat(), report(60), 'overview', ALL, apart, NORMAL, true).builtIn).toBeUndefined();
  });

  it.each(['de', 'es'] as const)('quotes no English finding in %s', (language) => {
    setLanguage(language);
    let quoted = 0;
    for (const n of [24, 60, 200]) for (const mode of ['', 'few'] as const) {
      const r = report(n, mode);
      const english = r.claims.flatMap((c) => [c.title, c.body, c.action]).filter(Boolean);
      for (const persona of COACH_PERSONAS) for (const view of INSIGHTS_VIEWS) for (const subject of [undefined, ...r.claims.map((c) => c.id)]) {
        for (const reply of insightsReplies(r, view, { persona, detail: 'detailed' }, subject)) {
          const said = text(reply);
          if (reply.subject) quoted += 1;
          for (const sentence of english) expect(said).not.toContain(sentence);
          expect(said, reply.question).not.toMatch(/\b(?:the|your?|and|against|with|games|moves|losses|blunders|points|pts|acc|rating)\b/i);
        }
      }
    }
    expect(quoted).toBeGreaterThan(0);
  });

  it('does not call an answer out of date because the language changed', () => {
    for (const over of [{}, { unit: 'share', basis: 'descriptive', effect: 0.42, ci_low: 0.36, ci_high: 0.48 }] as Partial<Claim>[]) {
      const r = withClaims([claim(over), claim({ id: 'errors:x', family: 'errors' })]);
      for (const from of ['en', 'de', 'es'] as const) for (const to of ['en', 'de', 'es'] as const) {
        setLanguage(from);
        let chat = pick(r, emptyCoachChat(), 'first');
        for (const question of ['sure', 'why', 'games', 'train']) chat = pick(r, chat, question);
        setLanguage(to);
        expect(insightsTalk(chat, r, ALL), `${from} to ${to}`).toBe(chat);
      }
    }
  });

  it('still notices when a shown figure changes', () => {
    const r = withClaims([claim({})]);
    const chat = pick(r, emptyCoachChat(), 'first');
    for (const over of [{ effect: -9.6 }, { ci_low: -14 }, { impact: { score_per_game: 0.05, rating_points: 60 } }]) {
      const later = { ...r, claims: [{ ...r.claims[0]!, ...over }] };
      expect(insightsTalk(chat, later, ALL).messages.every((m) => m.stale), JSON.stringify(over)).toBe(true);
    }
  });

  it('speaks the language of the interface', () => {
    const r = withClaims([claim({})]);
    setLanguage('de');
    expect(insightsReplies(r, 'overview', NORMAL)[0]!.ask).toBe('Woran sollte ich zuerst arbeiten?');
    expect(text(about(r, 'sure'))).toContain('41 Partien');
    setLanguage('es');
    expect(text(about(r, 'sure'))).toContain('41 partidas');
  });
});
