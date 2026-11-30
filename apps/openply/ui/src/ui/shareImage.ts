import type { ShareCardModel } from '../logic/shareCard';
import { classBadge, escapeHtml, icons } from './icons';
import wP from '../assets/pieces/cburnett/wP.svg';
import wN from '../assets/pieces/cburnett/wN.svg';
import wB from '../assets/pieces/cburnett/wB.svg';
import wR from '../assets/pieces/cburnett/wR.svg';
import wQ from '../assets/pieces/cburnett/wQ.svg';
import wK from '../assets/pieces/cburnett/wK.svg';
import bP from '../assets/pieces/cburnett/bP.svg';
import bN from '../assets/pieces/cburnett/bN.svg';
import bB from '../assets/pieces/cburnett/bB.svg';
import bR from '../assets/pieces/cburnett/bR.svg';
import bQ from '../assets/pieces/cburnett/bQ.svg';
import bK from '../assets/pieces/cburnett/bK.svg';

/**
 * "Share as image": one move drawn as a 1200×675 PNG (a 16:9 card that previews well in chats):
 * the board after the move with the move highlighted and the better move as a green arrow, the
 * class badge, the coach's headline and sentences, the players and a small OpenPly credit.
 * Drawn on a canvas from the same piece set as the board; nothing leaves the machine unless the
 * user copies or saves it.
 */
const PIECES: Record<string, string> = { P: wP, N: wN, B: wB, R: wR, Q: wQ, K: wK, p: bP, n: bN, b: bB, r: bR, q: bQ, k: bK };

const W = 1200;
const H = 675;
const PAD = 40;
const BOARD = H - PAD * 2;
const LIGHT = '#eeeed2';
const DARK = '#769656';
const BG = '#262522';
const TEXT = '#ffffff';
const MUTED = '#bab9b6';
const FAINT = '#8b8987';
const HIGHLIGHT = 'rgba(255, 255, 51, 0.5)';
const ARROW = 'rgba(129, 182, 76, 0.85)';
const FONT = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`could not load ${src.slice(0, 40)}`));
    img.src = src;
  });
}

function cssColour(name: string, fallback: string): string {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return v || fallback;
}

/** Board square to canvas pixels (top-left), honouring the orientation. */
function squareXY(square: string, white: boolean, x0: number, y0: number, sq: number): [number, number] {
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  const col = white ? file : 7 - file;
  const row = white ? 7 - rank : rank;
  return [x0 + col * sq, y0 + row * sq];
}

function wrap(ctx: CanvasRenderingContext2D, text: string, maxWidth: number, maxLines: number): string[] {
  const words = text.split(/\s+/).filter(Boolean);
  const lines: string[] = [];
  let line = '';
  for (const word of words) {
    const next = line ? `${line} ${word}` : word;
    if (ctx.measureText(next).width <= maxWidth || !line) {
      line = next;
    } else {
      lines.push(line);
      line = word;
      if (lines.length === maxLines) break;
    }
  }
  if (lines.length < maxLines && line) lines.push(line);
  if (lines.length === maxLines && words.join(' ') !== lines.join(' ')) {
    let last = lines[maxLines - 1]!;
    while (last && ctx.measureText(`${last}…`).width > maxWidth) last = last.slice(0, -1);
    lines[maxLines - 1] = `${last.trimEnd()}…`;
  }
  return lines;
}

