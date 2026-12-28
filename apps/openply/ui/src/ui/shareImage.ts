import { formatNumber, t as tr, tn } from '../i18n';
import { localizeError } from '../i18n/errors';
import type { RecapCardModel, ShareCardModel } from '../logic/shareCard';
import { captureDialogOpener, focusDialog, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { classBadge, escapeHtml, icons } from './icons';
import { ARROW_LAYER_OPACITY, arrowShape } from '../logic/boardAnnotations';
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
export const PIECES: Record<string, string> = { P: wP, N: wN, B: wB, R: wR, Q: wQ, K: wK, p: bP, n: bN, b: bB, r: bR, q: bQ, k: bK };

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

async function drawBoard(
  ctx: CanvasRenderingContext2D,
  model: Pick<ShareCardModel, 'fen' | 'orientation' | 'lastMove'>,
  left: number, top: number, size: number,
): Promise<void> {
  const sq = size / 8;
  const white = model.orientation === 'w';
  for (let r = 0; r < 8; r++) {
    for (let c = 0; c < 8; c++) {
      ctx.fillStyle = (r + c) % 2 === 0 ? LIGHT : DARK;
      ctx.fillRect(left + c * sq, top + r * sq, sq, sq);
    }
  }
  if (model.lastMove) {
    ctx.fillStyle = HIGHLIGHT;
    for (const s of [model.lastMove.from, model.lastMove.to]) {
      const [x, y] = squareXY(s, white, left, top, sq);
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
      const [x, y] = squareXY(square, white, left, top, sq);
      const img = images.get(ch);
      if (img) ctx.drawImage(img, x, y, sq, sq);
      file += 1;
    }
  });
}

export async function drawShareCard(model: ShareCardModel, scale = 1): Promise<HTMLCanvasElement> {
  const canvas = document.createElement('canvas');
  canvas.width = W * scale;
  canvas.height = H * scale;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error(tr('shareImage.cannotDraw'));
  ctx.scale(scale, scale);
  ctx.fillStyle = BG;
  ctx.fillRect(0, 0, W, H);

  await drawBoard(ctx, model, PAD, PAD, BOARD);
  const sq = BOARD / 8;
  const white = model.orientation === 'w';
  if (model.bestArrow && model.arrowStyle === 'lichess') {
    const shape = arrowShape({ ...model.bestArrow, color: 'green' }, model.orientation, 'lichess')!;
    ctx.save();
    ctx.translate(PAD, PAD);
    ctx.scale(sq, sq);
    ctx.globalAlpha = shape.opacity * ARROW_LAYER_OPACITY.lichess;
    ctx.fillStyle = shape.fill;
    ctx.fill(new Path2D(shape.d));
    ctx.restore();
  } else if (model.bestArrow) {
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
    canvas.toBlob((b) => (b ? resolve(b) : reject(new Error(tr('shareImage.cannotEncode')))), 'image/png'),
  );
}

/** The share dialog: a preview of the card, Copy image and Save PNG. */
export class ShareImageDialog {
  private blob: Blob | null = null;
  private url = '';
  private model: ShareCardModel | RecapCardModel | null = null;
  private opener: HTMLElement | null = null;

  constructor(readonly dialog: HTMLDialogElement, private readonly onClose: () => void) {
    dialog.addEventListener('keydown', (e) => {
      if (dialog.open) trapDialogTab(dialog, e);
    });
    dialog.addEventListener('close', () => {
      const opener = this.opener;
      this.opener = null;
      this.model = null;
      this.url = '';
      this.blob = null;
      this.onClose();
      if (!document.activeElement || document.activeElement === document.body) restoreDialogOpener(opener);
    });
    dialog.addEventListener('click', (e) => {
      const act = (e.target as HTMLElement).closest<HTMLElement>('[data-share]')?.dataset['share'];
      if (act === 'close') dialog.close();
      else if (act === 'copy') void this.copy();
      else if (act === 'save') this.save();
    });
  }

  async open(model: ShareCardModel | RecapCardModel): Promise<void> {
    this.opener = captureDialogOpener();
    this.model = model;
    this.render(`<p class="rv-muted">${escapeHtml(tr('shareImage.drawing'))}</p>`, false);
    if (!this.dialog.open) this.dialog.showModal();
    focusDialog(this.dialog);
    try {
      const canvas = 'games' in model ? await drawRecapCard(model) : await drawShareCard(model);
      const blob = await toBlob(canvas);
      if (this.model !== model || !this.dialog.open) return;
      this.blob = blob;
      const description = 'games' in model
        ? tr('shareImage.recapAlt', {
            title: model.title,
            games: tn('count.games', model.games),
            wins: model.record[0],
            draws: model.record[1],
            losses: model.record[2],
            highlight: model.highlight?.label ?? '',
          })
        : `${model.headline}. ${model.body}`;
      // A data: URL, not a blob: one: the desktop shell's CSP allows data: images only.
      this.url = canvas.toDataURL('image/png');
      this.render(`<img class="share-preview" src="${this.url}" alt="${escapeHtml(description)}" width="${canvas.width}" height="${canvas.height}">`, true);
    } catch (e) {
      if (this.model !== model || !this.dialog.open) return;
      this.render(`<p class="is-wrong" role="alert">${escapeHtml(localizeError(e))}</p>`, false);
    }
  }

