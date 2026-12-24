import { afterEach, expect, it } from 'vitest';
import { CURATED_CLOCK_DRILLS } from '../logic/clockTrainer';
import { CURATED_CALCULATION_DRILLS } from '../logic/calculationDrills';
import { coachHint } from '../logic/puzzleCoach';
import { themeLabel } from '../ui/train/puzzles/solvePanel';
import '../ui/train';
import { trainSections } from '../ui/train/registry';
import { setLanguage, tKnown, tn } from './index';

afterEach(() => setLanguage('auto'));

it('translates registered tabs and existing drills without recreating them', () => {
  const puzzleTab = trainSections.find(tab => tab.id === 'puzzles');
  const clock = CURATED_CLOCK_DRILLS[0]!;
  const calculation = CURATED_CALCULATION_DRILLS[0]!;
  setLanguage('de');
  expect(puzzleTab?.label).toBe('Aufgaben');
  expect(calculation.title).toBe('Ablenkung auf der Grundreihe');
  expect(themeLabel('pin')).toBe('Fesselung');
  expect(tn('training.today.start', 1)).toContain('1 Übung');
  setLanguage('es');
  expect(puzzleTab?.label).toBe('Problemas');
  expect(clock.title).toBe('Sobrevive con 14 segundos');
  expect(themeLabel('fork')).toBe('Ataque doble');
  expect(tn('training.today.start', 2)).toContain('2 ejercicios');
  expect(coachHint('4k3/8/8/8/8/8/4P3/4K3 w - - 0 1', 'e2e4', 'piece')).toContain('peón');
});

it('guards Train templates against hard-coded labels', () => {
  const views = import.meta.glob<string>(['../ui/train/**/*.ts', '!../ui/train/**/*.test.ts'],
    { query: '?raw', import: 'default', eager: true });
  expect(Object.keys(views).length).toBeGreaterThan(15);
  for (const [file, source] of Object.entries(views)) {
    const labels = source.match(/>[A-Z][A-Za-z ,!?.…-]+<|(?:aria-label|title|placeholder)="[A-Z][A-Za-z ,!?.…-]+"/g) ?? [];
    expect(labels.filter(label => !['>PGN<', '>FEN<'].includes(label)), file).toEqual([]);
  }
});

it('has every endgame lesson of openply-practice in every language', () => {
  const [rust] = Object.values(import.meta.glob<string>('../../../../../crates/openply-practice/src/lessons.rs',
    { query: '?raw', import: 'default', eager: true }));
  const lessons = [...rust!.matchAll(/lesson!\(\s*"([^"]+)",\s*"([^"]+)",\s*"([^"]+)",\s*"[^"]+",\s*Goal::[^,]+,\s*"([^"]+)",\s*"([^"]+)"/g)];
  expect(lessons.length).toBeGreaterThan(15);
  for (const [, id, category, title, lesson, success] of lessons) {
    const plain = (text: string | null) => text?.replaceAll('’', "'");
    setLanguage('en');
    expect(plain(tKnown(`training.lesson.${id}.title`)), id).toBe(title);
    expect(plain(tKnown(`training.lesson.${id}.lesson`)), id).toBe(lesson);
    expect(plain(tKnown(`training.lesson.${id}.success`)), id).toBe(success);
    expect(tKnown(`training.lessonCategory.${category}`), category).toBeTruthy();
    setLanguage('de');
    expect(tKnown(`training.lesson.${id}.title`), id).not.toBe(title);
  }
});

it('names themes the same way in Puzzles and Today, and spaces out unknown ones', () => {
  setLanguage('de');
  expect(themeLabel('smotheredMate')).toBe('Ersticktes Matt');
  setLanguage('en');
  expect(themeLabel('crushing')).toBe('Crushing');
  expect(themeLabel('someNewTheme')).toBe('Some new theme');
});
