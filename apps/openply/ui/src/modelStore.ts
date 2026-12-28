/** Shared helpers for the browser model stores (`maia/store.ts` and `tts/store.ts`). */

export async function sha256(buf: ArrayBuffer): Promise<string> {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', buf));
  return Array.from(digest, (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Every catalogue file by stored path (the same file can appear in several models). */
export function filesByPath<T extends { path: string }>(models: readonly { files: readonly T[] }[]): Map<string, T> {
  const m = new Map<string, T>();
  for (const model of models) for (const f of model.files) m.set(f.path, f);
  return m;
}
