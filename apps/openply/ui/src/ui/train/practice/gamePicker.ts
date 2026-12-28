import { Chess } from 'chess.js';
import type { AppSource, LibraryRow } from '../../../data/appTypes';
import { playUci } from '../../../data/chessutil';
import type { Color, Game, GameOrigin } from '../../../data/types';
import { t as tr } from '../../../i18n';
import { localizeError } from '../../../i18n/errors';
import { formatPlayed, openingFromSubtitle } from '../../../logic/library';
import { focusDialog, holdDialogKeys } from '../../dialogFocus';
import { escapeHtml, icons } from '../../icons';
import { renderMiniBoard } from '../../miniBoard';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
/** How many recent games the picker asks for at a time. */
export const GAME_PICKER_PAGE_SIZE = 20;

export interface GameReplayMove {
  ply: number;
  san: string;
  uci: string;
}

export interface GameReplay {
  /** Position after each ply, starting with index 0. */
  fens: string[];
  moves: GameReplayMove[];
  error: 'initial' | 'move' | null;
}

export interface PracticeGameChoice {
  gameId: string;
  ply: number;
  fen: string;
  userColor: Color;
  rating: number;
  origin: GameOrigin;
}

export interface PickerBoardState {
  ply: number;
  totalPlies: number;
  fen: string;
  userColor: Color;
  orientation: 'white' | 'black';
  lastMove: string | null;
  label: string;
  canPractise: boolean;
  notice: string | null;
  atStart: boolean;
  atEnd: boolean;
}

function startFenOf(game: Pick<Game, 'initial_fen'>): string {
  return game.initial_fen?.trim() || START_FEN;
}

/** Replay an archived game from its own starting position, including set-up positions. */
export function replayGame(game: Pick<Game, 'initial_fen' | 'moves'>): GameReplay {
  let chess: Chess;
  try {
    chess = new Chess(startFenOf(game));
  } catch {
    return { fens: [START_FEN], moves: [], error: 'initial' };
  }
  const fens = [chess.fen()];
  const moves: GameReplayMove[] = [];
  for (const [index, record] of game.moves.entries()) {
    const played = playUci(chess.fen(), record.uci);
    if (!played) {
      return { fens, moves, error: 'move' };
    }
    chess = played.chess;
    fens.push(chess.fen());
    moves.push({ ply: index + 1, san: record.san || played.move.san, uci: record.uci });
  }
  return { fens, moves, error: null };
}

/** True when the position has no continuation (checkmate, stalemate, insufficient material, ...). */
export function positionIsOver(fen: string): boolean {
  try {
    return new Chess(fen).isGameOver();
  } catch {
    return true;
  }
}

export function fenTurn(fen: string): Color {
  return fen.split(/\s+/)[1] === 'b' ? 'b' : 'w';
}

/** The side to preselect: the archive owner's colour, else the side to move. */
export function defaultPickerColor(
  game: Pick<Game, 'user_color'>,
  row: Pick<LibraryRow, 'user_color'> | null,
  fen: string,
): Color {
  return game.user_color ?? row?.user_color ?? fenTurn(fen);
}

/** The source link stored on the practice game, shaped as the Review play-out stores it. */
export function gameOriginFor(game: Pick<Game, 'id' | 'white' | 'black' | 'user_color'>, ply: number): GameOrigin {
  return {
    game_id: game.id,
    ply,
    label: `${game.white.name} vs ${game.black.name}`,
    short_label:
      game.user_color === 'w' ? game.black.name : game.user_color === 'b' ? game.white.name : null,
  };
}

export function practiceChoice(
  game: Game,
  replay: GameReplay,
  ply: number,
  userColor: Color,
): PracticeGameChoice | null {
  const fen = replay.fens[ply];
  if (!fen || replay.error || positionIsOver(fen)) return null;
  const opponent = userColor === 'w' ? game.black : game.white;
  return {
    gameId: game.id,
    ply,
    fen,
    userColor,
    rating: opponent.rating ?? 1500,
    origin: gameOriginFor(game, ply),
  };
}

