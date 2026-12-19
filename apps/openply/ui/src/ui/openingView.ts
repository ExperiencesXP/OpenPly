import type { AppSource } from '../data/appTypes';
import type { Color } from '../data/types';
import { formatLibraryCount, formatPlayed, speedLabel } from '../logic/library';
import {
  OPENING_PROFILE_PLIES, OPENING_SAMPLE_SIZE, openingBookPosition, readOpeningArchive, recordGames, recordScore,
  recurringOpeningPositions, type OpeningRecord,
} from '../logic/openingProfile';
import { formatRoute, type Route } from '../logic/router';
import { focusToday } from '../logic/trainingToday';
import type { AccountsModel } from '../state/accounts';
import { escapeHtml, icons } from './icons';
import { miniBoardClass, miniBoardInner } from './miniBoard';
import '../styles/player.css';

type Report = Awaited<ReturnType<typeof readOpeningArchive>>;

const COLORS = ['w', 'b'] as const;
const OUTCOMES = { win: 'Won', draw: 'Drew', loss: 'Lost', unfinished: 'Unfinished' } as const;

function colorLabel(color: Color): 'White' | 'Black' {
  return color === 'w' ? 'White' : 'Black';
}

function pct(score: number | null): string {
  return score == null || Number.isNaN(score) ? '–' : `${Math.round(score * 100)}%`;
}

export function openingHref(name: string): string {
  return formatRoute({ name: 'opening', opening: name });
}

/**
 * The broader openings a name sits under, broadest first:
 * `"Sicilian Defense: Najdorf Variation, English Attack"` -> family, then the Najdorf.
 */
export function openingParents(name: string): string[] {
  const at = name.indexOf(':');
  if (at < 0) return [];
  const parents = [name.slice(0, at).trim()];
  let comma = name.indexOf(',', at);
  while (comma > 0) {
    parents.push(name.slice(0, comma).trim());
    comma = name.indexOf(',', comma + 1);
  }
  return parents.filter((p) => p && p !== name.trim());
}

function recordTable(rows: [label: string, record: OpeningRecord][], label: string): string {
  return `<table class="player-table"><thead><tr><th scope="col">${label}</th><th scope="col">Games</th><th scope="col">Wins</th><th scope="col">Draws</th><th scope="col">Losses</th><th scope="col">Score</th></tr></thead><tbody>
    ${rows.map(([name, r]) => `<tr><th scope="row">${name}</th><td>${recordGames(r)}</td><td>${r.win}</td><td>${r.draw}</td><td>${r.loss}</td><td>${pct(recordScore(r))}</td></tr>`).join('')}
  </tbody></table>`;
}

