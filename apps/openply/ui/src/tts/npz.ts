/**
 * Minimal reader for NumPy `.npz` files (a zip of `.npy` arrays), enough for Kitten's voices file:
 * stored or deflated entries holding little-endian float32 arrays.
 */

export interface NpyArray {
  data: Float32Array;
  shape: number[];
}

const u16 = (v: DataView, o: number) => v.getUint16(o, true);
const u32 = (v: DataView, o: number) => v.getUint32(o, true);

async function inflateRaw(bytes: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([bytes as BlobPart]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

export function parseNpy(bytes: Uint8Array): NpyArray {
  if (bytes[0] !== 0x93 || String.fromCharCode(...bytes.subarray(1, 6)) !== 'NUMPY') throw new Error('not an .npy array');
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const major = bytes[6] as number;
  const headerLen = major >= 2 ? u32(view, 8) : u16(view, 8);
  const start = major >= 2 ? 12 : 10;
  const header = new TextDecoder().decode(bytes.subarray(start, start + headerLen));
  const descr = /'descr':\s*'([^']+)'/.exec(header)?.[1];
  if (descr !== '<f4') throw new Error(`unsupported dtype ${descr}`);
  if (/'fortran_order':\s*True/.test(header)) throw new Error('fortran-ordered arrays are not supported');
  const shape = (/'shape':\s*\(([^)]*)\)/.exec(header)?.[1] ?? '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
    .map(Number);
  const offset = start + headerLen;
  const count = shape.reduce((a, b) => a * b, 1);
  // Copy so the data is aligned whatever the header length was.
  const data = new Float32Array(bytes.slice(offset, offset + count * 4).buffer);
  return { data, shape };
}

/** Every array in the archive, keyed by name without the `.npy` suffix. */
export async function parseNpz(buffer: ArrayBuffer): Promise<Record<string, NpyArray>> {
  const bytes = new Uint8Array(buffer);
  const view = new DataView(buffer);
  // End of central directory: scan back for its signature.
  let eocd = -1;
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 65_557); i--) {
    if (u32(view, i) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new Error('not a zip archive');
  const entries = u16(view, eocd + 10);
  let p = u32(view, eocd + 16);
  const out: Record<string, NpyArray> = {};
  for (let i = 0; i < entries; i++) {
    if (u32(view, p) !== 0x02014b50) throw new Error('bad central directory');
    const method = u16(view, p + 10);
    let compSize = u32(view, p + 20);
    const nameLen = u16(view, p + 28);
    const extraLen = u16(view, p + 30);
    const commentLen = u16(view, p + 32);
    let local = u32(view, p + 42);
    const name = new TextDecoder().decode(bytes.subarray(p + 46, p + 46 + nameLen));
    // numpy writes zip64 extras for large members; read sizes and offset from them when present.
    let e = p + 46 + nameLen;
    const end = e + extraLen;
    while (e + 4 <= end) {
      const id = u16(view, e);
      const len = u16(view, e + 2);
      if (id === 0x0001) {
        let q = e + 4;
        const uncompMarker = u32(view, p + 24) === 0xffffffff;
        if (uncompMarker) q += 8;
        if (compSize === 0xffffffff) {
          compSize = Number(view.getBigUint64(q, true));
          q += 8;
        }
        if (local === 0xffffffff) local = Number(view.getBigUint64(q, true));
      }
      e += 4 + len;
    }
    const dataStart = local + 30 + u16(view, local + 26) + u16(view, local + 28);
    const raw = bytes.subarray(dataStart, dataStart + compSize);
    const content = method === 0 ? raw : method === 8 ? await inflateRaw(raw) : null;
    if (!content) throw new Error(`unsupported zip method ${method}`);
    out[name.replace(/\.npy$/, '')] = parseNpy(content);
    p += 46 + nameLen + extraLen + commentLen;
  }
  return out;
}
