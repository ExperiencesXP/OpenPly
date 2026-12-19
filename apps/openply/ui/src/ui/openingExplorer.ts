import type {
  AppSource,
  ArchiveExplorer,
  ArchiveMove,
  ExplorerDatabase,
  ExplorerGame,
  RemoteExplorer,
  RemoteMove,
} from '../data/appTypes';
import { formatPlayed } from '../logic/library';
import { escapeHtml } from './icons';
import { formatNumber } from '../i18n';

export interface OpeningExplorerRenderState {
  local: ArchiveExplorer | null;
  remote: RemoteExplorer | null;
  localError: string | null;
  remoteError: string | null;
  loading: boolean;
  database: ExplorerDatabase;
  tokenSaved: boolean;
}

const pct = (value: number, total: number): string => total > 0 ? `${Math.round((value / total) * 100)}%` : '–';
const score = (move: ArchiveMove): string => {
  const decided = move.wins + move.draws + move.losses;
  return decided > 0 ? `${Math.round(move.score * 100)}%` : '–';
};

function evidenceLink(game: ExplorerGame): string {
  const outcome = game.result === '1/2-1/2' ? 'Drew' : game.result === '*' ? 'Played' : (game.result === '1-0' && game.color === 'w') || (game.result === '0-1' && game.color === 'b') ? 'Won' : 'Lost';
  return `<button class="ox-evidence" data-action="openGame" data-id="${escapeHtml(game.id)}" data-ply="${game.ply}" title="Open ${escapeHtml(game.id)} at ply ${game.ply}"><span>${escapeHtml(outcome)} vs ${escapeHtml(game.opponent)}</span><small>${game.started_at == null ? '' : escapeHtml(formatPlayed(game.started_at, Date.now()))}</small></button>`;
}

function ownMove(move: ArchiveMove, local: ArchiveExplorer): string {
  const games = move.game_ids.map((id) => local.own_games.find((game) => game.id === id)).filter((game): game is ExplorerGame => game != null);
  return `<div class="ox-move"><button class="ox-move-main" data-action="playOpeningMove" data-uci="${escapeHtml(move.uci)}" title="Play ${escapeHtml(move.san)} on the board"><b>${escapeHtml(move.san)}</b><span>${move.games} ${move.games === 1 ? 'game' : 'games'}</span><span>${move.wins}-${move.draws}-${move.losses}</span><strong>${score(move)}</strong><small>Last played ${move.last_played == null ? '–' : escapeHtml(formatPlayed(move.last_played, Date.now()))}</small></button><div class="ox-evidence-list">${games.slice(0, 3).map(evidenceLink).join('')}</div></div>`;
}

function remoteMove(move: RemoteMove): string {
  const total = move.white + move.draws + move.black;
  return `<button class="ox-move-main ox-remote-move" data-action="playOpeningMove" data-uci="${escapeHtml(move.uci)}" title="Play ${escapeHtml(move.san)} on the board"><b>${escapeHtml(move.san)}</b><span>${formatNumber(total)} games</span><span class="ox-wdb"><i style="--w:${pct(move.white, total)};--d:${pct(move.draws, total)};--b:${pct(move.black, total)}"></i><small>W ${pct(move.white, total)} · D ${pct(move.draws, total)} · B ${pct(move.black, total)}</small></span>${move.average_rating == null ? '' : `<small>Ø ${move.average_rating}</small>`}</button>`;
}

function bookSection(local: ArchiveExplorer | null): string {
  const moves = local?.book_moves;
  if (!moves) return '';
  const list = moves.map((move) => (
    `<button class="chip-btn" data-action="playOpeningMove" data-uci="${escapeHtml(move.uci)}" title="Play ${escapeHtml(move.san)} on the board">${escapeHtml(move.san)}</button>`
  )).join('');
  return `<section class="ox-book"><h3>Book continuations</h3>${list
    ? `<div class="ox-book-moves">${list}</div>`
    : '<p class="ox-message">No book continuations from this position.</p>'}</section>`;
}

function ownSection(state: OpeningExplorerRenderState): string {
  if (state.localError) return `<p class="ox-message" role="alert">${escapeHtml(state.localError)}</p>`;
  if (!state.local) return `<p class="ox-message">Reading your archive…</p>`;
  if (state.local.own_games.length === 0) return '<p class="ox-message">No games from your archive reach this position.</p>';
  return `<div class="ox-own-summary">${state.local.own_games.length} ${state.local.own_games.length === 1 ? 'game' : 'games'} reach this position</div><div class="ox-move-list">${state.local.moves.map((move) => ownMove(move, state.local as ArchiveExplorer)).join('')}</div>`;
}

function remoteSection(state: OpeningExplorerRenderState): string {
  if (state.remoteError) return `<p class="ox-message" role="alert">${escapeHtml(state.remoteError)}</p>`;
  if (state.remote?.requires_token) {
    return `<div class="ox-token"><p>The Lichess database requires an OAuth token. Masters is available without one.</p><div class="ox-token-row"><label><span class="ox-token-label">Lichess OAuth token</span><input id="explorerToken" type="password" autocomplete="off" spellcheck="false" placeholder="${state.tokenSaved ? 'Token saved' : 'Lichess OAuth token'}"></label><button class="chip-btn" data-action="saveExplorerToken">Save token</button></div><small>Stored only in the local OpenPly archive and sent only to explorer.lichess.org.</small></div>`;
  }
  if (!state.remote) return `<p class="ox-message">Loading the ${state.database === 'masters' ? 'masters' : 'Lichess'} database…</p>`;
  if (state.remote.moves.length === 0) return '<p class="ox-message">No games in this database.</p>';
  const total = state.remote.white + state.remote.draws + state.remote.black;
  return `<div class="ox-remote-summary"><span>${formatNumber(total)} games · White ${pct(state.remote.white, total)} · Draws ${pct(state.remote.draws, total)} · Black ${pct(state.remote.black, total)}</span>${state.remote.cached ? '<small>Cached</small>' : ''}</div><div class="ox-move-list">${state.remote.moves.map(remoteMove).join('')}</div>`;
}