export function pickerBoardState(
  replay: GameReplay,
  ply: number,
  userColor: Color,
): PickerBoardState {
  const totalPlies = replay.moves.length;
  const at = Math.max(0, Math.min(totalPlies, ply));
  const fen = replay.fens[at] ?? START_FEN;
  const over = !replay.error && positionIsOver(fen);
  const noMoves = !replay.error && totalPlies === 0;
  const notice =
    replay.error
      ? tr('training.practice.pickerUnreadable')
      : over
        ? tr('training.practice.pickerAlreadyOver')
        : noMoves
          ? tr('training.practice.pickerNoMoves')
          : null;
  return {
    ply: at,
    totalPlies,
    fen,
    userColor,
    orientation: userColor === 'w' ? 'white' : 'black',
    lastMove: at > 0 ? replay.moves[at - 1]?.uci ?? null : null,
    label:
      at === 0
        ? tr('training.practice.pickerStartPosition')
        : tr('training.practice.pickerPlyOf', { value: at, value2: totalPlies }),
    canPractise: !replay.error && !over,
    notice,
    atStart: at === 0,
    atEnd: at === totalPlies,
  };
}

export function pickerRowHtml(row: LibraryRow): string {
  const opening =
    row.opening?.name?.trim()
    || openingFromSubtitle(row.subtitle)
    || tr('libraryView.library.openingUnknown');
  const date = formatPlayed(row.started_at);
  const result =
    !row.result || row.result === '*'
      ? tr('training.practice.pickerUnfinished')
      : row.result === '1/2-1/2'
        ? '½–½'
        : row.result;
  const players =
    row.white && row.black
      ? `${row.white.name} ${tr('libraryView.library.vs')} ${row.black.name}`
      : row.title;
  const meta = [date, opening].filter(Boolean).map(escapeHtml).join(' · ');
  return `<li><button type="button" class="practice-picker-row" data-picker-game="${escapeHtml(row.id)}">
    <span class="practice-picker-row-players">${escapeHtml(players)}</span>
    <span class="practice-picker-row-result">${escapeHtml(result)}</span>
    <span class="practice-picker-row-meta">${meta}</span>
  </button></li>`;
}

/** Paged, player-filtered recent Library games for the picker. */
export class RecentGamesModel {
  rows: LibraryRow[] = [];
  loading = false;
  loaded = false;
  done = false;
  error: unknown = null;
  player = '';
  private token = 0;

  constructor(
    private readonly source: Pick<AppSource, 'listLibrary'>,
    private readonly pageSize = GAME_PICKER_PAGE_SIZE,
  ) {}

  reset(): void {
    this.token++;
    this.rows = [];
    this.loading = false;
    this.loaded = false;
    this.done = false;
    this.error = null;
    this.player = '';
  }

  async search(player: string): Promise<void> {
    this.player = player.trim();
    const token = ++this.token;
    this.rows = [];
    this.loading = true;
    this.loaded = false;
    this.done = false;
    this.error = null;
    await this.fetch(token, 0, true);
  }

  async loadMore(): Promise<void> {
    if (this.loading || this.done) return;
    const token = this.token;
    this.loading = true;
    this.error = null;
    await this.fetch(token, this.rows.length, false);
  }

  private async fetch(token: number, offset: number, replace: boolean): Promise<void> {
    try {
      const rows = await this.source.listLibrary({
        sort: 'newest_first',
        player: this.player || null,
        exclude_tag: 'practice',
        limit: this.pageSize,
        offset,
      });
      if (token !== this.token) return;
      const seen = new Set(replace ? [] : this.rows.map((row) => row.id));
      this.rows = replace ? rows : [...this.rows, ...rows.filter((row) => !seen.has(row.id))];
      this.loaded = true;
      this.done = rows.length < this.pageSize;
    } catch (error) {
      if (token !== this.token) return;
      this.error = error;
      this.loaded = true;
    } finally {
      if (token === this.token) this.loading = false;
    }
  }
}

/** A dialog that picks a recent Library game and a position inside it to practise from. */
export class PracticeGamePicker {
  private readonly model: RecentGamesModel;
  private scrim: HTMLElement | null = null;
  private releaseKeys: (() => void) | null = null;
  private view: 'list' | 'board' = 'list';
  private selectedRow: LibraryRow | null = null;
  private game: Game | null = null;
  private replay: GameReplay | null = null;
  private ply = 0;
  private userColor: Color = 'w';
  private gameLoading = false;
  private gameError = false;
  private generation = 0;
  private searchTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;

