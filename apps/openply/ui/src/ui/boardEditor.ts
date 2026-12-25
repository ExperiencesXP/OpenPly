import { bindLabels, label } from '../i18n/labels';
import { t as tr, type MessageKey } from '../i18n';
import { fitBoard, type BoardFit } from './boardFit';
import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { recognisedFen, squareKey, type Recognition } from '../logic/boardRecognition';
import { pickBoardImage, recogniseImage } from './imageImport';
import { START_FEN } from '../logic/analysisTree';
import {
  FILES,
  editorToFen,
  epFilesForTurn,
  parseEditorFen,
  pruneCastling,
  validateEditor,
  type EditorColor,
  type EditorRole,
  type EditorState,
} from '../logic/boardEditor';
import { trapDialogTab } from './dialogFocus';
import { escapeHtml, icons } from './icons';

export interface BoardEditorOptions {
  /** Apply the edited position (already validated locally). */
  onApply(fen: string, fromImage: boolean): void;
  /** The dialog was closed (applied, cancelled or Escape). */
  onClose(): void;
  /** The analysis board's current FEN, for "Load current board". */
  currentFen(): string;
  /** Desktop authoritative validation; resolves to extra error messages. */
  validateRemote?(fen: string): Promise<string[]>;
}

const PALETTE: { color: EditorColor; role: EditorRole; name: MessageKey; cgRole: string; cgColor: string }[] = (
  [
    ['w', 'p', 'boardView.boardEditor.whitePawn', 'pawn', 'white'],
    ['w', 'n', 'boardView.boardEditor.whiteKnight', 'knight', 'white'],
    ['w', 'b', 'boardView.boardEditor.whiteBishop', 'bishop', 'white'],
    ['w', 'r', 'boardView.boardEditor.whiteRook', 'rook', 'white'],
    ['w', 'q', 'boardView.boardEditor.whiteQueen', 'queen', 'white'],
    ['w', 'k', 'boardView.boardEditor.whiteKing', 'king', 'white'],
    ['b', 'p', 'boardView.boardEditor.blackPawn', 'pawn', 'black'],
    ['b', 'n', 'boardView.boardEditor.blackKnight', 'knight', 'black'],
    ['b', 'b', 'boardView.boardEditor.blackBishop', 'bishop', 'black'],
    ['b', 'r', 'boardView.boardEditor.blackRook', 'rook', 'black'],
    ['b', 'q', 'boardView.boardEditor.blackQueen', 'queen', 'black'],
    ['b', 'k', 'boardView.boardEditor.blackKing', 'king', 'black'],
  ] as const
).map(([color, role, name, cgRole, cgColor]) => ({ color, role, name, cgRole, cgColor }));

function palettePiece(letter: string) {
  return PALETTE.find(p => (p.color === 'w' ? p.role.toUpperCase() : p.role) === letter);
}

const CASTLING_LABELS: { key: 'K' | 'Q' | 'k' | 'q'; text: MessageKey }[] = [
  { key: 'K', text: 'boardView.boardEditor.whiteOO' },
  { key: 'Q', text: 'boardView.boardEditor.whiteOOO' },
  { key: 'k', text: 'boardView.boardEditor.blackOO' },
  { key: 'q', text: 'boardView.boardEditor.blackOOO' },
];

/**
 * The visual board editor: a free-edit Chessground board with a piece palette and the turn,
 * castling, en-passant and move-counter controls. It validates as you edit, explains every
 * problem, and applies a full 6-field FEN. Plain DOM like the rest of the app.
 */
export class BoardEditor {
  private state: EditorState;
  private cg: Api | null = null;
  private fit: BoardFit | null = null;
  private dialog: HTMLDialogElement;
  private readonly unbindLabels: () => void;
  private opener: HTMLElement | null = null;
  private recognition: Recognition | null = null;
  private request = 0;
  private remoteErrors: string[] = [];