function drawArrow(ctx: CanvasRenderingContext2D, from: [number, number], to: [number, number], sq: number): void {
  const [x1, y1] = from;
  const [x2, y2] = to;
  const angle = Math.atan2(y2 - y1, x2 - x1);
  const head = sq * 0.38;
  const shaft = sq * 0.16;
  const len = Math.hypot(x2 - x1, y2 - y1) - head * 0.6;
  ctx.save();
  ctx.translate(x1, y1);
  ctx.rotate(angle);
  ctx.fillStyle = ARROW;
  ctx.fillRect(0, -shaft / 2, len - head * 0.4, shaft);
  ctx.beginPath();
  ctx.moveTo(len + head * 0.6, 0);
  ctx.lineTo(len - head * 0.4, -head * 0.55);
  ctx.lineTo(len - head * 0.4, head * 0.55);
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

export async function drawShareCard(model: ShareCardModel, scale = 1): Promise<HTMLCanvasElement> {
  const canvas = document.createElement('canvas');
  canvas.width = W * scale;
  canvas.height = H * scale;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('This system cannot draw images.');
  ctx.scale(scale, scale);
  ctx.fillStyle = BG;
  ctx.fillRect(0, 0, W, H);

  // Board.
  const sq = BOARD / 8;
  const white = model.orientation === 'w';
  for (let r = 0; r < 8; r++) {
    for (let c = 0; c < 8; c++) {
      ctx.fillStyle = (r + c) % 2 === 0 ? LIGHT : DARK;
      ctx.fillRect(PAD + c * sq, PAD + r * sq, sq, sq);
    }
  }
  if (model.lastMove) {
    ctx.fillStyle = HIGHLIGHT;
    for (const s of [model.lastMove.from, model.lastMove.to]) {
      const [x, y] = squareXY(s, white, PAD, PAD, sq);
      ctx.fillRect(x, y, sq, sq);
    }
  }
  const placement = model.fen.split(' ')[0] ?? '';
  const images = new Map<string, HTMLImageElement>();
  await Promise.all(
    [...new Set(placement.replace(/[0-9/]/g, ''))].map(async (ch) => images.set(ch, await loadImage(PIECES[ch]!))),
  );
  placement.split('/').forEach((rankText, i) => {
    let file = 0;
    for (const ch of rankText) {
      if (/\d/.test(ch)) {
        file += Number(ch);
        continue;
      }
      const square = `${String.fromCharCode(97 + file)}${8 - i}`;
      const [x, y] = squareXY(square, white, PAD, PAD, sq);
      const img = images.get(ch);
      if (img) ctx.drawImage(img, x, y, sq, sq);
      file += 1;
    }
  });
  if (model.bestArrow) {
    const centre = (s: string): [number, number] => {
      const [x, y] = squareXY(s, white, PAD, PAD, sq);
      return [x + sq / 2, y + sq / 2];
    };
    drawArrow(ctx, centre(model.bestArrow.from), centre(model.bestArrow.to), sq);
  }

  // The class badge on the destination square, like the review board.
  const colour = cssColour(`--c-${model.cls}`, '#81b64c');
  const badgeSvg = classBadge(model.cls, 96)
    .replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ')
    .replace(/var\(--c-[a-z]+\)/g, colour);
  const badge = await loadImage(`data:image/svg+xml;charset=utf-8,${encodeURIComponent(badgeSvg)}`);
  if (model.lastMove) {
    const [x, y] = squareXY(model.lastMove.to, white, PAD, PAD, sq);
    const size = sq * 0.42;
    ctx.drawImage(badge, Math.min(x + sq - size * 0.62, PAD + BOARD - size), Math.max(y - size * 0.38, PAD), size, size);
  }

  // Text column.
  const tx = PAD * 2 + BOARD;
  const tw = W - tx - PAD;
  let y = PAD + 8;
  ctx.drawImage(badge, tx, y, 56, 56);
  ctx.fillStyle = TEXT;
  ctx.textBaseline = 'top';
  ctx.font = `700 34px ${FONT}`;
  const head = wrap(ctx, model.headline, tw - 72, 2);
  head.forEach((line, i) => ctx.fillText(line, tx + 72, y + 6 + i * 42));
  y += Math.max(64, head.length * 42 + 16);

  ctx.fillStyle = colour;
  ctx.font = `600 22px ${FONT}`;
  ctx.fillText(model.moveLine, tx, y);
  y += 44;

  ctx.fillStyle = MUTED;
  ctx.font = `400 24px ${FONT}`;
  for (const line of wrap(ctx, model.body, tw, 8)) {
    ctx.fillText(line, tx, y);
    y += 34;
  }

  ctx.fillStyle = FAINT;
  ctx.font = `400 18px ${FONT}`;
  const players = wrap(ctx, model.players, tw, 2);
  players.forEach((line, i) => ctx.fillText(line, tx, H - PAD - 24 - (players.length - i) * 26));
  ctx.font = `600 16px ${FONT}`;
  ctx.fillText(model.footer, tx, H - PAD - 18);
  return canvas;
}

function toBlob(canvas: HTMLCanvasElement): Promise<Blob> {
  return new Promise((resolve, reject) =>
    canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('Could not encode the image.'))), 'image/png'),
  );
}

