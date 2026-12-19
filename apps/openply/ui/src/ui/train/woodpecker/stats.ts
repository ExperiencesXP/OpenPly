import type { WoodpeckerCycle, WoodpeckerSet } from '../../../data/puzzleTypes';

export function clock(ms: number): string {
  const tenths = Math.floor(ms / 100);
  return `${Math.floor(tenths / 600)}:${String(Math.floor(tenths / 10) % 60).padStart(2, '0')}.${tenths % 10}`;
}

export function target(set: WoodpeckerSet): string {
  const cycle = set.cycles.at(-1)!.cycle;
  if (cycle === 1) return 'Set your baseline';
  return `Target · ${clock(set.cycles[0]!.elapsed_ms / 2 ** (cycle - 1))}`;
}

export function accuracy(cycle: WoodpeckerCycle): string {
  return cycle.completed ? `${Math.round(100 * cycle.solved / cycle.completed)}%` : '—';
}

/** Speed uses puzzles per minute so a longer bar means better for both measures. */
export function chart(set: WoodpeckerSet): string {
  const complete = set.cycles.filter((c) => c.completed === set.options.size);
  if (!complete.length) return '';
  const speed = (cycle: WoodpeckerCycle) => cycle.completed * 60000 / Math.max(1, cycle.elapsed_ms);
  const fastest = Math.max(...complete.map(speed));
  const bar = (width: number) => `<div class="practice-progress-track" aria-hidden="true"><i style="width:${width}%"></i></div>`;
  return `<section class="drill-chart"><h3>Cycle history</h3>
    <div><span>Cycle</span><span>Accuracy</span><span>Puzzles/min</span></div>
    ${complete.map((c) => `<div><span>${c.cycle} · ${clock(c.elapsed_ms)}</span>
      <span>${accuracy(c)}${bar(c.solved * 100 / c.completed)}</span>
      <span class="drill-speed">${speed(c).toFixed(1)}${bar(speed(c) * 100 / fastest)}</span></div>`).join('')}
  </section>`;
}
