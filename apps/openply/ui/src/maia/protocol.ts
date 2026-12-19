import type { HumanMovePrediction } from '../data/appTypes';

export type MaiaFileSource =
  | { kind: 'url'; base: string }
  | { kind: 'cache'; cacheName: string };

export type MaiaWorkerRequest =
  | { id: number; type: 'load'; model: string; source: MaiaFileSource; gpu: boolean }
  | { id: number; type: 'predict'; model: string; source: MaiaFileSource; gpu: boolean; fen: string; eloSelf: number; eloOppo: number }
  | { id: number; type: 'unload' };

export type MaiaWorkerResponse =
  | { id: number; type: 'loaded'; backend: string; ms: number }
  | { id: number; type: 'prediction'; prediction: HumanMovePrediction; ms: number }
  | { id: number; type: 'unloaded' }
  | { id: number; type: 'error'; message: string };
