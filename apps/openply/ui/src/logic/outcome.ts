import type { Color } from '../data/types';

export type Outcome = 'win' | 'draw' | 'loss' | 'unfinished';

/** The result from `color`'s point of view. */
export function outcome(result: string, color: Color): Outcome {
  if (result === '1/2-1/2') return 'draw';
  if (result !== '1-0' && result !== '0-1') return 'unfinished';
  return (result === '1-0') === (color === 'w') ? 'win' : 'loss';
}