  constructor(
    private readonly source: AppSource,
    private readonly onPractise: (choice: PracticeGameChoice) => void,
  ) {
    this.model = new RecentGamesModel(source);
  }

  open(): void {
    if (this.disposed || this.scrim) return;
    this.generation++;
    this.view = 'list';
    this.selectedRow = null;
    this.game = null;
    this.replay = null;
    this.ply = 0;
    this.gameLoading = false;
    this.gameError = false;
    this.scrim = document.createElement('div');
    this.scrim.className = 'modal-scrim practice-picker-scrim';
    this.scrim.innerHTML = `<div class="modal practice-picker-modal" role="dialog" aria-modal="true" aria-labelledby="practicePickerTitle" tabindex="-1">
      <header class="modal-head"><span class="modal-ico" aria-hidden="true">${icons.library(22)}</span><h2 id="practicePickerTitle">${tr('training.practice.pickerTitle')}</h2></header>
      <div class="practice-picker-body"></div>
      <footer class="modal-foot practice-picker-foot"></footer>
    </div>`;
    const dialog = this.dialogElement();
    if (!dialog) return;
    document.body.appendChild(this.scrim);
    this.scrim.addEventListener('mousedown', (event) => {
      if (event.target === this.scrim) this.close();
    });
    dialog.addEventListener('click', this.click);
    dialog.addEventListener('input', this.input);
    dialog.addEventListener('change', this.change);
    this.releaseKeys = holdDialogKeys(dialog, () => this.close());
    this.model.reset();
    this.renderListShell();
    focusDialog(dialog, '#practicePickerSearch');
    const pending = this.model.search('');
    this.renderList();
    void pending.then(() => this.renderList());
  }

  close(): void {
    if (this.searchTimer != null) {
      clearTimeout(this.searchTimer);
      this.searchTimer = null;
    }
    this.generation++;
    const scrim = this.scrim;
    const dialog = this.dialogElement();
    dialog?.removeEventListener('click', this.click);
    dialog?.removeEventListener('input', this.input);
    dialog?.removeEventListener('change', this.change);
    scrim?.remove();
    this.scrim = null;
    const release = this.releaseKeys;
    this.releaseKeys = null;
    release?.();
    this.view = 'list';
    this.selectedRow = null;
    this.game = null;
    this.replay = null;
    this.gameLoading = false;
    this.gameError = false;
  }

  dispose(): void {
    this.disposed = true;
    this.close();
  }

  private dialogElement(): HTMLElement | null {
    return this.scrim?.querySelector<HTMLElement>('.practice-picker-modal') ?? null;
  }

  private bodyElement(): HTMLElement | null {
    return this.scrim?.querySelector<HTMLElement>('.practice-picker-body') ?? null;
  }

  private footElement(): HTMLElement | null {
    return this.scrim?.querySelector<HTMLElement>('.practice-picker-foot') ?? null;
  }

  private renderListShell(): void {
    const body = this.bodyElement();
    const foot = this.footElement();
    if (!body || !foot) return;
    const label = tr('training.practice.pickerFilterPlayer');
    body.innerHTML = `<label class="practice-picker-search">
        <span class="sr-only">${escapeHtml(label)}</span>${icons.search(16)}
        <input id="practicePickerSearch" type="search" autocomplete="off" spellcheck="false" placeholder="${escapeHtml(label)}" aria-label="${escapeHtml(label)}" />
      </label>
      <div class="practice-picker-list-wrap">
        <p class="practice-picker-status" role="status"></p>
        <ul class="practice-picker-list"></ul>
        <p class="practice-picker-error" role="alert" hidden></p>
        <div class="practice-picker-more"></div>
      </div>`;
    const search = body.querySelector<HTMLInputElement>('#practicePickerSearch');
    if (search) search.value = this.model.player;
    foot.innerHTML = `<button type="button" class="chip-btn" data-picker-action="close">${tr('training.practice.pickerClose')}</button>`;
    this.renderList();
  }

