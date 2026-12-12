import type { AppSource } from '../../data/appTypes';
import type { ReviewSettings } from '../../data/types';
import type { Route } from '../../logic/router';

export interface TrainSectionDeps {
  source: AppSource;
  getSettings?(): ReviewSettings;
  go(route: Route): void;
  toast(message: string): void;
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