/** The share dialog: a preview of the card, Copy image and Save PNG. */
export class ShareImageDialog {
  private blob: Blob | null = null;
  private url = '';
  private model: ShareCardModel | null = null;

  constructor(readonly dialog: HTMLDialogElement, private readonly onClose: () => void) {
    dialog.addEventListener('close', () => {
      this.url = '';
      this.blob = null;
      this.onClose();
    });
    dialog.addEventListener('click', (e) => {
      const act = (e.target as HTMLElement).closest<HTMLElement>('[data-share]')?.dataset['share'];
      if (act === 'close') dialog.close();
      else if (act === 'copy') void this.copy();
      else if (act === 'save') this.save();
    });
  }

  async open(model: ShareCardModel): Promise<void> {
    this.model = model;
    this.render('<p class="rv-muted">Drawing the card…</p>', false);
    if (!this.dialog.open) this.dialog.showModal();
    try {
      const canvas = await drawShareCard(model, 1);
      this.blob = await toBlob(canvas);
      // A data: URL, not a blob: one: the desktop shell's CSP allows data: images only.
      this.url = canvas.toDataURL('image/png');
      this.render(`<img class="share-preview" src="${this.url}" alt="${escapeHtml(`${model.headline}. ${model.body}`)}" width="1200" height="675">`, true);
    } catch (e) {
      this.render(`<p class="is-wrong" role="alert">${escapeHtml(e instanceof Error ? e.message : String(e))}</p>`, false);
    }
  }

  private render(body: string, ready: boolean, status = ''): void {
    this.dialog.innerHTML = `<header><h2 id="shareTitle">${icons.download(18)} Share as image</h2><button class="icon-btn" data-share="close" aria-label="Close">${icons.close(18)}</button></header>
      <div class="share-body">${body}</div>
      <p class="share-status rv-muted" role="status">${escapeHtml(status)}</p>
      <footer class="share-actions">
        <button class="chip-btn" data-share="copy" ${ready ? '' : 'disabled'}>${icons.columns(14)}<span>Copy image</span></button>
        <button class="chip-btn" data-primary data-share="save" ${ready ? '' : 'disabled'}>${icons.download(14)}<span>Save PNG</span></button>
      </footer>`;
  }

  private setStatus(text: string): void {
    const el = this.dialog.querySelector('.share-status');
    if (el) el.textContent = text;
  }

  private async copy(): Promise<void> {
    if (!this.blob) return;
    try {
      const Item = (globalThis as { ClipboardItem?: typeof ClipboardItem }).ClipboardItem;
      if (!Item || !navigator.clipboard?.write) throw new Error('unsupported');
      await navigator.clipboard.write([new Item({ 'image/png': this.blob })]);
      this.setStatus('Image copied. Paste it into a chat or a document.');
    } catch {
      this.setStatus('This system cannot copy images; use Save PNG instead.');
    }
  }

  private save(): void {
    if (!this.url || !this.model) return;
    const a = document.createElement('a');
    a.href = this.url;
    a.download = this.model.fileName;
    document.body.appendChild(a);
    a.click();
    a.remove();
    this.setStatus(`Saved as ${this.model.fileName}.`);
  }
}
