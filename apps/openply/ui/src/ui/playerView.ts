import { PLATFORM_LABEL, type AppSource } from '../data/appTypes';
import type { Color } from '../data/types';
import { formatLibraryCount, formatPlayed, speedLabel } from '../logic/library';
import {
  buildOpponentPrep, PLAYER_OPENING_PLIES, PLAYER_SAMPLE_SIZE, readPlayerArchive, recurringPlayerPositions,
  type PlayerIdentity,
} from '../logic/player';
import { formatRoute, type Route } from '../logic/router';
import { accountKey, type AccountsModel } from '../state/accounts';
import { escapeHtml, icons } from './icons';
import { miniBoardClass, miniBoardInner } from './miniBoard';
import '../styles/player.css';

type Report = Awaited<ReturnType<typeof readPlayerArchive>>;
type Prep = ReturnType<typeof buildOpponentPrep>;

const COLORS = ['w', 'b'] as const;
const OUTCOMES = { win: 'Won', draw: 'Drew', loss: 'Lost', unfinished: 'Unfinished' } as const;

function colorLabel(color: Color): 'White' | 'Black' {
  return color === 'w' ? 'White' : 'Black';
}

function reviewHref(gameId: string, ply?: number): string {
  return formatRoute({ name: 'review', gameId, ply });
}

function resultsTable(rows: [label: string, counts: Report['headToHead']][], label: string): string {
  return `<table class="player-table"><thead><tr><th scope="col">${label}</th><th scope="col">Wins</th><th scope="col">Draws</th><th scope="col">Losses</th><th scope="col">Unfinished</th></tr></thead><tbody>
    ${rows.map(([name, counts]) => `<tr><th scope="row">${escapeHtml(name)}</th><td>${counts.win}</td><td>${counts.draw}</td><td>${counts.loss}</td><td>${counts.unfinished}</td></tr>`).join('')}
  </tbody></table>`;
}

function prepCard(prep: Prep, color: Color): string {
  const name = colorLabel(color);
  return `<div class="player-prep-card"><h3>Play ${name}</h3>
    ${prep.games === 0 ? '<p class="muted">No completed standard opening lines for this side.</p>' : `
      <p class="muted">${formatLibraryCount(prep.games)} · Most common opening sequences</p>
      <ul class="player-lines">${prep.lines.slice(0, 3).map((line) => `<li><strong>${escapeHtml(line.moves)}</strong><span>${line.games}</span></li>`).join('')}</ul>
    `}
    <button class="chip-btn" data-prepare="${color}" data-primary ${prep.games ? '' : 'disabled'}>Prepare as ${name}</button>
  </div>`;
}

