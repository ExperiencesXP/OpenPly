import { readFileSync } from 'node:fs';
import { PNG } from 'pngjs';
import { describe, expect, it } from 'vitest';
import { verifyModel } from './boardModel';
import { blackAtBottom, decodeScores, detectBoard, recognisedFen, tileFeatures, type Pixels } from './boardRecognition';
import { parseEditorFen, validateEditor } from './boardEditor';
import { START_FEN } from './analysisTree';

function fixture(name: string): Pixels {
  const { width, height, data } = PNG.sync.read(readFileSync(`fixtures/${name}.png`));
  return { width, height, data: new Uint8ClampedArray(data) };
}

describe('local board recognition', () => {
  it('rejects a solid PNG and a corrupted model', async () => {
    const png = new PNG({ width: 128, height: 128 });
    const pixels = PNG.sync.read(PNG.sync.write(png));
    expect(detectBoard({ ...pixels, data: new Uint8ClampedArray(pixels.data) })).toBeNull();
    await expect(verifyModel(new ArrayBuffer(16))).rejects.toThrow('checksum');
  });

  it('finds a board inside a larger PNG and runs the pinned ONNX classifier', async () => {
    const image = fixture('board-start');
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
    const bytes = new Uint8Array(readFileSync('src/assets/board.onnx'));
    await verifyModel(bytes.buffer);
    const ort = await import('onnxruntime-web/wasm');
    ort.env.wasm.numThreads = 1;
    const session = await ort.InferenceSession.create(bytes);
    try {
      const tiles = new ort.Tensor('float32', tileFeatures(image, crop!), [64, 256]);
      const squares = decodeScores((await session.run({ tiles })).scores.data as Float32Array);
      const position = { squares, flipped: blackAtBottom(squares), fallback: false };
      const expected = START_FEN.replace('KQkq', '-');
      expect(recognisedFen(position)).toBe(expected);
      expect(validateEditor(parseEditorFen(expected)!)).toEqual([]);
      squares.reverse();
      expect(recognisedFen({ ...position, flipped: blackAtBottom(squares) })).toBe(expected);
    } finally {
      await session.release();
    }
  });

  it('flags ambiguous tiles and preserves illegal positions for correction', () => {
    const image = fixture('board-empty');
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
