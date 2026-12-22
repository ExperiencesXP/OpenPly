import { afterEach, expect, it } from 'vitest';
import { CURATED_CLOCK_DRILLS } from '../logic/clockTrainer';
import { CURATED_CALCULATION_DRILLS } from '../logic/calculationDrills';
import { coachHint } from '../logic/puzzleCoach';
import { themeLabel } from '../ui/train/puzzles/solvePanel';
import '../ui/train';
import { trainSections } from '../ui/train/registry';
import { setLanguage, tn } from './index';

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
