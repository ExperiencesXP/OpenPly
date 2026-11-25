import type { TrainSectionDeps } from '../registry';

export function mountPuzzles(host: HTMLElement, _deps: TrainSectionDeps): () => void {
  host.innerHTML = `<section class="puzzles-home" aria-labelledby="puzzlesTitle"><h2 id="puzzlesTitle">Puzzles</h2><p>Local-first tactical training, including positions from your own analysed games.</p></section>`;
  return () => {
    host.innerHTML = '';
  };
}