  private renderList(): void {
    if (!this.scrim || this.disposed || this.view !== 'list') return;
    const list = this.scrim.querySelector<HTMLElement>('.practice-picker-list');
    const status = this.scrim.querySelector<HTMLElement>('.practice-picker-status');
    const error = this.scrim.querySelector<HTMLElement>('.practice-picker-error');
    const more = this.scrim.querySelector<HTMLElement>('.practice-picker-more');
    if (!list || !status || !error || !more) return;
    const { rows, loading, loaded, done, error: failure } = this.model;
    if (loading && !loaded) {
      status.textContent = tr('training.practice.pickerLoading');
      status.hidden = false;
    } else if (!rows.length && !failure) {
      status.textContent = this.model.player
        ? tr('training.practice.pickerNoMatch')
        : tr('training.practice.pickerEmpty');
      status.hidden = false;
    } else {
      status.textContent = '';
      status.hidden = true;
    }
    list.innerHTML = rows.map(pickerRowHtml).join('');
    list.hidden = rows.length === 0;
    if (failure) {
      error.textContent = localizeError(failure);
      error.hidden = false;
    } else {
      error.textContent = '';
      error.hidden = true;
    }
    if (failure) {
      more.innerHTML = `<button type="button" class="chip-btn" data-picker-action="retry">${tr('insights.tryAgain')}</button>`;
    } else if (loading && loaded && rows.length > 0) {
      const button = more.querySelector<HTMLButtonElement>('[data-picker-action="load-more"]');
      if (button) {
        button.disabled = true;
        button.textContent = tr('training.practice.pickerLoading');
      } else {
        more.innerHTML = `<span class="practice-picker-more-status" role="status">${tr('training.practice.pickerLoading')}</span>`;
      }
    } else if (loaded && !done && rows.length > 0) {
      more.innerHTML = `<button type="button" class="chip-btn" data-picker-action="load-more">${tr('training.practice.pickerLoadMore')}</button>`;
    } else {
      more.innerHTML = '';
    }
  }

  private renderBoard(): void {
    if (!this.scrim || this.disposed || this.view !== 'board') return;
    const body = this.bodyElement();
    const foot = this.footElement();
    if (!body || !foot) return;
    if (this.gameLoading) {
      body.innerHTML = `<p class="practice-picker-status" role="status">${tr('training.practice.pickerLoading')}</p>`;
      foot.innerHTML = this.boardFooterHtml();
      this.setPractiseEnabled(false);
      return;
    }
    if (this.gameError || !this.game || !this.replay) {
      body.innerHTML = `<p class="practice-picker-error" role="alert" tabindex="-1">${tr('training.practice.pickerGameLoadFailed')}</p>`;
      foot.innerHTML = this.boardFooterHtml();
      this.setPractiseEnabled(false);
      body.querySelector<HTMLElement>('.practice-picker-error')?.focus({ preventScroll: true });
      return;
    }
    const game = this.game;
    const row = this.selectedRow;
    const opening =
      row?.opening?.name?.trim()
      || (row ? openingFromSubtitle(row.subtitle) : null)
      || tr('libraryView.library.openingUnknown');
    const date = row ? formatPlayed(row.started_at) : '';
    body.innerHTML = `<div class="practice-picker-game-head">
        <strong id="practicePickerGameTitle" tabindex="-1">${escapeHtml(`${game.white.name} ${tr('libraryView.library.vs')} ${game.black.name}`)}</strong>
        <span class="practice-picker-game-meta">${[date, opening].filter(Boolean).map(escapeHtml).join(' · ')}</span>
      </div>
      <div class="practice-picker-board-layout">
        <div class="practice-picker-board" role="img" aria-label="${escapeHtml(tr('training.practice.pickerBoardLabel'))}"></div>
        <div class="practice-picker-side">
          <label class="practice-picker-colour">${tr('training.practice.yourColour')}
            <select id="practicePickerColor">
              <option value="w"${this.userColor === 'w' ? ' selected' : ''}>${tr('summary.white')}</option>
              <option value="b"${this.userColor === 'b' ? ' selected' : ''}>${tr('summary.black')}</option>
            </select>
          </label>
          <p class="practice-picker-ply" aria-live="polite"></p>
          <div class="practice-picker-nav" role="group" aria-label="${escapeHtml(tr('training.practice.pickerMoves'))}">
            <button type="button" class="chip-btn" data-picker-action="first" aria-label="${escapeHtml(tr('training.practice.pickerFirst'))}">${icons.first(16)}</button>
            <button type="button" class="chip-btn" data-picker-action="prev" aria-label="${escapeHtml(tr('training.practice.pickerPrevious'))}">${icons.prev(16)}</button>
            <button type="button" class="chip-btn" data-picker-action="next" aria-label="${escapeHtml(tr('training.practice.pickerNext'))}">${icons.next(16)}</button>
            <button type="button" class="chip-btn" data-picker-action="last" aria-label="${escapeHtml(tr('training.practice.pickerLast'))}">${icons.last(16)}</button>
          </div>
          <div class="practice-picker-moves" role="group" aria-label="${escapeHtml(tr('training.practice.pickerMoves'))}"></div>
          <p class="practice-picker-notice" role="status" hidden></p>
        </div>
      </div>`;
    foot.innerHTML = this.boardFooterHtml();
    this.renderMoves();
    this.renderBoardState();
    body.querySelector<HTMLElement>('#practicePickerGameTitle')?.focus({ preventScroll: true });
  }

