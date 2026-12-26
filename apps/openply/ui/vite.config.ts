import { defineConfig } from 'vitest/config';
import { writeEspeakData } from './tools/espeak-data.mjs';

// `src/tts/espeakFiles.ts` imports these, so they must exist before anything is resolved.
writeEspeakData();

/**
 * The same cross-origin isolation the desktop shell sends (tauri.conf.json), so the speech worker
 * gets SharedArrayBuffer and multi-threaded WebAssembly in the browser preview too.
 */
const isolation = {
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Embedder-Policy': 'credentialless',
};

export default defineConfig({
  base: './',
  build: { target: 'es2022', sourcemap: false },
  server: { port: 5173, headers: isolation },
  preview: { port: 4173, headers: isolation },
  worker: { format: 'es' },
  optimizeDeps: { exclude: ['onnxruntime-web'] },
  test: { environment: 'node', include: ['src/**/*.test.ts'], setupFiles: ['src/test-setup.ts'] },
});
