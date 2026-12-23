import type { AppSource } from '../../data/appTypes';
import type { CoachNote, ReviewSettings } from '../../data/types';
import type { Route } from '../../logic/router';
import type { TrainCoach } from '../trainCoach';

export interface TrainSectionDeps {
  source: AppSource;
  /** The exercise the route asked Puzzles to open. */
  exercise?: { puzzleId: string; rating?: number };
  getSettings?(): ReviewSettings;
  go(route: Route): void;
  toast(message: string): void;
  /** Speak plain text through OpenPly's local neural/system TTS, when available. */
  speakText?(text: string): void;
  /** Speak a grounded openply-coach note through OpenPly's local neural/system TTS. */
  speakNote?(note: CoachNote): void;
  /** Ask Coach under the section. Show it only for an exercise whose solution is out. */
  coach?: TrainCoach;
  /** Cancel any in-progress TTS speech. */
  stopSpeech?(): void;
}

export type TrainSectionIcon = string | ((size?: number) => string);

export interface TrainSection {
  id: string;
  label: string;
  icon: TrainSectionIcon;
  mount(host: HTMLElement, deps: TrainSectionDeps): void | (() => void);
}

/** Ordered by registration. The hub renders only sections that have actually registered. */
export const trainSections: TrainSection[] = [];

export function registerTrainSection(section: TrainSection): void {
  if (!/^[a-z][a-z0-9-]*$/.test(section.id)) {
    throw new Error(`Invalid Train section id: ${section.id}`);
  }
  const existing = trainSections.findIndex((candidate) => candidate.id === section.id);
  if (existing >= 0) trainSections[existing] = section;
  else trainSections.push(section);
}
