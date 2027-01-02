import { describe, expect, it } from 'vitest';
import { pgnBatches } from './pgnStream';

function slicedBlob(text: string): Blob {
  const bytes = new TextEncoder().encode(text);
  return {
    stream: () => new ReadableStream<Uint8Array>({
      start(controller) {
        for (const byte of bytes) controller.enqueue(new Uint8Array([byte]));
        controller.close();
      },
    }),
  } as Blob;
}

describe('PGN streaming', () => {
  it('keeps multiline comments intact across UTF-8 and CRLF boundaries and batches games', async () => {
    const first = '[Event "Étude"]\r\n[Result "*"]\r\n\r\n1. e4 {Notes\r\n[White "inside comment"]\r\n} *';
    const second = '[Site "second"]\n[Result "*"]\n\n1. d4 *';
    const batches = [];
    for await (const batch of pgnBatches(slicedBlob(first + '\r\n' + second), 1)) batches.push(batch);
    expect(batches).toEqual([
      { text: first.replaceAll('\r\n', '\n') + '\n\n' },
      { text: second + '\n\n' },
    ]);
  });

  it('ends a comment that is never closed at the next game', async () => {
    const first = '[Event "first"]\n\n1. e4 {never closed\n\n';
    const second = '[Event "second"]\n[Result "*"]\n\n1. d4 *\n';
    const batches = [];
    for await (const batch of pgnBatches(slicedBlob(first + second), 1)) batches.push(batch);
    expect(batches).toEqual([{ text: first + '\n' }, { text: second + '\n' }]);
  });
});