export class PlayerView {
  private who: PlayerIdentity | null = null;
  private request: AbortController | null = null;
  private preps: Record<Color, Prep> | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly source: AppSource,
    private readonly accounts: AccountsModel,
    private readonly go: (route: Route) => void,
    private readonly onGamesChanged: () => void,
  ) {
    host.setAttribute('aria-labelledby', 'playerTitle');
    host.addEventListener('click', (event) => {
      const button = (event.target as Element).closest<HTMLButtonElement>('button[data-prepare], button[data-player-retry], button[data-player-sync]');
      if (!button || button.disabled) return;
      if (button.hasAttribute('data-player-retry')) this.refresh();
      if (button.hasAttribute('data-player-sync')) void this.syncPublicGames(button);
      const color = button.dataset['prepare'];
      if (color === 'w' || color === 'b') void this.prepare(color, button);
    });
  }

  setActive(who: PlayerIdentity | null): void {
    if (this.who?.platform === who?.platform && this.who?.username === who?.username) return;
    this.who = who;
    if (who) this.renderFrame(who);
    this.refresh();
    this.host.querySelector('.view-body')?.scrollTo(0, 0);
  }

  refresh(): void {
    this.request?.abort();
    this.preps = null;
    const who = this.who;
    if (!who) return;
    const request = new AbortController();
    this.request = request;
    this.body.innerHTML = '<p class="muted" role="status">Reading archived games…</p>';
    void this.load(who, request.signal);
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#playerTitle')?.focus({ preventScroll: true });
  }

  private get body(): HTMLElement {
    return this.host.querySelector<HTMLElement>('.player-content') as HTMLElement;
  }

  private renderFrame(who: PlayerIdentity): void {
    const publicSync = (who.platform === 'lichess' || who.platform === 'chesscom') && /^[A-Za-z0-9_-]{2,40}$/.test(who.username);
    this.host.innerHTML = `<header class="view-head player-head">
      <div>
        <a class="player-back" href="#/library">${icons.back(14)} Library</a>
        <h1 id="playerTitle" tabindex="-1">${escapeHtml(who.username)}</h1>
        <p class="muted">${escapeHtml(PLATFORM_LABEL[who.platform] ?? who.platform)}</p>
      </div>
      <div class="player-sync">
        ${publicSync
          ? `<button class="chip-btn" data-player-sync>${icons.retry(14)} Sync public games</button>`
          : `<a class="chip-btn" href="#/import">${icons.importIcon(14)} Import PGN</a>`}
        <p class="muted" data-player-sync-status aria-live="polite"></p>
      </div>
    </header><div class="view-body"><div class="player-content"></div></div>`;
  }

  private async syncPublicGames(button: HTMLButtonElement): Promise<void> {
    const who = this.who;
    const status = this.host.querySelector<HTMLElement>('[data-player-sync-status]');
    if (!who || !status || (who.platform !== 'lichess' && who.platform !== 'chesscom')) return;
    if (this.accounts.isSyncing(who.platform, who.username)) {
      status.textContent = 'This player is already syncing.';
      return;
    }
    button.disabled = true;
    status.textContent = 'Syncing completed public games…';
    const result = await this.accounts.sync(who.platform, who.username);
    if (result && result.inserted + result.updated > 0) this.onGamesChanged();
    if (this.who !== who) return;
    button.disabled = false;
    if (result) {
      status.textContent = result.inserted + result.updated
        ? `${formatLibraryCount(result.inserted)} added · ${result.updated} updated`
        : 'No new games found.';
      this.refresh();
    } else {
      const completed = this.accounts.state.results[accountKey(who.platform, who.username)];
      status.textContent = completed && 'error' in completed ? completed.error : 'Public games could not be synced.';
    }
  }

  private async load(who: PlayerIdentity, signal: AbortSignal): Promise<void> {
    try {
      const report = await readPlayerArchive(this.source, who, signal);
      if (!signal.aborted) this.renderReport(who, report);
    } catch (error) {
      if (signal.aborted) return;
      this.body.innerHTML = `<section class="state-card" role="alert"><h2>Player games could not be read</h2>
        <p>${escapeHtml(error instanceof Error ? error.message : String(error))}</p>
        <button class="chip-btn" data-player-retry>Try again</button></section>`;
    }
  }

  private renderReport(who: PlayerIdentity, report: Report): void {
    if (!report.games.length) {
      this.body.innerHTML = '<section class="state-card"><h2>No archived games</h2><p class="muted">Import games for this player to see their record and prepare opening drills.</p></section>';
      return;
    }
    const title = this.host.querySelector<HTMLElement>('#playerTitle');
    if (title && report.player?.name) title.textContent = report.player.name;
    const preps = { w: buildOpponentPrep(report.sample, who, 'w'), b: buildOpponentPrep(report.sample, who, 'b') };
    this.preps = preps;
    const positions = recurringPlayerPositions(report.sample, who).slice(0, 4);
    const headToHeadTotal = Object.values(report.headToHead).reduce((total, count) => total + count, 0);
    const openings = COLORS.flatMap((color) => report.openings.filter((line) => line.color === color).slice(0, 6));
    this.body.innerHTML = `
      <section class="player-panel">
        <h2>Head-to-head</h2>
        ${headToHeadTotal
          ? resultsTable([['Your record', report.headToHead]], 'Against this player')
          : '<p class="muted">No archived games between you and this player. The archive uses your linked owner accounts and game ownership overrides.</p>'}
      </section>
      <section class="player-panel">
        <div class="player-section-head"><h2>Player record</h2><span class="muted">${formatLibraryCount(report.games.length)}</span></div>
        <div class="player-records">
          <div class="player-table-wrap">${resultsTable(COLORS.map((color) => [colorLabel(color), report.colors[color]]), 'Colour')}</div>
          <div class="player-table-wrap">${resultsTable(report.speeds.map(([speed, record]) => [speed === 'unknown' ? 'Unknown' : speedLabel(speed), record]), 'Speed')}</div>
        </div>
        <h3>Recent form</h3>
        ${report.recent.length ? `<ul class="player-form" aria-label="Recent form, newest first">${report.recent.map(({ row, outcome }) => `
          <li><a href="${reviewHref(row.id)}" data-outcome="${outcome}" title="${OUTCOMES[outcome]} · ${escapeHtml(formatPlayed(row.started_at))}" aria-label="${OUTCOMES[outcome]} on ${escapeHtml(formatPlayed(row.started_at))}">${OUTCOMES[outcome][0]}</a></li>`).join('')}</ul>`
          : '<p class="muted">No dated, completed games.</p>'}
      </section>
      <section class="player-panel">
        <h2>Opening repertoire</h2>
        ${openings.length ? `<table class="player-table player-opening-table"><thead><tr><th scope="col">Opening</th><th scope="col">Colour</th><th scope="col">Games</th><th scope="col">Example</th></tr></thead><tbody>
          ${openings.map((line) => `<tr><th scope="row"><a href="${formatRoute({ name: 'opening', opening: line.name })}" title="Your own record in this opening">${escapeHtml(line.name)}</a></th><td>${colorLabel(line.color)}</td><td>${line.games}</td><td><a href="${reviewHref(line.exampleId)}" aria-label="${escapeHtml(`Example game: ${line.name} as ${colorLabel(line.color)}`)}">Review</a></td></tr>`).join('')}
        </tbody></table>` : '<p class="muted">No archived opening names for this player.</p>'}
      </section>
      <section class="player-panel">
        <h2>Recurring opening positions</h2>
        ${positions.length ? `<ul class="player-positions">${positions.map((entry) => {
          const orientation = entry.color === 'w' ? 'white' : 'black';
          return `<li><a href="${reviewHref(entry.id, entry.ply)}"><div class="${miniBoardClass(orientation)}" aria-hidden="true">${miniBoardInner({ fen: entry.fen, orientation })}</div>
            <strong>${formatLibraryCount(entry.games)} · ${colorLabel(entry.color)} to move</strong>
            <span class="muted">${entry.replies.slice(0, 3).map((reply) => `${escapeHtml(reply.san)} (${reply.games})`).join(' · ')}</span>
            <span class="player-example-label">Review position</span></a></li>`;
        }).join('')}</ul>` : '<p class="muted">No recurring positions in the opening sample.</p>'}
      </section>
      <section class="player-panel">
        <h2>Prepare against this player</h2>
        <p class="muted">For use before or after a game. Practice plays replies from completed archived games, weighted by how often this player made them. Your drill uses the most common recorded response on your turns.</p>
        <p class="muted">Opening sample includes the first ${PLAYER_OPENING_PLIES} plies of up to ${PLAYER_SAMPLE_SIZE} recent games.${report.readFailures ? ` ${formatLibraryCount(report.readFailures)} could not be read.` : ''}</p>
        <fieldset class="player-prep" aria-label="Your colour in the preparation drill">${COLORS.map((color) => prepCard(preps[color], color)).join('')}</fieldset>
        <p class="player-prepare-message" aria-live="polite"></p>
      </section>
      <section class="player-panel">
        <h2>Example games</h2>
        <ul class="player-games">${report.games.slice(0, 8).map(({ row, outcome }) => `<li><a href="${reviewHref(row.id)}">
          <strong>${escapeHtml(row.title)}</strong><span class="muted">${[OUTCOMES[outcome], speedLabel(row.speed), formatPlayed(row.started_at)].filter(Boolean).map(escapeHtml).join(' · ')}</span>
        </a></li>`).join('')}</ul>
      </section>`;
  }

  private async prepare(color: Color, button: HTMLButtonElement): Promise<void> {
    const who = this.who;
    const prep = this.preps?.[color];
    const signal = this.request?.signal;
    const field = this.body.querySelector<HTMLFieldSetElement>('fieldset');
    const status = this.body.querySelector<HTMLElement>('.player-prepare-message');
    if (!who || !prep?.games || !field || !status) return;
    field.disabled = true;
    status.textContent = 'Saving the preparation drill…';
    try {
      const name = `vs ${who.username.toLowerCase()} (${PLATFORM_LABEL[who.platform]}) · ${colorLabel(color)}`;
      const repertoire = await this.source.practiceImportRepertoire(name, color, prep.pgn, PLAYER_OPENING_PLIES);
      if (signal?.aborted) return;
      if (repertoire.positions.length === 0) throw new Error('No opening lines could be saved.');
      this.go({ name: 'train', section: 'practice', repertoireId: repertoire.id });
    } catch (error) {
      if (signal?.aborted) return;
      status.textContent = error instanceof Error ? error.message : String(error);
    } finally {
      field.disabled = false;
      if (!signal?.aborted) button.focus();
    }
  }
}
