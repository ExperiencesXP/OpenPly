/** State shared by every Insights chart tooltip. Rendering and navigation stay in the view; this
 * reducer owns the hover/pin/dismiss rules so pointer, touch and keyboard cannot drift apart. */
export interface ChartInteractionState {
  /** Index into the chart's x-sorted points; null means the tooltip is hidden. */
  index: number | null;
  locked: boolean;
}

export type ChartInteractionEvent =
  | { type: 'hover'; index: number }
  | { type: 'click'; index: number }
  | { type: 'toggle-lock' }
  | { type: 'step'; key: 'ArrowLeft' | 'ArrowRight' | 'Home' | 'End'; shift: boolean }
  | { type: 'leave' }
  | { type: 'escape' }
  | { type: 'outside' };

export const initialChartInteraction: ChartInteractionState = { index: null, locked: false };

const valid = (index: number, count: number): boolean => Number.isInteger(index) && index >= 0 && index < count;

export function reduceChartInteraction(
  state: ChartInteractionState,
  event: ChartInteractionEvent,
  pointCount: number,
): ChartInteractionState {
  if (event.type === 'leave') return state.locked ? state : initialChartInteraction;
  if (event.type === 'escape' || event.type === 'outside') return initialChartInteraction;
  if (pointCount <= 0) return initialChartInteraction;

  if (event.type === 'hover') {
    if (state.locked || !valid(event.index, pointCount)) return state;
    return { index: event.index, locked: false };
  }
  if (event.type === 'click') {
    if (state.locked) return { index: state.index, locked: false };
    return valid(event.index, pointCount) ? { index: event.index, locked: true } : state;
  }
  if (event.type === 'toggle-lock') {
    if (state.index == null || !valid(state.index, pointCount)) return state;
    return { index: state.index, locked: !state.locked };
  }

  let index: number;
  if (event.key === 'Home') index = 0;
  else if (event.key === 'End') index = pointCount - 1;
  else {
    const step = (event.shift ? 10 : 1) * (event.key === 'ArrowLeft' ? -1 : 1);
    const from = state.index ?? (step > 0 ? -1 : pointCount);
    index = Math.max(0, Math.min(pointCount - 1, from + step));
  }
  return { index, locked: state.locked };
}