  constructor(
    private readonly host: HTMLElement,
    private readonly opts: BoardEditorOptions,
  ) {
    this.state = parseEditorFen(START_FEN) as EditorState;
    this.dialog = this.build();
    this.host.appendChild(this.dialog);
    this.unbindLabels = bindLabels(this.dialog, () => {
      this.dialog.setAttribute('aria-label', tr('boardView.boardEditor.editBoardPosition'));
      delete this.$('#beEp').dataset['turn'];
      if (this.dialog.open) this.refresh();
    });
    this.dialog.addEventListener('click', (e) => this.onClick(e));
    this.dialog.addEventListener('change', (e) => this.onChange(e));
    this.dialog.addEventListener('keydown', (e) => {
      if (this.dialog.open) trapDialogTab(this.dialog, e);
    });
    this.dialog.addEventListener('cancel', (e) => {
      e.preventDefault();
      this.close();
    });
    this.dialog.addEventListener('close', () => {
      this.opener?.focus?.();
      this.opener = null;
      this.opts.onClose();
    });
    this.wirePalette();
  }

  /** Open the editor on `fen` (defaults to the analysis board's current position). */
  open(fen?: string): void {
    if (!this.dialog.open) {
      this.opener = document.activeElement as HTMLElement | null;
      this.dialog.showModal();
    }
    this.ensureBoard();
    this.load(fen ?? this.opts.currentFen());
    this.dialog.focus();
  }

  async importImage(file: File): Promise<void> {
    if (!this.dialog.open) this.open();
    const ticket = ++this.request;
    this.$('#beStatus').textContent = tr('boardView.boardEditor.readingTheBoardOnThisDevice');
    this.$('.be-body').inert = true;
    (this.$('#beApply') as HTMLButtonElement).disabled = true;
    try {
      const result = await recogniseImage(file);
      if (ticket === this.request) this.load(recognisedFen(result), result);
    } catch (error) {
      if (ticket === this.request) this.$('#beStatus').textContent = error instanceof Error ? error.message : tr('boardView.boardEditor.couldNotReadTheBoard');
    } finally {
      if (ticket === this.request) {
        this.$('.be-body').inert = false;
        this.renderValidation();
      }
    }
  }

  close(): void {
    this.request++;
    if (this.dialog.open) this.dialog.close();
  }

  destroy(): void {
    this.close();
    this.fit?.dispose();
    this.fit = null;
    this.cg?.destroy();
    this.cg = null;
    this.unbindLabels();
    this.dialog.remove();
  }

  /* ------------------------------------------------------------------ dom */

