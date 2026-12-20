// Input is the temporary fixture manifest from benchmark-board.py.
import { readFileSync } from 'node:fs';
import { basename } from 'node:path';
import * as ort from 'onnxruntime-web/wasm';
import { PNG } from 'pngjs';
import { runnerImport } from 'vite';

const { module: board } = await runnerImport('./src/logic/boardRecognition.ts');
const cases = JSON.parse(readFileSync(0, 'utf8'));
ort.env.wasm.numThreads = 1;
const session = await ort.InferenceSession.create(new Uint8Array(readFileSync('src/assets/board.onnx')));
let detected = 0, exact = 0;
try {
  for (const [path, expected, flipped] of cases) {
    const { data, width, height } = PNG.sync.read(readFileSync(path));
    const pixels = { data: new Uint8ClampedArray(data), width, height };
    const crop = board.detectBoard(pixels);
    if (!crop) {
      console.log(basename(path), 'no board found');
      continue;
    }
    detected++;
    const tiles = new ort.Tensor('float32', board.tileFeatures(pixels, crop), [64, 256]);
    const squares = board.decodeScores((await session.run({ tiles })).scores.data);
    const errors = squares.filter(({ piece }, i) => piece !== expected[i]).length;
    const rotated = board.blackAtBottom(squares) !== flipped;
    if (errors || rotated) console.log(basename(path), { errors, rotated });
    else exact++;
  }
  console.log({ total: cases.length, detected, exact });
} finally {
  await session.release();
}
