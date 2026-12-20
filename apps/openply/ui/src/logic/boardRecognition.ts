import { editorToFen, FILES, parseEditorFen, type EditorRole } from './boardEditor';

export type Pixels = Pick<ImageData, 'width' | 'height' | 'data'>;
export interface Crop { x: number; y: number; size: number }
export const LABELS = '.PNBRQKpnbrqk';
export interface Guess { piece: string; alternative: string; uncertain: boolean }
export interface Recognition { squares: Guess[]; flipped: boolean; fallback: boolean }

interface Axis { start: number; step: number; strength: number }

// Look for seven equally spaced internal edges. The outer border may be invisible,
// or surrounded by clocks, coordinates, text, and other high-contrast UI.
function grids(edges: Float64Array, maxStep: number): Axis[] {
  const peaks = Array.from(edges.keys())
    .filter(i => edges[i] > 0 && edges[i] >= edges[i - 1] && edges[i] > edges[i + 1])
    .sort((a, b) => edges[b] - edges[a]).slice(0, 100);
  const candidates: Axis[] = [];
  for (const first of peaks) {
    for (const last of peaks) {
      const step = (last - first) / 6;
      if (step < 12 || step > maxStep + 0.25 || first < step - 2 || last + step > edges.length + 2) continue;
      let strength = 0;
      for (let i = 0; i < 7; i++) {
        const at = Math.round(first + step * i);
        strength += Math.max(edges[at - 1], edges[at], edges[at + 1]);
      }
      candidates.push({ start: first - step, step, strength });
    }
  }
  return candidates.sort((a, b) => b.strength - a.strength).slice(0, 72);
}

function grey(data: Uint8ClampedArray, offset: number): number {
  return (data[offset] + 2 * data[offset + 1] + data[offset + 2]) / 4;
}

// Keep the RGB sample at the median brightness. A median over both margins
// avoids most corner labels and piece bases without assuming a board palette.
function background(image: Pixels, x: number, y: number, step: number): number {
  const offsets: number[] = [];
  for (const dx of [0.07, 0.93]) {
    for (const dy of [0.16, 0.35, 0.55, 0.75, 0.9]) {
      offsets.push(4 * (Math.floor(y + dy * step) * image.width + Math.floor(x + dx * step)));
    }
  }
  return offsets.sort((a, b) => grey(image.data, a) - grey(image.data, b))[5];
}

// Different hues can have identical brightness. Compare both sets of 32
// squares in RGB, allowing outliers for last moves and analysis highlights.
function checkerMatches(data: Uint8ClampedArray, samples: number[]): number {
  const groups: number[][] = [[], []];
  samples.forEach((offset, i) => groups[(i + Math.floor(i / 8)) % 2].push(offset));
  const colours = groups.map(group => [0, 1, 2].map(channel =>
    group.map(offset => data[offset + channel]).sort((a, b) => a - b)[16]));
  const distance = (a: ArrayLike<number>, b: number[], offset = 0) =>
    Math.abs(a[offset] - b[0]) + Math.abs(a[offset + 1] - b[1]) + Math.abs(a[offset + 2] - b[2]);
  const contrast = distance(colours[0], colours[1]);
  if (contrast < 30) return 0;
  // A one-square shift can still match 56 tiles. Demand evidence on
  // all four borders, even if a clock or sidebar has a strong edge.
  const borders = [0, 0, 0, 0];
  let matches = 0;
  samples.forEach((offset, i) => {
    const row = Math.floor(i / 8), col = i % 8;
    if (distance(data, colours[(row + col) % 2], offset) >= contrast * 0.42) return;
    matches++;
    if (row === 0) borders[0]++;
    if (row === 7) borders[1]++;
    if (col === 0) borders[2]++;
    if (col === 7) borders[3]++;
  });
  return Math.min(...borders) >= 3 ? matches : 0;
}