  private build(): HTMLDialogElement {
    const dialog = document.createElement('dialog');
    dialog.className = 'be-dialog';
    dialog.setAttribute('aria-label', tr('boardView.boardEditor.editBoardPosition'));
    dialog.tabIndex = -1;
    dialog.innerHTML = `
      <header class="modal-head">
        <span class="modal-ico" aria-hidden="true">${icons.edit(22)}</span>
        <h2 ${label('boardView.analysis.editBoard')}></h2>
        <button class="chip-btn" type="button" data-be="image" ${label('boardView.boardEditor.chooseAPNGOrJPEGDrop', 'title')} ${label('boardView.analysis.fromScreenshotPasteImage')}></button>
        <button class="icon-btn be-close" type="button" data-be="close" ${label('boardView.boardEditor.closeTheBoardEditor', 'aria-label')}>${icons.close(20)}</button>
      </header>
      <p class="be-hint" id="beStatus" role="status"></p>
      <div class="be-body">
        <div class="be-board-col">
          <div class="be-wrap">
            <div class="be-board" id="beBoard"></div>
            <div id="beFlags"></div>
          </div>
          <div class="be-palette" role="group" ${label('boardView.boardEditor.piecePalette', 'aria-label')}>
            ${PALETTE.map((p) => `
              <button class="be-piece" type="button" data-color="${p.color}" data-role="${p.role}" ${label(p.name, 'aria-label')} ${label(p.name, 'title')}>
                <span class="cg-wrap"><piece class="${p.cgRole} ${p.cgColor}"></piece></span>
              </button>`).join('')}
          </div>
          <p class="be-hint" ${label('boardView.boardEditor.dragPiecesOntoTheBoardDrag')}></p>
        </div>
        <div class="be-side">
          <button type="button" class="chip-btn" data-be="rotate" hidden></button>
          <fieldset class="be-field">
            <legend ${label('boardView.boardEditor.sideToMove')}></legend>
            <div class="be-seg">
              <label><input type="radio" name="beTurn" id="beTurnW" value="w"><span ${label('summary.white')}></span></label>
              <label><input type="radio" name="beTurn" id="beTurnB" value="b"><span ${label('summary.black')}></span></label>
            </div>
          </fieldset>
          <fieldset class="be-field">
            <legend ${label('boardView.boardEditor.castlingRights')}></legend>
            <div class="be-castling">
              ${CASTLING_LABELS.map((c) => `<label class="be-check"><input type="checkbox" data-castling="${c.key}"><span ${label(c.text)}></span></label>`).join('')}
            </div>
          </fieldset>
          <div class="be-field">
            <label for="beEp" ${label('boardView.boardEditor.enPassant')}></label>
            <select id="beEp" aria-describedby="beEpHint"></select>
            <span class="be-hint" id="beEpHint" ${label('boardView.boardEditor.theRankFollowsTheSideTo')}></span>
          </div>
          <div class="be-counters">
            <label for="beHalf"><span ${label('boardView.boardEditor.halfmoveClock')}></span> <input type="number" id="beHalf" min="0" step="1"></label>
            <label for="beFull"><span ${label('boardView.boardEditor.fullmoveNumber')}></span> <input type="number" id="beFull" min="1" step="1"></label>
          </div>
          <div class="be-fen">
            <label for="beFen">FEN</label>
            <div class="be-fen-row">
              <input id="beFen" readonly spellcheck="false" autocomplete="off">
              <button class="chip-btn" type="button" data-be="copy"><span ${label('boardView.analysis.copyFEN')}></span></button>
            </div>
          </div>
          <div class="be-valid" id="beValid"></div>
        </div>
      </div>
      <footer class="modal-foot be-foot">
        <div class="be-foot-group">
          <button class="chip-btn" type="button" data-be="loadCurrent" ${label('boardView.boardEditor.loadCurrentBoard')}></button>
          <button class="chip-btn" type="button" data-be="start" ${label('summary.startPosition')}></button>
          <button class="chip-btn" type="button" data-be="clear" ${label('boardView.boardEditor.clearBoard')}></button>
        </div>
        <div class="be-foot-group">
          <button class="chip-btn" type="button" data-be="close" ${label('modal.cancel')}></button>
          <button class="btn-primary" type="button" data-be="apply" id="beApply" ${label('boardView.boardEditor.useThisPosition')}></button>
        </div>
      </footer>`;
    return dialog;
  }

  private ensureBoard(): void {
    if (this.cg) return;
    const boardHost = this.$('#beBoard');
    const flags = this.$('#beFlags');
    this.cg = Chessground(boardHost, {
      coordinates: true,
      animation: { enabled: true, duration: 120 },
      highlight: { lastMove: false, check: false },
      movable: {
        free: true,
        color: 'both',
        events: {
          after: () => this.syncFromBoard(),
          afterNewPiece: () => this.syncFromBoard(),
        },
      },
      draggable: { enabled: true, deleteOnDropOff: true, showGhost: true },
      premovable: { enabled: false },
      selectable: { enabled: false },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
      events: {
        // The markers share the board's own box: the frame around it can be a few pixels larger.
        insert: ({ container }) => container.appendChild(flags),
        change: () => this.syncFromBoard(),
        dropNewPiece: () => this.syncFromBoard(),
      },
    });
    this.fit = fitBoard(this.cg, boardHost);
  }

