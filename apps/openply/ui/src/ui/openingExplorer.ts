import { localizeError } from '../i18n/errors';
import { formatPercentValue, t as tr, tn } from '../i18n';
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
  /** These still belong to the position before, until their own answer arrives. */
  heldLocal?: boolean;
  heldRemote?: boolean;
  /** Whether positions may go to Lichess by themselves; undefined where the panel is only open on request. */
  online?: boolean;
}

const pct = (value: number, total: number): string => total > 0 ? formatPercentValue(Math.round((value / total) * 100)) : '–';
const score = (move: ArchiveMove): string => {
  const decided = move.wins + move.draws + move.losses;
  return decided > 0 ? formatPercentValue(Math.round(move.score * 100)) : '–';
};

function evidenceLink(game: ExplorerGame): string {
  const outcome = game.result === '1/2-1/2' ? tr('insights.drew') : game.result === '*' ? tr('boardView.openingExplorer.played') : (game.result === '1-0' && game.color === 'w') || (game.result === '0-1' && game.color === 'b') ? tr('insights.won') : tr('insights.lost');
  return `<button class="ox-evidence" data-action="openGame" data-id="${escapeHtml(game.id)}" data-ply="${game.ply}" title="${tr('boardView.openingExplorer.openAtPly', { value: escapeHtml(game.id), value2: game.ply })}"><span>${tr('boardView.openingExplorer.vs', { value: escapeHtml(outcome), value2: escapeHtml(game.opponent) })}</span><small>${game.started_at == null ? '' : escapeHtml(formatPlayed(game.started_at, Date.now()))}</small></button>`;
}

function ownMove(move: ArchiveMove, local: ArchiveExplorer): string {
  const games = move.game_ids.map((id) => local.own_games.find((game) => game.id === id)).filter((game): game is ExplorerGame => game != null);
  return `<div class="ox-move"><button class="ox-move-main" data-action="playOpeningMove" data-uci="${escapeHtml(move.uci)}" title="${tr('boardView.openingExplorer.playOnTheBoard', { value: escapeHtml(move.san) })}"><b>${escapeHtml(move.san)}</b><span>${tn('count.games', move.games)}</span><span>${move.wins}-${move.draws}-${move.losses}</span><strong>${score(move)}</strong><small>${tr('boardView.openingExplorer.lastPlayed', { value: move.last_played == null ? '–' : escapeHtml(formatPlayed(move.last_played, Date.now())) })}</small></button><div class="ox-evidence-list">${games.slice(0, 3).map(evidenceLink).join('')}</div></div>`;
}

function remoteMove(move: RemoteMove): string {
  const total = move.white + move.draws + move.black;
  return `<button class="ox-move-main ox-remote-move" data-action="playOpeningMove" data-uci="${escapeHtml(move.uci)}" title="${tr('boardView.openingExplorer.playOnTheBoard', { value: escapeHtml(move.san) })}"><b>${escapeHtml(move.san)}</b><span>${tr('boardView.openingExplorer.games', { value: formatNumber(total) })}</span><span class="ox-wdb"><i style="--w:${pct(move.white, total)};--d:${pct(move.draws, total)};--b:${pct(move.black, total)}"></i><small>W ${pct(move.white, total)} · D ${pct(move.draws, total)} · B ${pct(move.black, total)}</small></span>${move.average_rating == null ? '' : `<small>Ø ${move.average_rating}</small>`}</button>`;
}

const heldAttributes = (held: boolean | undefined): string => held ? ' data-held inert' : '';

function bookSection(local: ArchiveExplorer | null, held: boolean | undefined): string {
  const moves = local?.book_moves;
  if (!moves) return '';
  const list = moves.map((move) => (
    `<button class="chip-btn" data-action="playOpeningMove" data-uci="${escapeHtml(move.uci)}" title="${tr('boardView.openingExplorer.playOnTheBoard', { value: escapeHtml(move.san) })}">${escapeHtml(move.san)}</button>`
  )).join('');
  return `<section class="ox-book"${heldAttributes(held)}><h3>${tr('boardView.openingExplorer.bookContinuations')}</h3>${list
    ? `<div class="ox-book-moves">${list}</div>`
    : `<p class="ox-message">${tr('boardView.openingExplorer.noBookContinuationsFromThisPosition')}</p>`}</section>`;
}

