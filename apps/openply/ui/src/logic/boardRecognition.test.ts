import { readFileSync } from 'node:fs';
import { PNG } from 'pngjs';
import { describe, expect, it } from 'vitest';
import { verifyModel } from './boardModel';
import { blackAtBottom, decodeScores, detectBoard, recognisedFen, tileFeatures, type Pixels } from './boardRecognition';
import { parseEditorFen, validateEditor } from './boardEditor';
import { START_FEN } from './analysisTree';

function fixture(name: string): Pixels {
  const { width, height, data } = PNG.sync.read(readFileSync(name));
  return { width, height, data: new Uint8ClampedArray(data) };
}

async function recognise(image: Pixels) {
  const crop = detectBoard(image);
  expect(crop).not.toBeNull();
  const bytes = new Uint8Array(readFileSync('src/assets/board.onnx'));
  await verifyModel(bytes.buffer);
  const ort = await import('onnxruntime-web/wasm');
  ort.env.wasm.numThreads = 1;
  const session = await ort.InferenceSession.create(bytes);
  try {
    const tiles = new ort.Tensor('float32', tileFeatures(image, crop!), [64, 256]);
    const squares = decodeScores((await session.run({ tiles })).scores.data as Float32Array);
    return { squares, flipped: blackAtBottom(squares), fallback: false };
  } finally {
    await session.release();
  }
}

describe('local board recognition', () => {
  it('rejects a solid PNG and a corrupted model', async () => {
    const png = new PNG({ width: 128, height: 128 });
    const pixels = PNG.sync.read(PNG.sync.write(png));
    expect(detectBoard({ ...pixels, data: new Uint8ClampedArray(pixels.data) })).toBeNull();
    await expect(verifyModel(new ArrayBuffer(16))).rejects.toThrow('checksum');
  });

  it('rejects a seven-file crop even with a strong border beside it', () => {
    const image = fixture('fixtures/board-empty.png');
    for (let y = 0; y < image.height; y++) {
      const row = y * image.width * 4;
      image.data.fill(0, row, row + 24 * 4);
    }
    expect(detectBoard(image)).toBeNull();
  });

  it('finds a board inside a larger PNG and runs the pinned ONNX classifier', async () => {
    const image = fixture('fixtures/board-start.png');
    // A blue analysis arrow crossing d3 above the pawn. Round-trip the
    // annotated fixture through PNG too, like a pasted board screenshot.
    const png = new PNG({ width: image.width, height: image.height });
    png.data.set(image.data);
    for (let y = 240; y < 288; y++) {
      for (let x = 162; x < 174; x++) {
        png.data.set([100, 160, 218, 255], ((29 + y) * png.width + 43 + x) * 4);
      }
    }
    image.data.set(PNG.sync.read(PNG.sync.write(png)).data);
    const crop = detectBoard(image);
    expect(crop).toEqual({ x: 43, y: 29, size: 384 });
    const position = await recognise(image);
    const expected = START_FEN.replace('KQkq', '-');
    expect(recognisedFen(position)).toBe(expected);
    expect(validateEditor(parseEditorFen(expected)!)).toEqual([]);
    position.squares.reverse();
    expect(recognisedFen({ ...position, flipped: blackAtBottom(position.squares) })).toBe(expected);
  });

  // Same position at 192px with rank labels and at 263px with Merida
  // pieces, nearly equal-luminance squares and JPEG compression.
  it.each([
    ['fixtures/board-small.png', false],
    ['fixtures/board-merida.png', true],
  ] as const)('reads the full position in %s', async (path, flipped) => {
    const position = await recognise(fixture(path));
    expect(position.flipped).toBe(flipped);
    expect(recognisedFen(position)).toBe('r1bqk2r/pppp1ppp/2n2n2/4p3/2B1P3/3P1N2/PPP2PPP/RNBQK2R w - - 0 1');
  });

  it('ignores clocks, sidebars and highlights in the full Review screenshot', async () => {
    const position = await recognise(fixture('../../../docs/images/review.png'));
    expect(position.flipped).toBe(true);
    expect(recognisedFen(position)).toBe('r6r/p1Q1bkpp/4pp2/5P2/1p6/2P5/PP1P2PP/nNB1qBK1 w - - 0 1');
  });

  it('flags ambiguous tiles and preserves illegal positions for correction', () => {
    const image = fixture('fixtures/board-empty.png');
    expect(detectBoard(image)).toEqual({ x: 0, y: 0, size: 192 });
    const scores = new Float32Array(64 * 13);
    scores[0] = 0.6;
    scores[1] = 0.4;
    const squares = decodeScores(scores);
    expect(squares[0]).toEqual({ piece: '.', alternative: 'P', uncertain: true });
    const fen = recognisedFen({ squares, flipped: false, fallback: false });
    expect(validateEditor(parseEditorFen(fen)!)).toContain('The board is empty.');
    expect(() => decodeScores(scores.slice(1))).toThrow();
  });
});