  private wirePalette(): void {
    const startDrag = (event: Event) => {
      const button = (event.target as HTMLElement).closest<HTMLElement>('.be-piece');
      if (!button || !this.cg) return;
      event.preventDefault();
      const entry = PALETTE.find((p) => p.color === button.dataset['color'] && p.role === button.dataset['role']);
      if (!entry) return;
      this.cg.dragNewPiece({ color: entry.cgColor, role: entry.cgRole } as never, event as never, true);
    };
    this.dialog.addEventListener('mousedown', (e) => {
      if ((e.target as HTMLElement).closest('.be-piece')) startDrag(e);
    });
    this.dialog.addEventListener('touchstart', (e) => {
      if ((e.target as HTMLElement).closest('.be-piece')) startDrag(e);
    }, { passive: false });
  }

  private $(selector: string): HTMLElement {
    return this.dialog.querySelector(selector) as HTMLElement;
  }

  /* ---------------------------------------------------------------- state */

  /** Replace the editor state with `fen` and push it to the board and controls. */
  private load(fen: string, recognition: Recognition | null = null): void {
    this.request++;
    this.$('.be-body').inert = false;
    this.$('#beStatus').textContent = '';
    this.recognition = recognition;
    this.state = parseEditorFen(fen) ?? (parseEditorFen(START_FEN) as EditorState);
    this.remoteErrors = [];
    if (this.cg) {
      this.cg.set({
        fen: editorToFen(this.state).split(' ')[0],
        turnColor: this.state.turn === 'w' ? 'white' : 'black',
        orientation: recognition?.flipped ? 'black' : 'white',
      });
    }
    this.refresh();
  }

  /** Read the board back into the state after a piece move, drop or removal. */
  private syncFromBoard(): void {
    if (!this.cg) return;
    const fields = editorToFen(this.state).split(' ');
    const merged = parseEditorFen([this.cg.getFen(), ...fields.slice(1)].join(' '));
    if (!merged) return;
    let next = pruneCastling(merged);
    if (next.ep && !this.epStructureOk(next)) next = { ...next, ep: null };
    const result = this.recognition;
    result?.squares.forEach((guess, i) => {
      const key = squareKey(i, result.flipped);
      const before = this.state.pieces.get(key);
      const after = next.pieces.get(key);
      if (before?.role !== after?.role || before?.color !== after?.color) guess.uncertain = false;
    });
    this.remoteErrors = [];
    this.state = next;
    // A free-mode move flips Chessground's own turnColor; the editor's turn field is authoritative.
    this.cg.set({ turnColor: this.state.turn === 'w' ? 'white' : 'black' });
    this.refresh();
  }

  /** Is the ep square still backed by a real double push after a board change? */
  private epStructureOk(state: EditorState): boolean {
    const ep = state.ep as string;
    if (state.pieces.has(ep)) return false;
    const file = FILES.indexOf(ep[0]);
    const rank = Number(ep[1]);
    const pushedRank = state.turn === 'w' ? rank - 1 : rank + 1;
    const originRank = state.turn === 'w' ? rank + 1 : rank - 1;
    const pushed = state.pieces.get(`${FILES[file]}${pushedRank}`);
    if (!pushed || pushed.role !== 'p' || pushed.color === state.turn) return false;
    return !state.pieces.has(`${FILES[file]}${originRank}`);
  }

