import { localizeError } from '../i18n/errors';
import { formatPercentValue, t as tr, tn } from '../i18n';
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
const OUTCOMES = { get win() { return tr('insights.won'); }, get draw() { return tr('insights.drew'); }, get loss() { return tr('insights.lost'); }, get unfinished() { return tr('boardView.player.unfinished'); } } as const;

function colorLabel(color: Color): string {
  return color === 'w' ? tr('summary.white') : tr('summary.black');
}

function pct(score: number | null): string {
  return score == null || Number.isNaN(score) ? '–' : formatPercentValue(Math.round(score * 100));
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
  return `<table class="player-table"><thead><tr><th scope="col">${label}</th><th scope="col">${tr('insights.gamesHeading')}</th><th scope="col">${tr('boardView.player.wins')}</th><th scope="col">${tr('boardView.player.draws')}</th><th scope="col">${tr('boardView.player.losses')}</th><th scope="col">${tr('insights.scoreHeading')}</th></tr></thead><tbody>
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
    this.body.innerHTML = `<p class="muted" role="status">${tr('boardView.opening.readingYourGamesInThisOpening')}</p>`;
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
        <a class="player-back" href="#/library">${tr('boardView.player.library', { value: icons.back(14) })}</a>
        ${parents.length ? `<nav class="opening-crumbs" aria-label="${tr('boardView.opening.broaderOpenings')}"><ol>${parents.map((p) => `<li><a href="${openingHref(p)}">${escapeHtml(p.slice(p.lastIndexOf(p.includes(',') ? ',' : ':') + 1).trim() || p)}</a></li>`).join('')}</ol></nav>` : ''}
        <h1 id="openingTitle" tabindex="-1">${escapeHtml(key)}</h1>
        <p class="muted" data-opening-sub>${tr('boardView.opening.yourOpeningProfile')}</p>
      </div>
    </header><div class="view-body"><div class="player-content"></div></div>`;
  }

  private async load(key: string, signal: AbortSignal): Promise<void> {
    try {
      const report = await readOpeningArchive(this.source, key, this.accounts.names(), signal);
      if (!signal.aborted) this.renderReport(report);
    } catch (error) {
      if (signal.aborted) return;
      this.body.innerHTML = `<section class="state-card" role="alert"><h2>${tr('boardView.opening.gamesInThisOpeningCouldNot')}</h2>
        <p>${escapeHtml(localizeError(error))}</p>
        <button class="chip-btn" data-opening-retry>${tr('insights.tryAgain')}</button></section>`;
    }
  }

  private renderReport(report: Report): void {
    this.report = report;
    const title = this.host.querySelector<HTMLElement>('#openingTitle');
    if (title) title.textContent = report.name;
    const sub = this.host.querySelector<HTMLElement>('[data-opening-sub]');
    if (sub) sub.textContent = report.ecos.length ? tr('boardView.opening.yourOpeningProfileMore', { value: report.ecos.join(', ') }) : tr('boardView.opening.yourOpeningProfile');
    if (!report.games.length) {
      const others = report.notYours
        ? tn('boardView.opening.other', report.notYours)
        : ` ${tr('boardView.opening.importOrSyncGamesToBuild')}`;
      this.body.innerHTML = `<section class="state-card"><h2>${tr('boardView.opening.youHaveNoGamesInThis')}</h2><p class="muted">${escapeHtml(others)}</p></section>`;
      return;
    }
    const played = COLORS.filter((color) => recordGames(report.colors[color]) > 0);
    const positions = recurringOpeningPositions(report.sample).slice(0, 6);
    const book = openingBookPosition(report.sample, report.name);
    const accuracy = played
      .map((color) => report.accuracy[color] != null ? `${colorLabel(color)} ${formatPercentValue(report.accuracy[color]!, 1)}` : '')
      .filter(Boolean)
      .join(' · ');
    this.body.innerHTML = `
      <section class="player-panel">
        <div class="player-section-head"><h2>${tr('boardView.player.yourRecord')}</h2><span class="muted">${formatLibraryCount(report.games.length)}</span></div>
        <div class="opening-score" aria-label="${tr('boardView.opening.score', { value: pct(recordScore(report.total)) })}"><b>${pct(recordScore(report.total))}</b><span class="muted">${tr('boardView.opening.record', { wins: report.total.win, draws: report.total.draw, losses: report.total.loss })}${accuracy ? ` ${tr('boardView.opening.accuracy', { value: escapeHtml(accuracy) })}` : ''}</span></div>
        <div class="player-records">
          <div class="player-table-wrap">${recordTable(played.map((color) => [tr('boardView.opening.as', { value: colorLabel(color) }), report.colors[color]]), tr('insights.colour'))}</div>
          <div class="player-table-wrap">${recordTable(report.speeds.map(([speed, record]) => [escapeHtml(speed === 'unknown' ? tr('boardView.player.unknown') : speedLabel(speed)), record]), tr('insights.speed'))}</div>
        </div>
        <h3>${tr('boardView.player.recentForm')}</h3>
        ${report.recent.length ? `<ul class="player-form" aria-label="${tr('boardView.player.recentFormNewestFirst')}">${report.recent.map(({ row, outcome }) => `
          <li><a href="${formatRoute({ name: 'review', gameId: row.id })}" data-outcome="${outcome}" title="${OUTCOMES[outcome]} · ${escapeHtml(formatPlayed(row.started_at))}" aria-label="${tr('boardView.player.on', { value: OUTCOMES[outcome], value2: escapeHtml(formatPlayed(row.started_at)) })}">${OUTCOMES[outcome][0]}</a></li>`).join('')}</ul>`
          : `<p class="muted">${tr('boardView.player.noDatedCompletedGames')}</p>`}
        ${report.notYours ? `<p class="muted">${tn('boardView.opening.notCounted', report.notYours)}</p>` : ''}
      </section>
      ${report.variations.length > 1 ? `<section class="player-panel">
        <h2>${tr('boardView.opening.linesYouReached')}</h2>
        <div class="player-table-wrap"><table class="player-table player-opening-table"><thead><tr><th scope="col">${tr('boardView.opening.line')}</th><th scope="col">ECO</th><th scope="col">${tr('insights.gamesHeading')}</th><th scope="col">${tr('insights.record')}</th><th scope="col">${tr('insights.scoreHeading')}</th></tr></thead><tbody>
          ${report.variations.map((v) => `<tr><th scope="row"><a href="${openingHref(v.name)}">${escapeHtml(v.name)}</a></th><td>${escapeHtml(v.eco ?? '–')}</td><td>${v.games}</td><td>${v.record.win}-${v.record.draw}-${v.record.loss}</td><td>${pct(recordScore(v.record))}</td></tr>`).join('')}
        </tbody></table></div>
      </section>` : ''}
      <section class="player-panel">
        <h2>${tr('boardView.opening.yourRecurringDecisions')}</h2>
        <p class="muted">${tr('boardView.opening.positionsFromTheFirstPliesWhere', { value: OPENING_PROFILE_PLIES })}</p>
        ${positions.length ? `<ul class="player-positions">${positions.map((entry) => {
          const orientation = entry.color === 'w' ? 'white' : 'black';
          return `<li><a href="${formatRoute({ name: 'review', gameId: entry.id, ply: entry.ply })}"><div class="${miniBoardClass(orientation)}" aria-hidden="true">${miniBoardInner({ fen: entry.fen, orientation })}</div>
            <strong>${tr('boardView.player.toMove', { value: formatLibraryCount(entry.games), value2: colorLabel(entry.color) })}</strong>
            <span class="muted">${entry.replies.slice(0, 3).map((reply) => `${escapeHtml(reply.san)} ${reply.games}× (${pct(reply.score)})`).join(' · ')}</span>
            <span class="player-example-label">${tr('boardView.player.reviewPosition')}</span></a></li>`;
        }).join('')}</ul>` : `<p class="muted">${tr('boardView.opening.noPositionInTheSampleCame')}</p>`}
        <p class="muted">${tr('boardView.opening.moveStatisticsUseUpToOf', { value: OPENING_SAMPLE_SIZE, value2: report.readFailures ? ` ${tr('boardView.player.couldNotBeRead', { value: formatLibraryCount(report.readFailures) })}` : '' })}</p>
      </section>
      <section class="player-panel">
        <h2>${tr('boardView.opening.workOnThisOpening')}</h2>
        <div class="opening-actions">
          ${played.map((color) => `<button class="chip-btn" data-opening-train="${color}" data-primary>${tr('boardView.opening.trainAs', { value: colorLabel(color) })}</button>`).join('')}
          ${book ? `<a class="chip-btn" href="${formatRoute({ name: 'analysis', fen: book.fen, sourceGameId: book.gameId, sourcePly: book.ply })}">${tr('boardView.opening.exploreTheBookPosition', { value: icons.analysis(14) })}</a>` : ''}
        </div>
        <p class="muted">${tr('boardView.opening.trainingBuildsTodaySSessionFrom')}</p>
      </section>
      ${report.opponents.length ? `<section class="player-panel">
        <h2>${tr('boardView.opening.opponentsYouMetHereMost')}</h2>
        <div class="player-table-wrap"><table class="player-table"><thead><tr><th scope="col">${tr('settings.opponent')}</th><th scope="col">${tr('insights.gamesHeading')}</th><th scope="col">${tr('insights.record')}</th><th scope="col">${tr('insights.scoreHeading')}</th></tr></thead><tbody>
          ${report.opponents.map((o) => `<tr><th scope="row"><a href="${formatRoute({ name: 'player', platform: o.platform, username: o.name })}">${escapeHtml(o.name)}</a></th><td>${o.games}</td><td>${o.record.win}-${o.record.draw}-${o.record.loss}</td><td>${pct(recordScore(o.record))}</td></tr>`).join('')}
        </tbody></table></div>
      </section>` : ''}
      <section class="player-panel">
        <h2>${tr('boardView.opening.yourGames')}</h2>
        <ul class="player-games">${report.games.slice(0, 10).map(({ row, outcome, color, opponent, name }) => `<li><a href="${formatRoute({ name: 'review', gameId: row.id })}">
          <strong>${escapeHtml(opponent ? tr('boardView.opening.vs', { value: opponent }) : row.title)}</strong><span class="muted">${[OUTCOMES[outcome], tr('boardView.opening.asMore', { value: colorLabel(color) }), name !== report.name ? name : '', speedLabel(row.speed), formatPlayed(row.started_at)].filter(Boolean).map(escapeHtml).join(' · ')}</span>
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