  private boardFooterHtml(): string {
    return `<button type="button" class="chip-btn" data-picker-action="back">${tr('training.practice.pickerBack')}</button>
      <button type="button" class="chip-btn" data-picker-action="close">${tr('training.practice.pickerClose')}</button>
      <button type="button" class="btn btn-primary" data-picker-action="practise">${tr('boardView.analysis.practiseFromHere')}</button>`;
  }

  private setPractiseEnabled(enabled: boolean): void {
    const button = this.scrim?.querySelector<HTMLButtonElement>('[data-picker-action="practise"]');
    if (button) button.disabled = !enabled;
  }

  private renderMoves(): void {
    const moves = this.scrim?.querySelector<HTMLElement>('.practice-picker-moves');
    if (!moves || !this.replay) return;
    moves.innerHTML = this.replay.moves.map((move) => {
      const number = Math.ceil(move.ply / 2);
      const prefix = move.ply % 2 === 1 ? `${number}.` : `${number}…`;
      return `<button type="button" class="practice-picker-move" data-picker-ply="${move.ply}">${prefix} ${escapeHtml(move.san)}</button>`;
    }).join('');
    moves.hidden = this.replay.moves.length === 0;
  }

  private renderBoardState(): void {
    if (!this.scrim || !this.game || !this.replay) return;
    const state = pickerBoardState(this.replay, this.ply, this.userColor);
    this.ply = state.ply;
    const board = this.scrim.querySelector<HTMLElement>('.practice-picker-board');
    if (board) {
      renderMiniBoard(board, {
        fen: state.fen,
        orientation: state.orientation,
        lastMove: state.lastMove,
        coordinates: true,
      });
    }
    const label = this.scrim.querySelector<HTMLElement>('.practice-picker-ply');
    if (label) label.textContent = state.label;
    const notice = this.scrim.querySelector<HTMLElement>('.practice-picker-notice');
    if (notice) {
      notice.textContent = state.notice ?? '';
      notice.hidden = !state.notice;
    }
    const disabled: Record<string, boolean> = {
      first: state.atStart,
      prev: state.atStart,
      next: state.atEnd,
      last: state.atEnd,
    };
    for (const [action, off] of Object.entries(disabled)) {
      const button = this.scrim.querySelector<HTMLButtonElement>(`[data-picker-action="${action}"]`);
      if (button) button.disabled = off;
    }
    for (const button of this.scrim.querySelectorAll<HTMLButtonElement>('[data-picker-ply]')) {
      const current = Number(button.dataset['pickerPly']) === state.ply;
      button.classList.toggle('is-current', current);
      if (current) button.setAttribute('aria-current', 'step');
      else button.removeAttribute('aria-current');
    }
    this.setPractiseEnabled(state.canPractise);
  }