  /** Re-render the controls, FEN preview and validation from the state. */
  private refresh(): void {
    this.state = pruneCastling(this.state);
    (this.$('#beTurnW') as HTMLInputElement).checked = this.state.turn === 'w';
    (this.$('#beTurnB') as HTMLInputElement).checked = this.state.turn === 'b';
    for (const input of this.dialog.querySelectorAll<HTMLInputElement>('[data-castling]')) {
      const right = input.dataset['castling'] as 'K' | 'Q' | 'k' | 'q';
      const possible = pruneCastling({ ...this.state, castling: { ...this.state.castling, [right]: true } }).castling[right];
      input.disabled = !possible;
      input.checked = this.state.castling[right];
    }
    const select = this.$('#beEp') as HTMLSelectElement;
    const wanted = [`<option value="">${tr('summary.none')}</option>`, ...epFilesForTurn(this.state).map((s) => `<option value="${s}">${s}</option>`)].join('');
    if (select.dataset['turn'] !== this.state.turn) {
      select.innerHTML = wanted;
      select.dataset['turn'] = this.state.turn;
    }
    select.value = this.state.ep ?? '';
    const half = this.$('#beHalf') as HTMLInputElement;
    const full = this.$('#beFull') as HTMLInputElement;
    if (document.activeElement !== half) half.value = String(this.state.halfmove);
    if (document.activeElement !== full) full.value = String(this.state.fullmove);
    (this.$('#beFen') as HTMLInputElement).value = editorToFen(this.state);
    this.renderValidation();
    this.renderRecognition();
  }

  private renderRecognition(): void {
    const result = this.recognition;
    const rotate = this.$('[data-be="rotate"]');
    rotate.hidden = !result;
    this.$('#beApply').textContent = result ? tr('boardView.boardEditor.analyseLocally') : tr('boardView.boardEditor.useThisPosition');
    const flags = this.$('#beFlags');
    flags.replaceChildren();
    if (!result) return;
    rotate.textContent = tr('boardView.boardEditor.atBottomSwitchSides', { value: result.flipped ? tr('summary.black') : tr('summary.white') });
    result.squares.forEach(({ uncertain, alternative }, i) => {
      if (!uncertain) return;
      const key = squareKey(i, result.flipped);
      const piece = palettePiece(alternative);
      const flag = document.createElement('button');
      flag.type = 'button';
      flag.dataset['be'] = 'correct';
      flag.dataset['index'] = String(i);
      const frame = document.createElement('span');
      frame.style.gridArea = `${1 + Math.floor(i / 8)} / ${1 + i % 8}`;
      flag.title = tr('boardView.boardEditor.unsureAbout', { value: key, value2: piece ? `${tr('boardView.boardEditor.try')} ` + tr(piece.name) : tr('boardView.boardEditor.clearSquare') });
      flag.setAttribute('aria-label', flag.title);
      flag.textContent = alternative === '.' ? '×' : alternative;
      frame.append(flag);
      flags.append(frame);
    });
    const advice = flags.childElementCount ? ` ${tr('boardView.boardEditor.clickAnAmberLabelToTry')}` : '';
    this.$('#beStatus').textContent = (result.fallback ? `${tr('boardView.boardEditor.usingLocalTemplates')} ` : '') +
      tr('boardView.boardEditor.checkOrientationTurnAndCastlingRights') + advice;
  }

  private correct(index: number): void {
    const result = this.recognition;
    if (!result) return;
    const guess = result.squares[index];
    const key = squareKey(index, result.flipped);
    const piece = palettePiece(guess.alternative);
    if (piece) this.state.pieces.set(key, { color: piece.color, role: piece.role });
    else this.state.pieces.delete(key);
    guess.uncertain = false;
    if (this.state.ep && !this.epStructureOk(this.state)) this.state.ep = null;
    this.load(editorToFen(this.state), result);
  }

  private rotate(): void {
    const result = this.recognition;
    if (!result) return;
    const pieces: EditorState['pieces'] = new Map();
    for (let i = 0; i < 64; i++) {
      const piece = this.state.pieces.get(squareKey(i, false));
      if (piece) pieces.set(squareKey(i, true), piece);
    }
    result.flipped = !result.flipped;
    this.load(editorToFen({ ...this.state, pieces, ep: null }), result);
  }