function ownSection(state: OpeningExplorerRenderState): string {
  if (state.localError) return `<p class="ox-message" role="alert">${escapeHtml(state.localError)}</p>`;
  if (!state.local) return `<p class="ox-message">${tr('boardView.openingExplorer.readingYourArchive')}</p>`;
  if (state.local.own_games.length === 0) return `<p class="ox-message">${tr('boardView.openingExplorer.noGamesFromYourArchiveReach')}</p>`;
  return `<div class="ox-own-summary">${tn('boardView.opening.reach', state.local.own_games.length)}</div><div class="ox-move-list">${state.local.moves.map((move) => ownMove(move, state.local as ArchiveExplorer)).join('')}</div>`;
}

function remoteSection(state: OpeningExplorerRenderState): string {
  if (state.online === false) {
    return `<div class="ox-token"><p>${tr('boardView.openingExplorer.onlineOffer')}</p><button class="chip-btn" data-action="explorerOnline">${tr('boardView.openingExplorer.onlineTurnOn')}</button></div>`;
  }
  if (state.remoteError) return `<p class="ox-message" role="alert">${escapeHtml(state.remoteError)}</p>`;
  if (state.remote?.requires_token) {
    return `<div class="ox-token"><p>${tr('boardView.openingExplorer.theLichessDatabaseRequiresAnOAuth')}</p><div class="ox-token-row"><label><span class="ox-token-label">${tr('boardView.openingExplorer.lichessOAuthToken')}</span><input id="explorerToken" type="password" autocomplete="off" spellcheck="false" placeholder="${state.tokenSaved ? tr('boardView.openingExplorer.tokenSaved') : tr('boardView.openingExplorer.lichessOAuthToken')}"></label><button class="chip-btn" data-action="saveExplorerToken">${tr('updateSettings.saveToken')}</button></div><small>${tr('boardView.openingExplorer.storedOnlyOnThisComputerAnd')}</small></div>`;
  }
  if (!state.remote) return `<p class="ox-message">${tr('boardView.openingExplorer.loadingTheDatabase', { value: state.database === 'masters' ? tr('boardView.openingExplorer.masters') : 'Lichess' })}</p>`;
  if (state.remote.moves.length === 0) return `<p class="ox-message">${tr('boardView.openingExplorer.noGamesInThisDatabase')}</p>`;
  const total = state.remote.white + state.remote.draws + state.remote.black;
  return `<div class="ox-remote-summary"><span>${tr('boardView.openingExplorer.gamesWhiteDrawsBlack', { value: formatNumber(total), value2: pct(state.remote.white, total), value3: pct(state.remote.draws, total), value4: pct(state.remote.black, total) })}</span>${state.remote.cached ? `<small>${tr('boardView.openingExplorer.cached')}</small>` : ''}</div><div class="ox-move-list">${state.remote.moves.map(remoteMove).join('')}</div>`;
}

/** Pure markup for the explorer panel; the class below owns only its request lifecycle. */
export function renderOpeningExplorer(state: OpeningExplorerRenderState): string {
  const tab = (database: ExplorerDatabase, label: string) => `<button class="ox-tab" data-action="explorerDatabase" data-database="${database}" aria-pressed="${state.database === database}">${label}</button>`;
  return `<section class="opening-explorer" aria-label="${tr('boardView.openingExplorer.openingExplorer')}"><header class="ox-head"><div class="ox-tabs" role="group" aria-label="${tr('boardView.openingExplorer.explorerDatabase')}">${tab('masters', tr('boardView.openingExplorer.masters'))}${tab('lichess', 'Lichess')}</div><a class="ox-source" href="https://lichess.org/api#tag/Opening-Explorer" target="_blank" rel="noreferrer" title="${tr('boardView.openingExplorer.lichessOpeningExplorerAPI')}">${tr('boardView.openingExplorer.lichessData')}</a></header>${state.loading ? `<span class="ox-loading" role="status">${tr('boardView.openingExplorer.updating')}</span>` : ''}${bookSection(state.local, state.heldLocal)}<div class="ox-columns"><section${heldAttributes(state.heldLocal)}><h3>${tr('boardView.opening.yourGames')}</h3>${ownSection(state)}</section><section${heldAttributes(state.heldRemote)}><h3>${state.database === 'masters' ? tr('boardView.openingExplorer.mastersDatabase') : tr('boardView.openingExplorer.lichessDatabase')}</h3>${remoteSection(state)}</section></div><p class="ox-hint">${tr('boardView.openingExplorer.selectAMoveToPlayIt')}${state.online ? ` <button class="ox-online-off" data-action="explorerOffline">${tr('boardView.openingExplorer.onlineTurnOff')}</button>` : ''}</p></section>`;
}