  private async chooseGame(gameId: string): Promise<void> {
    const row = this.model.rows.find((candidate) => candidate.id === gameId);
    if (!row) return;
    if (this.searchTimer != null) {
      clearTimeout(this.searchTimer);
      this.searchTimer = null;
    }
    const generation = ++this.generation;
    this.view = 'board';
    this.selectedRow = row;
    this.game = null;
    this.replay = null;
    this.ply = 0;
    this.gameLoading = true;
    this.gameError = false;
    this.renderBoard();
    try {
      const game = await this.source.getGame(gameId);
      if (!this.scrim || this.disposed || generation !== this.generation || this.view !== 'board') return;
      const replay = replayGame(game);
      this.game = game;
      this.replay = replay;
      this.ply = 0;
      this.userColor = defaultPickerColor(game, row, replay.fens[0] ?? START_FEN);
      this.gameLoading = false;
      this.renderBoard();
    } catch {
      if (!this.scrim || this.disposed || generation !== this.generation || this.view !== 'board') return;
      this.gameLoading = false;
      this.gameError = true;
      this.renderBoard();
    }
  }

  private setPly(ply: number): void {
    if (!this.replay) return;
    this.ply = Math.max(0, Math.min(this.replay.moves.length, ply));
    this.renderBoardState();
  }

  private practise(): void {
    if (!this.game || !this.replay) return;
    const choice = practiceChoice(this.game, this.replay, this.ply, this.userColor);
    if (!choice) return;
    this.close();
    this.onPractise(choice);
  }

  private backToList(): void {
    if (this.searchTimer != null) {
      clearTimeout(this.searchTimer);
      this.searchTimer = null;
    }
    this.generation++;
    this.view = 'list';
    this.selectedRow = null;
    this.game = null;
    this.replay = null;
    this.gameLoading = false;
    this.gameError = false;
    this.renderListShell();
    const dialog = this.dialogElement();
    if (dialog) focusDialog(dialog, '#practicePickerSearch');
  }

  private async loadMore(): Promise<void> {
    const previous = this.model.rows.length;
    const pending = this.model.loadMore();
    this.renderList();
    await pending;
    this.renderList();
    const dialog = this.dialogElement();
    if (!dialog || dialog.contains(document.activeElement)) return;
    const rows = this.scrim?.querySelectorAll<HTMLElement>('.practice-picker-row') ?? [];
    (rows[previous] ?? rows[rows.length - 1] ?? dialog.querySelector<HTMLElement>('[data-picker-action="close"]'))
      ?.focus({ preventScroll: true });
  }

  private async retryList(): Promise<void> {
    const pending = this.model.rows.length > 0
      ? this.model.loadMore()
      : this.model.search(this.model.player);
    this.renderList();
    await pending;
    this.renderList();
  }

  private readonly click = (event: Event): void => {
    const target = (event.target as HTMLElement).closest<HTMLElement>('[data-picker-game], [data-picker-action], [data-picker-ply]');
    if (!target) return;
    const gameId = target.dataset['pickerGame'];
    if (gameId) {
      void this.chooseGame(gameId);
      return;
    }
    const ply = target.dataset['pickerPly'];
    if (ply != null) {
      this.setPly(Number(ply) || 0);
      return;
    }
    switch (target.dataset['pickerAction']) {
      case 'close': this.close(); break;
      case 'back': this.backToList(); break;
      case 'load-more': void this.loadMore(); break;
      case 'retry': void this.retryList(); break;
      case 'first': this.setPly(0); break;
      case 'prev': this.setPly(this.ply - 1); break;
      case 'next': this.setPly(this.ply + 1); break;
      case 'last': this.setPly(this.replay?.moves.length ?? 0); break;
      case 'practise': this.practise(); break;
    }
  };

  private readonly input = (event: Event): void => {
    const target = event.target as HTMLInputElement;
    if (target.id !== 'practicePickerSearch') return;
    if (this.searchTimer != null) clearTimeout(this.searchTimer);
    const player = target.value;
    this.searchTimer = setTimeout(() => {
      this.searchTimer = null;
      const pending = this.model.search(player);
      this.renderList();
      void pending.then(() => this.renderList());
    }, 250);
  };

  private readonly change = (event: Event): void => {
    const target = event.target as HTMLSelectElement;
    if (target.id !== 'practicePickerColor') return;
    this.userColor = target.value === 'b' ? 'b' : 'w';
    this.renderBoardState();
  };
}