  private renderValidation(): void {
    const box = this.$('#beValid');
    const errors = [...validateEditor(this.state), ...this.remoteErrors];
    if (errors.length === 0) {
      box.className = 'be-valid is-ok';
      box.removeAttribute('role');
      box.innerHTML = `${icons.check(16)}<span>${tr('boardView.boardEditor.legalPosition')}</span>`;
    } else {
      box.className = 'be-valid is-bad';
      box.setAttribute('role', 'alert');
      box.innerHTML = `<ul>${errors.map((m) => `<li>${escapeHtml(m)}</li>`).join('')}</ul>`;
    }
    (this.$('#beApply') as HTMLButtonElement).disabled = errors.length > 0;
  }

  /* ---------------------------------------------------------------- input */

  private onClick(e: Event): void {
    const be = (e.target as HTMLElement).closest<HTMLElement>('[data-be]')?.dataset['be'];
    switch (be) {
      case 'image':
        pickBoardImage(file => void this.importImage(file));
        return;
      case 'rotate':
        this.rotate();
        return;
      case 'correct':
        this.correct(Number((e.target as HTMLElement).dataset['index']));
        return;
      case 'close':
        this.close();
        return;
      case 'apply':
        void this.apply();
        return;
      case 'loadCurrent':
        this.load(this.opts.currentFen());
        return;
      case 'start':
        this.load(START_FEN);
        return;
      case 'clear':
        this.load('8/8/8/8/8/8/8/8 w - - 0 1');
        return;
      case 'copy':
        this.copyFen();
        return;
    }
  }

  private onChange(e: Event): void {
    const t = e.target as HTMLInputElement | HTMLSelectElement;
    this.remoteErrors = [];
    if (t instanceof HTMLInputElement && t.name === 'beTurn') {
      const turn = t.value as EditorColor;
      let next: EditorState = { ...this.state, turn };
      if (next.ep && Number(next.ep[1]) !== (turn === 'w' ? 6 : 3)) next = { ...next, ep: null };
      this.state = next;
      this.cg?.set({ turnColor: turn === 'w' ? 'white' : 'black' });
      this.refresh();
    } else if (t.dataset['castling']) {
      const right = t.dataset['castling'] as 'K' | 'Q' | 'k' | 'q';
      this.state = { ...this.state, castling: { ...this.state.castling, [right]: t instanceof HTMLInputElement && t.checked } };
      this.refresh();
    } else if (t.id === 'beEp') {
      this.state = { ...this.state, ep: (t as HTMLSelectElement).value || null };
      this.refresh();
    } else if (t.id === 'beHalf' || t.id === 'beFull') {
      const n = Number((t as HTMLInputElement).value);
      if (!Number.isFinite(n)) return;
      this.state = t.id === 'beHalf' ? { ...this.state, halfmove: n } : { ...this.state, fullmove: n };
      this.refresh();
    }
  }

  private async apply(): Promise<void> {
    if (this.$('.be-body').inert) return;
    const ticket = this.request;
    const fen = editorToFen(this.state);
    if (validateEditor(this.state).length > 0) return;
    if (this.opts.validateRemote) {
      try {
        const remote = await this.opts.validateRemote(fen);
        if (ticket !== this.request || fen !== editorToFen(this.state)) return;
        if (remote.length) {
          this.remoteErrors = remote;
          this.refresh();
          return;
        }
      } catch {
        // The desktop backend is optional; the local verdict stands when it is unavailable.
      }
    }
    if (ticket !== this.request || fen !== editorToFen(this.state)) return;
    this.opts.onApply(fen, !!this.recognition);
    this.close();
  }

  private copyFen(): void {
    const input = this.$('#beFen') as HTMLInputElement;
    const label = this.dialog.querySelector<HTMLElement>('[data-be="copy"] span');
    const done = (ok: boolean) => {
      if (!label) return;
      label.textContent = ok ? tr('boardView.boardEditor.copied') : tr('boardView.boardEditor.pressCtrlC');
      setTimeout(() => {
        if (label) label.textContent = tr('boardView.analysis.copyFEN');
      }, 1500);
    };
    if (navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(input.value).then(
        () => done(true),
        () => {
          input.select();
          done(false);
        },
      );
    } else {
      input.select();
      done(false);
    }
  }
}