export class OpeningView {
  private key: string | null = null;
  private request: AbortController | null = null;
  private report: Report | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly source: AppSource,
    private readonly accounts: AccountsModel,
    private readonly go: (route: Route) => void,
  ) {
    host.setAttribute('aria-labelledby', 'openingTitle');
    host.addEventListener('click', (event) => {
      const button = (event.target as Element).closest<HTMLButtonElement>('button[data-opening-train], button[data-opening-retry]');
      if (!button || button.disabled) return;
      if (button.hasAttribute('data-opening-retry')) this.refresh();
      const color = button.dataset['openingTrain'];
      if (color === 'w' || color === 'b') this.train(color);
    });
  }

  setActive(key: string | null): void {
    if (this.key === key) return;
    this.key = key;
    if (key) this.renderFrame(key);
    this.refresh();
    this.host.querySelector('.view-body')?.scrollTo(0, 0);
  }

  refresh(): void {
    this.request?.abort();
    this.report = null;
    const key = this.key;
    if (!key) return;
    const request = new AbortController();
    this.request = request;
    this.body.innerHTML = '<p class="muted" role="status">Reading your games in this opening…</p>';
    void this.load(key, request.signal);
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#openingTitle')?.focus({ preventScroll: true });
  }

  private get body(): HTMLElement {
    return this.host.querySelector<HTMLElement>('.player-content') as HTMLElement;
  }

  private renderFrame(key: string): void {
    const parents = openingParents(key);
    this.host.innerHTML = `<header class="view-head player-head opening-head">
      <div>
        <a class="player-back" href="#/library">${icons.back(14)} Library</a>
        ${parents.length ? `<nav class="opening-crumbs" aria-label="Broader openings"><ol>${parents.map((p) => `<li><a href="${openingHref(p)}">${escapeHtml(p.slice(p.lastIndexOf(p.includes(',') ? ',' : ':') + 1).trim() || p)}</a></li>`).join('')}</ol></nav>` : ''}
        <h1 id="openingTitle" tabindex="-1">${escapeHtml(key)}</h1>
        <p class="muted" data-opening-sub>Your opening profile</p>
      </div>
    </header><div class="view-body"><div class="player-content"></div></div>`;
  }

  private async load(key: string, signal: AbortSignal): Promise<void> {
    try {
      const report = await readOpeningArchive(this.source, key, this.accounts.names(), signal);
      if (!signal.aborted) this.renderReport(report);
    } catch (error) {
      if (signal.aborted) return;
      this.body.innerHTML = `<section class="state-card" role="alert"><h2>Games in this opening could not be read</h2>
        <p>${escapeHtml(error instanceof Error ? error.message : String(error))}</p>
        <button class="chip-btn" data-opening-retry>Try again</button></section>`;
    }
  }

  private renderReport(report: Report): void {
    this.report = report;
    const title = this.host.querySelector<HTMLElement>('#openingTitle');
    if (title) title.textContent = report.name;
    const sub = this.host.querySelector<HTMLElement>('[data-opening-sub]');
    if (sub) sub.textContent = report.ecos.length ? `Your opening profile · ${report.ecos.join(', ')}` : 'Your opening profile';
    if (!report.games.length) {
      const others = report.notYours
        ? ` ${formatLibraryCount(report.notYours)} in this opening ${report.notYours === 1 ? 'is' : 'are'} archived, but none is marked as yours. Link your accounts in Settings or set the owner side on a game.`
        : ' Import or sync games to build a profile.';
      this.body.innerHTML = `<section class="state-card"><h2>You have no games in this opening</h2><p class="muted">${escapeHtml(others)}</p></section>`;
      return;
    }
    const played = COLORS.filter((color) => recordGames(report.colors[color]) > 0);
    const positions = recurringOpeningPositions(report.sample).slice(0, 6);
    const book = openingBookPosition(report.sample, report.name);
    const accuracy = played
      .map((color) => report.accuracy[color] != null ? `${colorLabel(color)} ${report.accuracy[color]!.toFixed(1)}%` : '')
      .filter(Boolean)
      .join(' · ');
    this.body.innerHTML = `
      <section class="player-panel">
        <div class="player-section-head"><h2>Your record</h2><span class="muted">${formatLibraryCount(report.games.length)}</span></div>
        <div class="opening-score" aria-label="Score ${pct(recordScore(report.total))}"><b>${pct(recordScore(report.total))}</b><span class="muted">${report.total.win}W · ${report.total.draw}D · ${report.total.loss}L${accuracy ? ` · Accuracy ${escapeHtml(accuracy)}` : ''}</span></div>
        <div class="player-records">
          <div class="player-table-wrap">${recordTable(played.map((color) => [`As ${colorLabel(color)}`, report.colors[color]]), 'Colour')}</div>
          <div class="player-table-wrap">${recordTable(report.speeds.map(([speed, record]) => [escapeHtml(speed === 'unknown' ? 'Unknown' : speedLabel(speed)), record]), 'Speed')}</div>
        </div>
        <h3>Recent form</h3>
        ${report.recent.length ? `<ul class="player-form" aria-label="Recent form, newest first">${report.recent.map(({ row, outcome }) => `
          <li><a href="${formatRoute({ name: 'review', gameId: row.id })}" data-outcome="${outcome}" title="${OUTCOMES[outcome]} · ${escapeHtml(formatPlayed(row.started_at))}" aria-label="${OUTCOMES[outcome]} on ${escapeHtml(formatPlayed(row.started_at))}">${OUTCOMES[outcome][0]}</a></li>`).join('')}</ul>`
          : '<p class="muted">No dated, completed games.</p>'}
        ${report.notYours ? `<p class="muted">${formatLibraryCount(report.notYours)} in this opening ${report.notYours === 1 ? 'is' : 'are'} not counted because ${report.notYours === 1 ? 'it is' : 'they are'} not marked as yours.</p>` : ''}
      </section>
      ${report.variations.length > 1 ? `<section class="player-panel">
        <h2>Lines you reached</h2>
        <div class="player-table-wrap"><table class="player-table player-opening-table"><thead><tr><th scope="col">Line</th><th scope="col">ECO</th><th scope="col">Games</th><th scope="col">Record</th><th scope="col">Score</th></tr></thead><tbody>
          ${report.variations.map((v) => `<tr><th scope="row"><a href="${openingHref(v.name)}">${escapeHtml(v.name)}</a></th><td>${escapeHtml(v.eco ?? '–')}</td><td>${v.games}</td><td>${v.record.win}-${v.record.draw}-${v.record.loss}</td><td>${pct(recordScore(v.record))}</td></tr>`).join('')}
        </tbody></table></div>
      </section>` : ''}
      <section class="player-panel">
        <h2>Your recurring decisions</h2>
        <p class="muted">Positions from the first ${OPENING_PROFILE_PLIES} plies where it was your move more than once, with what you played and your score after it. Positions where you have varied come first.</p>
        ${positions.length ? `<ul class="player-positions">${positions.map((entry) => {
          const orientation = entry.color === 'w' ? 'white' : 'black';
          return `<li><a href="${formatRoute({ name: 'review', gameId: entry.id, ply: entry.ply })}"><div class="${miniBoardClass(orientation)}" aria-hidden="true">${miniBoardInner({ fen: entry.fen, orientation })}</div>
            <strong>${formatLibraryCount(entry.games)} · ${colorLabel(entry.color)} to move</strong>
            <span class="muted">${entry.replies.slice(0, 3).map((reply) => `${escapeHtml(reply.san)} ${reply.games}× (${pct(reply.score)})`).join(' · ')}</span>
            <span class="player-example-label">Review position</span></a></li>`;
        }).join('')}</ul>` : '<p class="muted">No position in the sample came up twice with you to move.</p>'}
        <p class="muted">Move statistics use up to ${OPENING_SAMPLE_SIZE} of your newest games in this opening.${report.readFailures ? ` ${formatLibraryCount(report.readFailures)} could not be read.` : ''}</p>
      </section>
      <section class="player-panel">
        <h2>Work on this opening</h2>
        <div class="opening-actions">
          ${played.map((color) => `<button class="chip-btn" data-opening-train="${color}" data-primary>Train as ${colorLabel(color)}</button>`).join('')}
          ${book ? `<a class="chip-btn" href="${formatRoute({ name: 'analysis', fen: book.fen, sourceGameId: book.gameId, sourcePly: book.ply })}">${icons.analysis(14)} Explore the book position</a>` : ''}
        </div>
        <p class="muted">Training builds today's session from your games in this opening.</p>
      </section>
      ${report.opponents.length ? `<section class="player-panel">
        <h2>Opponents you met here most</h2>
        <div class="player-table-wrap"><table class="player-table"><thead><tr><th scope="col">Opponent</th><th scope="col">Games</th><th scope="col">Record</th><th scope="col">Score</th></tr></thead><tbody>
          ${report.opponents.map((o) => `<tr><th scope="row"><a href="${formatRoute({ name: 'player', platform: o.platform, username: o.name })}">${escapeHtml(o.name)}</a></th><td>${o.games}</td><td>${o.record.win}-${o.record.draw}-${o.record.loss}</td><td>${pct(recordScore(o.record))}</td></tr>`).join('')}
        </tbody></table></div>
      </section>` : ''}
      <section class="player-panel">
        <h2>Your games</h2>
        <ul class="player-games">${report.games.slice(0, 10).map(({ row, outcome, color, opponent, name }) => `<li><a href="${formatRoute({ name: 'review', gameId: row.id })}">
          <strong>${escapeHtml(opponent ? `vs ${opponent}` : row.title)}</strong><span class="muted">${[OUTCOMES[outcome], `as ${colorLabel(color)}`, name !== report.name ? name : '', speedLabel(row.speed), formatPlayed(row.started_at)].filter(Boolean).map(escapeHtml).join(' · ')}</span>
        </a></li>`).join('')}</ul>
      </section>`;
  }

  private train(color: Color): void {
    const report = this.report;
    if (!report) return;
    // Today's session draws from the first few games: put the ones that went wrong first.
    const rank = { loss: 0, draw: 1, unfinished: 2, win: 3 } as const;
    const gameIds = report.games
      .filter((g) => g.color === color)
      .sort((a, b) => rank[a.outcome] - rank[b.outcome])
      .map((g) => g.row.id);
    if (!gameIds.length) return;
    focusToday({ title: report.name, color, phase: 'opening', gameIds });
    this.go({ name: 'train', section: 'today' });
  }
}
