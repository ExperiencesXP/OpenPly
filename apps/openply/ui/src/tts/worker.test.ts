import { expect, it, vi } from 'vitest';
import type { WorkerRequest, WorkerResponse } from './protocol';

const { synthesize, release } = vi.hoisted(() => ({ synthesize: vi.fn(), release: vi.fn() }));
vi.mock('onnxruntime-web/wasm', () => ({ env: { wasm: {} } }));
vi.mock('./runtime', () => ({
  loadVoiceModel: async () => ({ synthesize, release, backend: 'wasm', sampleRate: 24000 }),
}));

it('finishes inference before the next sentence or unload, even after an error', async () => {
  const postMessage = vi.fn<(msg: WorkerResponse) => void>();
  const worker = { location: { href: 'https://openply.test/' }, postMessage, onmessage: (_: { data: WorkerRequest }) => {} };
  vi.stubGlobal('self', worker);
  try {
    await import('./worker');
    let rejectFirst!: (error: Error) => void;
    const first = new Promise<Float32Array>((_, reject) => { rejectFirst = reject; });
    synthesize.mockReturnValueOnce(first).mockResolvedValueOnce(new Float32Array([0.5]));
    const synth = { type: 'synth', model: 'kitten-nano-int8', gpu: false, source: { kind: 'url', base: '/' }, voice: 'Bella', speed: 1 } as const;
    worker.onmessage({ data: { ...synth, id: 1, text: 'First.' } });
    worker.onmessage({ data: { ...synth, id: 2, text: 'Second.' } });
    worker.onmessage({ data: { type: 'unload', id: 3 } });
    await vi.waitFor(() => expect(synthesize).toHaveBeenCalledTimes(1));
    expect(release).not.toHaveBeenCalled();
    rejectFirst(new Error('failed sentence'));
    await vi.waitFor(() => expect(postMessage).toHaveBeenCalledTimes(3));
    expect(postMessage.mock.calls.map(([m]) => [m.id, m.type])).toEqual([[1, 'error'], [2, 'audio'], [3, 'unloaded']]);
  } finally {
    vi.unstubAllGlobals();
  }
});