/** Pure markup for the explorer panel; the class below owns only its request lifecycle. */
export function renderOpeningExplorer(state: OpeningExplorerRenderState): string {
  const tab = (database: ExplorerDatabase, label: string) => `<button class="ox-tab" data-action="explorerDatabase" data-database="${database}" aria-pressed="${state.database === database}">${label}</button>`;
  return `<section class="opening-explorer" aria-label="Opening explorer"><header class="ox-head"><div class="ox-tabs" role="group" aria-label="Explorer database">${tab('masters', 'Masters')}${tab('lichess', 'Lichess')}</div><a class="ox-source" href="https://lichess.org/api#tag/Opening-Explorer" target="_blank" rel="noreferrer" title="Lichess opening explorer API">Lichess data</a></header>${state.loading ? '<span class="ox-loading" role="status">Updating…</span>' : ''}${bookSection(state.local)}<div class="ox-columns"><section><h3>Your games</h3>${ownSection(state)}</section><section><h3>${state.database === 'masters' ? 'Masters database' : 'Lichess database'}</h3>${remoteSection(state)}</section></div><p class="ox-hint">Select a move to play it on the board. Open an evidence game to inspect the exact position.</p></section>`;
}

interface Update {
  fen: string;
  open: boolean;
  tokenSaved: boolean;
  database?: ExplorerDatabase;
}

export class OpeningExplorer {
  private fen = '';
  private open = false;
  private database: ExplorerDatabase = 'masters';
  private tokenSaved = false;
  private key = '';
  private version = 0;
  private local: ArchiveExplorer | null = null;
  private remote: RemoteExplorer | null = null;
  private localError: string | null = null;
  private remoteError: string | null = null;
  private loading = false;

  constructor(
    private readonly host: HTMLElement,
    private readonly source: AppSource,
    private readonly saveToken: (token: string) => Promise<boolean>,
    private readonly onReplies?: (fen: string, data: ArchiveExplorer) => void,
  ) {}

  update(input: Update): void {
    const database = input.database ?? this.database;
    const key = `${input.fen}|${input.open}|${database}|${input.tokenSaved}`;
    this.tokenSaved = input.tokenSaved;
    if (key === this.key) return;
    this.key = key;
    this.fen = input.fen;
    this.open = input.open;
    this.database = database;
    if (!this.open) {
      this.version += 1;
      this.host.innerHTML = '';
      this.local = null;
      this.remote = null;
      return;
    }
    void this.load();
  }

  setDatabase(database: ExplorerDatabase): void {
    this.update({ fen: this.fen, open: this.open, tokenSaved: this.tokenSaved, database });
  }

  async saveExplorerToken(token: string): Promise<void> {
    if (!token.trim()) return;
    if (await this.saveToken(token.trim())) {
      this.tokenSaved = true;
      this.key = '';
      const input = this.host.querySelector<HTMLInputElement>('#explorerToken');
      if (input) {
        input.value = '';
        input.placeholder = 'Token saved';
      }
      this.update({ fen: this.fen, open: this.open, tokenSaved: true, database: this.database });
    }
  }

  private async load(): Promise<void> {
    const ticket = ++this.version;
    const fen = this.fen;
    const database = this.database;
    this.local = null;
    this.remote = null;
    this.localError = null;
    this.remoteError = null;
    this.loading = true;
    this.paint();
    const local = this.source.archiveOpeningExplorer?.(fen)
      ?? Promise.reject(new Error('The archive explorer is unavailable in this backend.'));
    const remote = this.source.openingExplorer?.(database, fen)
      ?? Promise.reject(new Error('The remote explorer is unavailable in this backend.'));
    void local.then((value) => {
      if (ticket !== this.version) return;
      this.local = value;
      this.paint();
    }).catch((error: unknown) => {
      if (ticket !== this.version) return;
      this.localError = error instanceof Error ? error.message : String(error);
      this.paint();
    });
    void remote.then((value) => {
      if (ticket !== this.version) return;
      this.remote = value;
      this.paint();
    }).catch((error: unknown) => {
      if (ticket !== this.version) return;
      this.remoteError = error instanceof Error ? error.message : String(error);
      this.paint();
    });
    const [archive, explorer] = await Promise.allSettled([local, remote]);
    if (ticket !== this.version) return;
    this.loading = false;
    if (archive.status === 'fulfilled' && explorer.status === 'fulfilled' &&
        explorer.value.database === 'lichess' && !explorer.value.requires_token) {
      this.onReplies?.(fen, { ...archive.value, cached_lichess: explorer.value });
    }
    this.paint();
  }

  private paint(): void {
    this.host.innerHTML = renderOpeningExplorer({
      local: this.local,
      remote: this.remote,
      localError: this.localError,
      remoteError: this.remoteError,
      loading: this.loading,
      database: this.database,
      tokenSaved: this.tokenSaved,
    });
  }
}