  private render(body: string, ready: boolean, status = ''): void {
    const recap = this.model && 'games' in this.model;
    const focusedAct = document.activeElement instanceof HTMLElement && this.dialog.contains(document.activeElement)
      ? document.activeElement.dataset['share']
      : undefined;
    this.dialog.innerHTML = `<header><h2 id="${recap ? 'recapTitle' : 'shareTitle'}">${icons.download(18)} ${escapeHtml(recap ? tr('insights.shareRecap') : tr('reviewTools.share'))}</h2><button class="icon-btn" data-share="close" aria-label="${escapeHtml(tr('shareImage.close'))}">${icons.close(18)}</button></header>
      <div class="share-body">${body}</div>
      <p class="share-status rv-muted" role="status">${escapeHtml(status)}</p>
      <footer class="share-actions">
        <button class="chip-btn" data-share="copy" ${ready ? '' : 'disabled'}>${icons.columns(14)}<span>${escapeHtml(tr('shareImage.copyImage'))}</span></button>
        <button class="chip-btn" data-primary data-share="save" ${ready ? '' : 'disabled'}>${icons.download(14)}<span>${escapeHtml(tr('shareImage.savePng'))}</span></button>
      </footer>`;
    if (this.dialog.open) {
      focusDialog(this.dialog, focusedAct ? `[data-share="${focusedAct}"]:not(:disabled)` : undefined);
    }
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
      this.setStatus(tr('shareImage.copied'));
    } catch {
      this.setStatus(tr('shareImage.cannotCopy'));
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
    this.setStatus(tr('shareImage.savedAs', { fileName: this.model.fileName }));
  }
}

/** 2400 × 1600, with generous margins for chat previews. */
export async function drawRecapCard(card: RecapCardModel): Promise<HTMLCanvasElement> {
  const canvas = document.createElement('canvas');
  canvas.width = 2400;
  canvas.height = 1600;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error(tr('shareImage.cannotDraw'));
  ctx.scale(2, 2);
  const ink = '#152c28';
  const cream = '#fff9e8';
  const mint = '#c4f68d';
  const sage = '#adc7ba';
  const peach = '#ffae86';
  const text = (value: string | number, x: number, y: number, size: number, color: string, width: number, weight = 700) => {
    ctx.fillStyle = color;
    ctx.font = `${weight} ${size}px ${FONT}`;
    ctx.fillText(String(value), x, y, width);
  };
  ctx.fillStyle = ink;
  ctx.fillRect(0, 0, 1200, 800);
  ctx.fillStyle = '#213e36';
  ctx.beginPath();
  ctx.roundRect(710, 36, 448, 728, 28);
  ctx.fill();
  text('OpenPly', 54, 72, 32, mint, 158, 800);
  text([tr('shareImage.chessRecap'), card.scope.toUpperCase()].filter(Boolean).join('   /   '), 225, 70, 18, sage, 450);
  text(card.title, 50, 154, 60, cream, 620, 800);
  text(formatNumber(card.games), 50, 286, 96, mint, 210, 800);
  text(tn('shareImage.gamesPlayed', card.games), 54, 325, 18, sage, 210);

  const total = card.record.reduce((a, b) => a + b, 0);
  let edge = 290;
  const recordLabels = [tr('shareImage.wins'), tr('shareImage.draws'), tr('shareImage.losses')];
  card.record.forEach((value, i) => {
    const color = [mint, cream, peach][i];
    const x = 290 + i * 128;
    text(value, x, 249, 40, color, 120);
    text(recordLabels[i]!, x, 281, 17, sage, 120);
    if (!total) return;
    const length = 370 * value / total;
    ctx.fillStyle = color;
    ctx.fillRect(edge, 311, length, 12);
    edge += length;
  });
  const stats = [
    [tr('shareImage.peakRating'), card.peak], [tr('shareImage.currentRating'), card.current],
    [tr('shareImage.accuracy'), card.accuracy == null ? null : `${card.accuracy.toFixed(1)}%`],
  ] as const;
  stats.forEach(([label, value], i) => {
    text(label.toUpperCase(), 54 + i * 212, 406, 18, sage, 200);
    text(value ?? '—', 54 + i * 212, 464, 46, cream, 195);
  });

  const rows = [
    [tr('shareImage.openingWeapon'), card.opening], [tr('shareImage.strongest'), card.strongest],
    [tr('shareImage.weakest'), card.weakest], [tr('shareImage.mostImproved'), card.improvement],
  ] as const;
  rows.forEach(([label, value], i) => {
    const y = 555 + 60 * i;
    ctx.fillStyle = '#395349';
    ctx.fillRect(54, y - 38, 606, 1);
    text(label, 54, y, 21, sage, 192, 500);
    text(value ?? '—', 251, y, 24, i === 3 ? mint : cream, 410);
  });

  const count = card.brilliants;
  text(tn('shareImage.brilliantMoves', count), 742, 100, 19, sage, 314);
  text(count, 742, 181, 70, mint, 380, 800);
  if (card.highlight) {
    await drawBoard(ctx, card.highlight, 742, 222, 384);
    text(tr('shareImage.moveOfPeriod'), 742, 663, 18, sage, 380);
    text(card.highlight.label, 742, 725, 52, cream, 380);
  } else {
    // A decorative knight and score replace the thumbnail when no move qualifies.
    for (let i = 0; i < 36; i++) {
      if ((i + Math.floor(i / 6)) % 2) continue;
      ctx.fillStyle = '#2c4b40';
      ctx.fillRect(742 + (i % 6) * 64, 222 + Math.floor(i / 6) * 64, 64, 64);
    }
    ctx.drawImage(await loadImage(PIECES.N), 788, 259, 292, 292);
    text(tr('shareImage.score'), 742, 663, 18, sage, 380);
    const [wins, draws] = card.record;
    text(total ? `${((wins + draws / 2) / total * 100).toFixed(1)}%` : '—', 742, 725, 52, cream, 380);
  }
  return canvas;
}
