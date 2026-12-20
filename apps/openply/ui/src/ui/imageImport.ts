import { blackAtBottom, detectBoard, LABELS, tileFeatures, type Guess, type Recognition } from '../logic/boardRecognition';
import { classify } from '../logic/boardModel';
import { PIECES } from './shareImage';

export function isBoardImage(file: File): boolean {
  return /^image\/(png|jpeg)$/i.test(file.type) || (!file.type && /\.(png|jpe?g)$/i.test(file.name));
}

export function pickBoardImage(onPick: (file: File) => void): void {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = 'image/png,image/jpeg';
  input.onchange = () => {
    if (input.files?.[0]) onPick(input.files[0]);
  };
  input.click();
}

// Plain text pastes (including FEN and PGN) keep their normal behaviour.
export function bindImagePaste(host: HTMLElement, receive: (file: File) => void): void {
  document.addEventListener('paste', e => {
    if (host.hidden || e.defaultPrevented || !host.isConnected) return;
    const file = Array.from(e.clipboardData?.files ?? []).find(isBoardImage);
    if (!file) return;
    e.preventDefault();
    receive(file);
  });
}

function surface(width: number, height: number): CanvasRenderingContext2D {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Cannot read image pixels on this device.');
  return ctx;
}

const merida = import.meta.glob<string>('../assets/pieces/merida/*.svg', {
  eager: true, query: '?url', import: 'default',
});
const sizes = [48, 41];
const styles = [PIECES, Object.fromEntries([...LABELS].slice(1).map(piece => {
  const name = (piece === piece.toUpperCase() ? 'w' : 'b') + piece.toUpperCase();
  return [piece, merida[`../assets/pieces/merida/${name}.svg`]];
}))];

// Template distance catches unfamiliar shapes even when softmax is confident.
// The same templates provide a conservative fallback on webviews without WASM.
async function templates(): Promise<Float32Array> {
  const ctx = surface(384, 384);
  ctx.fillStyle = '#aaa';
  ctx.fillRect(0, 0, 384, 384);
  // Pack four variants into one board, leaving each empty reference blank.
  await Promise.all(styles.flatMap((style, s) => [...LABELS].slice(1).map(async (piece, i) => {
    const img = new Image();
    img.src = style[piece];
    await img.decode();
    sizes.forEach((size, k) => {
      const index = (s * sizes.length + k) * LABELS.length + i + 1;
      const inset = (48 - size) / 2;
      ctx.drawImage(img, index % 8 * 48 + inset, Math.floor(index / 8) * 48 + inset, size, size);
    });
  })));
  return tileFeatures(ctx.getImageData(0, 0, 384, 384), { x: 0, y: 0, size: 384 });
}

function match(features: Float32Array, reference: Float32Array, guesses: Guess[] | null): Guess[] {
  return Array.from({ length: 64 }, (_, i) => {
    const distances = [...LABELS].map((piece, index) => {
      // Minimise across variants before choosing the runner-up so the
      // alternative is always a different piece.
      let error = Infinity;
      for (let variant = 0; variant < styles.length * sizes.length; variant++) {
        const start = (variant * LABELS.length + index) * 256;
        // An edge displaced by two screenshot pixels can move a small
        // piece by one feature cell. Compare the same inner 14×14 at
        // each alignment, excluding grid lines and corner labels.
        for (const shift of [-17, -16, -15, -1, 0, 1, 15, 16, 17]) {
          let sum = 0;
          for (let y = 1; y < 15 && sum < error; y++) {
            for (let j = y * 16 + 1; j < y * 16 + 15; j++) {
              sum += (features[i * 256 + j] - reference[start + j + shift]) ** 2;
            }
          }
          error = Math.min(sum, error);
        }
      }
      return { piece, error: error / (14 * 14) };
    }).sort((a, b) => a.error - b.error);
    const [best, next] = distances;
    const guess = guesses?.[i];
    const uncertain = best.error > (best.piece === '.' ? 0.012 : 0.065) || next.error < best.error * 1.25;
    // Without a classifier to corroborate a match, flag looser fits.
    if (!guess) return { piece: best.piece, alternative: next.piece, uncertain: uncertain || best.error > 0.04 };
    if (guess.piece !== best.piece) return { ...guess, alternative: best.piece, uncertain: true };
    return { ...guess, uncertain: uncertain || guess.uncertain };
  });
}

export async function recogniseImage(file: File): Promise<Recognition> {
  if (!isBoardImage(file) || file.size > 25 * 1024 * 1024) throw new Error('Choose a PNG or JPEG up to 25 MB.');
  const bitmap = await createImageBitmap(file).catch(() => { throw new Error('Could not decode this PNG or JPEG.'); });
  const scale = Math.min(1, 1800 / Math.max(bitmap.width, bitmap.height));
  const width = Math.round(bitmap.width * scale);
  const height = Math.round(bitmap.height * scale);
  let pixels: ImageData;
  try {
    const ctx = surface(width, height);
    ctx.drawImage(bitmap, 0, 0, width, height);
    pixels = ctx.getImageData(0, 0, width, height);
  } finally {
    bitmap.close();
  }
  const crop = detectBoard(pixels);
  if (!crop) throw new Error('No 8×8 board found. Try cropping around a straight, fully visible board.');
  const features = tileFeatures(pixels, crop);
  const [reference, guesses] = await Promise.all([templates(), classify(features).catch(() => null)]);
  const squares = match(features, reference, guesses);
  return { squares, flipped: blackAtBottom(squares), fallback: !guesses };
}
