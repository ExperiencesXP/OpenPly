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

// Template distance catches unfamiliar shapes even when softmax is confident.
// The same templates provide a conservative fallback on webviews without WASM.
async function templates(): Promise<Float32Array> {
  const ctx = surface(384, 384);
  ctx.fillStyle = '#aaa';
  ctx.fillRect(0, 0, 384, 384);
  await Promise.all([...LABELS].slice(1).map(async (piece, i) => {
    const img = new Image();
    img.src = PIECES[piece];
    await img.decode();
    ctx.drawImage(img, (i + 1) % 8 * 48, Math.floor((i + 1) / 8) * 48, 48, 48);
  }));
  return tileFeatures(ctx.getImageData(0, 0, 384, 384), { x: 0, y: 0, size: 384 });
}

function match(features: Float32Array, reference: Float32Array, guesses: Guess[] | null): Guess[] {
  return Array.from({ length: 64 }, (_, i) => {
    const distances = [...LABELS].map((piece, index) => {
      let error = 0;
      for (let j = 0; j < 256; j++) error += (features[i * 256 + j] - reference[index * 256 + j]) ** 2;
      return { piece, error: error / 256 };
    }).sort((a, b) => a.error - b.error);
    const [best, next] = distances;
    const guess = guesses?.[i];
    const uncertain = best.error > (best.piece === '.' ? 0.012 : 0.065) || next.error < best.error * 1.25;
    if (!guess) return { piece: best.piece, alternative: next.piece, uncertain };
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
