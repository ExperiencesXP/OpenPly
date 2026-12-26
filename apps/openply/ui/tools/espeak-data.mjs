/**
 * Cut eSpeak NG's 24 MB of language data down to the languages the downloadable voices speak.
 *
 * The package is one file with every language behind another, and its JavaScript lists where each
 * part begins and ends. The parts every language needs go into `base.bin`, each dictionary into its
 * own file, so the app ships only these and loads a dictionary when a voice needs it. `index.json`
 * says where the pieces belong; `src/tts/espeak.ts` puts them back at the same places.
 *
 * vite.config.ts runs this, so the files are there for the dev server, the build and the tests.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** eSpeak's names for them; English is read by the `phonemizer` package. */
export const DICTIONARIES = ['de', 'es', 'fr', 'it', 'nl', 'pl', 'pt', 'ru', 'uk'];
/** Kept in `base.bin` too: words of another language in a text are pronounced with it. */
const BASE = /^(?:phon|intonations$|lang\/|voices\/|en_dict$)/;

const ui = join(dirname(fileURLToPath(import.meta.url)), '..');
export const ESPEAK_DATA_DIR = join(ui, 'node_modules', '.espeak-data');

export function writeEspeakData() {
  const pkg = join(ui, 'node_modules', '@echogarden', 'espeak-ng-emscripten');
  const { version } = JSON.parse(readFileSync(join(pkg, 'package.json'), 'utf8'));
  const stamp = JSON.stringify([version, DICTIONARIES, String(BASE)]);
  const stampFile = join(ESPEAK_DATA_DIR, 'stamp.json');
  if (existsSync(stampFile) && readFileSync(stampFile, 'utf8') === stamp) return;

  const data = readFileSync(join(pkg, 'espeak-ng.data'));
  const listed = [...readFileSync(join(pkg, 'espeak-ng.js'), 'utf8').matchAll(/filename:"([^"]+)",start:(\d+),end:(\d+)/g)]
    .map((m) => ({ name: m[1].replace(/^.*?espeak-ng-data\//, ''), start: Number(m[2]), end: Number(m[3]) }));
  const pieces = { base: listed.filter((f) => BASE.test(f.name)) };
  for (const dict of DICTIONARIES) pieces[dict] = listed.filter((f) => f.name === `${dict}_dict`);
  for (const [name, files] of Object.entries(pieces)) {
    if (!files.length) throw new Error(`eSpeak NG ${version} has no data for ${name}`);
  }

  mkdirSync(ESPEAK_DATA_DIR, { recursive: true });
  const ranges = {};
  for (const [name, files] of Object.entries(pieces)) {
    writeFileSync(join(ESPEAK_DATA_DIR, `${name}.bin`), Buffer.concat(files.map((f) => data.subarray(f.start, f.end))));
    ranges[name] = files.map((f) => [f.start, f.end]);
  }
  writeFileSync(join(ESPEAK_DATA_DIR, 'index.json'), JSON.stringify({ size: data.length, ranges }));
  // Last, so that an interrupted run is repeated.
  writeFileSync(stampFile, stamp);
}