interface Update {
  fen: string;
  open: boolean;
  tokenSaved: boolean;
  database?: ExplorerDatabase;
  /** The archived game on screen, if any; `null` when the position has no game behind it. */
  gameId?: string | null;
  /** Set where the panel shows by itself: nothing is sent to Lichess until the user turned it on. */
  online?: boolean;
}

export class OpeningExplorer {
  private fen = '';
  private gameId: string | null = null;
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
  private heldLocal = false;
  private heldRemote = false;
  private online: boolean | undefined;

  constructor(
    private readonly host: HTMLElement,
    private readonly source: AppSource,
    private readonly saveToken: (token: string) => Promise<boolean>,
    private readonly onReplies?: (fen: string, data: ArchiveExplorer) => void,
  ) {}

  update(input: Update): void {
    const database = input.database ?? this.database;
    const gameId = input.gameId === undefined ? this.gameId : input.gameId;
    const online = input.online === undefined ? this.online : input.online;
    const key = `${input.fen}|${input.open}|${database}|${input.tokenSaved}|${gameId ?? ''}|${online ?? ''}`;
    this.tokenSaved = input.tokenSaved;
    const sameGame = gameId === this.gameId;
    const sameDatabase = database === this.database;
    if (key === this.key) return;
    this.key = key;
    this.fen = input.fen;
    this.gameId = gameId;
    this.open = input.open;
    this.database = database;
    this.online = online;
    if (!this.open) {
      this.version += 1;
      this.host.innerHTML = '';
      this.local = null;
      this.remote = null;
      return;
    }
    // Emptying both lists on every move would make the panel jump: keep them until the answers come.
    if (!sameGame) this.local = null;
    if (!sameGame || !sameDatabase || online === false) this.remote = null;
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
        input.placeholder = tr('boardView.openingExplorer.tokenSaved');
      }
      this.update({ fen: this.fen, open: this.open, tokenSaved: true, database: this.database });
    }
  }

  private async load(): Promise<void> {
    const ticket = ++this.version;
    const fen = this.fen;
    const database = this.database;
    this.heldLocal = this.local !== null;
    this.heldRemote = this.remote !== null;
    this.localError = null;
    this.remoteError = null;
    this.loading = true;
    this.paint();
    const local = this.source.archiveOpeningExplorer?.(fen)
      ?? Promise.reject(new Error(tr('boardView.openingExplorer.theArchiveExplorerIsUnavailableIn')));
    const remote = this.online === false ? Promise.resolve(null) : this.source.openingExplorer?.(database, fen, this.gameId)
      ?? Promise.reject(new Error(tr('boardView.openingExplorer.theRemoteExplorerIsUnavailableIn')));
    void local.then((value) => {
      if (ticket !== this.version) return;
      this.local = value;
      this.heldLocal = false;
      this.paint();
    }).catch((error: unknown) => {
      if (ticket !== this.version) return;
      this.local = null;
      this.heldLocal = false;
      this.localError = localizeError(error);
      this.paint();
    });
    void remote.then((value) => {
      if (ticket !== this.version) return;
      this.remote = value;
      this.heldRemote = false;
      this.paint();
    }).catch((error: unknown) => {
      if (ticket !== this.version) return;
      this.remote = null;
      this.heldRemote = false;
      this.remoteError = localizeError(error);
      this.paint();
    });
    const [archive, explorer] = await Promise.allSettled([local, remote]);
    if (ticket !== this.version) return;
    this.loading = false;
    if (archive.status === 'fulfilled' && explorer.status === 'fulfilled' &&
        explorer.value?.database === 'lichess' && !explorer.value.requires_token) {
      this.onReplies?.(fen, { ...archive.value, cached_lichess: explorer.value });
    }
    this.paint();
  }

  private paint(): void {
    const scroll = this.host.firstElementChild?.scrollTop ?? 0;
    this.host.innerHTML = renderOpeningExplorer({
      local: this.local,
      remote: this.remote,
      localError: this.localError,
      remoteError: this.remoteError,
      loading: this.loading,
      database: this.database,
      tokenSaved: this.tokenSaved,
      heldLocal: this.heldLocal,
      heldRemote: this.heldRemote,
      online: this.online,
    });
    if (scroll) this.host.firstElementChild!.scrollTop = scroll;
  }
}