export function detectBoard(image: Pixels): Crop | null {
  const { width, height, data } = image;
  if (Math.min(width, height) < 96 || data.length !== width * height * 4) return null;
  const vertical = new Float64Array(width);
  const horizontal = new Float64Array(height);
  // Cap strong edges so piece outlines and text cannot drown out the grid.
  const edge = (i: number, j: number) => Math.min(55,
    Math.abs(data[i] - data[j]) + Math.abs(data[i + 1] - data[j + 1]) + Math.abs(data[i + 2] - data[j + 2]));
  // JPEG chroma subsampling spreads colour boundaries across several pixels.
  // Retain the single-pixel peak to break ties on crisp PNGs.
  for (let y = 2; y < height - 1; y++) {
    for (let x = 2; x < width - 1; x++) {
      const i = 4 * (y * width + x);
      vertical[x] += edge(i, i - 4) + edge(i + 4, i - 8);
      horizontal[y] += edge(i, i - width * 4) + edge(i + width * 4, i - width * 8);
    }
  }
  const maxStep = Math.min(width, height) / 8;
  const cols = grids(vertical, maxStep);
  const rows = grids(horizontal, maxStep);
  let best: Crop | null = null;
  let score = 0;
  for (const col of cols) {
    for (const row of rows) {
      if (Math.abs(col.step - row.step) > 0.5) continue;
      const strength = Math.sqrt(col.strength * row.strength);
      // Rows are sorted by strength. Even 64 matches cannot beat this crop.
      if (64 * strength <= score) break;
      const size = Math.min(Math.round(4 * (col.step + row.step)), width, height);
      const x = Math.max(0, Math.min(width - size, Math.round(col.start)));
      const y = Math.max(0, Math.min(height - size, Math.round(row.start)));
      const samples: number[] = [];
      for (let r = 0; r < 8; r++) {
        for (let c = 0; c < 8; c++) {
          samples.push(background(image, x + c * size / 8, y + r * size / 8, size / 8));
        }
      }
      const matches = checkerMatches(data, samples);
      if (matches < 48) continue;
      const quality = matches * strength;
      if (quality > score) {
        best = { x, y, size };
        score = quality;
      }
    }
  }
  return best;
}

// Signed contrast against each square's own background suppresses board colours
// and last-move highlights. The classifier takes a single batch of 64 × 16 × 16.
export function tileFeatures(image: Pixels, crop: Crop): Float32Array {
  const step = crop.size / 8;
  const result = new Float32Array(64 * 256);
  for (let i = 0; i < 64; i++) {
    const x = crop.x + i % 8 * step;
    const y = crop.y + Math.floor(i / 8) * step;
    const bg = grey(image.data, background(image, x, y, step));
    let centreInk = 0;
    for (let dy = 0; dy < 48; dy++) {
      for (let dx = 0; dx < 48; dx++) {
        const px = Math.floor(x + (dx + 0.5) * step / 48);
        const py = Math.floor(y + (dy + 0.5) * step / 48);
        const offset = (py * image.width + px) * 4;
        const { data } = image;
        // Saturated engine arrows and badges should not look like black pieces.
        const r = data[offset], g = data[offset + 1], b = data[offset + 2];
        if (Math.max(r, g, b) - Math.min(r, g, b) > 65) continue;
        const diff = grey(data, offset) - bg;
        if (Math.abs(diff) < 12) continue;
        const scale = diff < 0 ? Math.max(80, bg) : Math.max(22, 255 - bg);
        if (dx >= 16 && dx < 32 && dy >= 10 && dy < 38) centreInk += Math.abs(diff) / scale;
        result[i * 256 + Math.floor(dy / 3) * 16 + Math.floor(dx / 3)] += diff / (9 * scale);
      }
    }
    // A coordinate label alone can resemble a small pawn. Every piece has
    // some contrast through the central third, even on a highlighted square.
    if (centreInk < 16) result.fill(0, i * 256, (i + 1) * 256);
  }
  return result;
}

export function decodeScores(scores: Float32Array): Guess[] {
  if (scores.length !== 64 * LABELS.length || !scores.every(Number.isFinite)) throw new Error('Invalid square scores');
  return Array.from({ length: 64 }, (_, i) => {
    const row = scores.subarray(i * LABELS.length, (i + 1) * LABELS.length);
    const [first, second] = Array.from(row.keys()).sort((a, b) => row[b] - row[a]);
    return { piece: LABELS[first], alternative: LABELS[second], uncertain: row[first] < 0.9 };
  });
}

// Orientation is only a hint. Turn and castling history cannot be read from pixels.
export function blackAtBottom(squares: Guess[]): boolean {
  return squares.reduce((sum, { piece }, i) => {
    if (piece === '.') return sum;
    return sum + (piece === piece.toUpperCase() ? 1 : -1) * (Math.floor(i / 8) - 3.5);
  }, 0) < 0;
}

export function squareKey(i: number, flipped: boolean): string {
  const index = flipped ? 63 - i : i;
  return FILES[index % 8] + (8 - Math.floor(index / 8));
}

export function recognisedFen({ squares, flipped }: Recognition): string {
  if (squares.length !== 64) throw new Error('Expected 64 squares');
  const state = parseEditorFen('8/8/8/8/8/8/8/8 w - - 0 1')!;
  squares.forEach(({ piece }, i) => {
    if (piece === '.') return;
    if (piece.length !== 1 || !LABELS.includes(piece)) throw new Error('Invalid piece');
    state.pieces.set(squareKey(i, flipped), {
      color: piece === piece.toUpperCase() ? 'w' : 'b', role: piece.toLowerCase() as EditorRole,
    });
  });
  return editorToFen(state);
}
