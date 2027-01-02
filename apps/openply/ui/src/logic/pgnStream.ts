const BATCH_CHARS = 256 * 1024;
const MAX_GAME_CHARS = 8 * 1024 * 1024;
const TAG = /^\s*\[\s*[A-Za-z0-9_]+\s*"/;
/** Nothing but whole tag pairs. */
const TAG_LINE = /^\s*(?:\[\s*[A-Za-z0-9_]+\s*"(?:[^"\\]|\\.)*"\s*\]\s*)+$/;

type PgnBatch = { text: string } | { error: string };

/** Read an export a few games at a time and never split one at a file-stream boundary. */
export async function* pgnBatches(file: Blob, batchChars = BATCH_CHARS): AsyncGenerator<PgnBatch> {
  const reader = file.stream().pipeThrough(new TextDecoderStream()).getReader();
  let pending = '';
  let previousEndedWithCr = false;
  let droppingLine = false;
  let game = '';
  let batch = '';
  let inComment = false;
  let afterBlank = false;
  let inMoves = false;
  let oversized = false;
  let index = 0;

  function* endGame(): Generator<PgnBatch> {
    if (oversized || game.trim()) index++;
    if (oversized) {
      if (batch) yield { text: batch };
      batch = '';
      yield { error: `Game ${index} exceeds the per-game size limit.` };
    } else if (game.trim()) {
      if (batch && batch.length + game.length > batchChars) {
        yield { text: batch };
        batch = '';
      }
      batch += game + '\n';
    }
    game = '';
    inMoves = false;
    oversized = false;
  }

  function* line(text: string): Generator<PgnBatch> {
    if (text.startsWith('%')) return;
    // A comment that is never closed must not swallow the games after it, as in the importer.
    if (inComment && afterBlank && TAG_LINE.test(text)) inComment = false;
    afterBlank = !text.trim();
    const tagged = !inComment && TAG.test(text);
    if (tagged && inMoves) yield* endGame();
    if (!tagged && text.trim()) {
      inMoves = true;
      for (const match of text.matchAll(/[{};]/g)) {
        if (match[0] === ';' && !inComment) break;
        if (match[0] === '{') inComment = true;
        if (match[0] === '}') inComment = false;
      }
    }
    if (game.length + text.length >= MAX_GAME_CHARS) oversized = true;
    if (!oversized) game += text + '\n';
  }

  try {
    for (;;) {
      const { value = '', done } = await reader.read();
      const chunk = previousEndedWithCr && value.startsWith('\n') ? value.slice(1) : value;
      if (value) previousEndedWithCr = value.endsWith('\r');
      let start = 0;
      for (const separator of chunk.matchAll(/\r\n|\r|\n/g)) {
        const end = separator.index;
        if (!droppingLine) yield* line(pending + chunk.slice(start, end));
        pending = '';
        droppingLine = false;
        start = end + separator[0].length;
      }
      if (!droppingLine) {
        pending += chunk.slice(start);
        if (pending.length >= MAX_GAME_CHARS) {
          oversized = true;
          inMoves = true;
          pending = '';
          droppingLine = true;
        }
      }
      if (done) break;
    }
    if (pending) yield* line(pending);
    yield* endGame();
    if (batch) yield { text: batch };
  } finally {
    await reader.cancel();
    reader.releaseLock();
  }
}
