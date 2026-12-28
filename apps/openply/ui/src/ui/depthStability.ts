import { localizeError } from '../i18n/errors';
import { t as tr } from '../i18n';
import type { AppSource } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { Color, Game, MoveClass, PositionEvaluation, ReviewSettings } from '../data/types';
import type { AnalysisNode } from '../logic/analysisTree';
import { makeBranchFeedback } from '../logic/branch';
import {
  PASS_ORDER,
  buildStability,
  isDepthSensitive,
  passDepths,
  type PassId,
  type PassSample,
  type PositionStability,
  type StabilityStatus,
} from '../logic/depthStability';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { classLabel } from './format';
import { classBadge, escapeHtml, icons } from './icons';

/** The game the grader and coach templates need; the analysis board has no players or clock. */
function boardGame(rootFen: string): Game {
  const nobody = { name: tr('nav.analysis'), rating: null, title: null };
  return {
    id: 'analysis-board',
    platform: 'unknown',
    external_id: null,
    url: null,
    white: nobody,
    black: nobody,
    user_color: null,
    result: '*',
    termination: null,
    time_control: { raw: '-', initial_ms: 0, increment_ms: 0, delay_ms: 0, delay_kind: 'none', periods: [], daily_seconds_per_move: null, speed: null, speed_origin: 'derived' },
    rated: null,
    started_at: null,
    initial_fen: rootFen,
    moves: [],
    opening: null,
  };
}

/** "12. Nf3" for White, "12... Nf6" for Black. */
function moveLabel(rootFen: string, node: AnalysisNode): string {
  if (!node.ply) return tr('summary.startPosition');
  const parts = rootFen.split(' ');
  const rootBlack = parts[1] === 'b';
  const rootMove = Math.max(1, Number(parts[5]) || 1);
  const offset = (rootBlack ? 1 : 0) + node.ply - 1;
  const number = rootMove + Math.floor(offset / 2);
  return offset % 2 === 0 ? `${number}. ${node.san}` : `${number}... ${node.san}`;
}

function makeSample(
  node: AnalysisNode,
  pass: PassId,
  depth: number,
  evaluation: PositionEvaluation | null,
  grade: MoveClass | null,
): PassSample {
  const line = evaluation?.lines[0] ?? null;
  const bestUci = line?.uci || null;
  const bestSan = bestUci ? playUci(node.fen, bestUci)?.move.san ?? null : null;
  const side: Color = node.fen.split(' ')[1] === 'b' ? 'b' : 'w';
  const whiteScore = line ? toWhitePov(line.score, side) : null;
  return { pass, depth, evaluation: evaluation ?? null, bestUci, bestSan, whiteScore, grade: grade ?? null };
}

const PASS_LABEL: Record<PassId, string> = { get fast() { return tr('settings.fastLabel'); }, get deep() { return tr('settings.deepLabel'); }, get maximum() { return tr('settings.maximumLabel'); } };

const SENSITIVE_LABEL: Record<string, string> = {
  get changing() { return tr('boardView.depthStability.stillChanging'); },
  get stabilized_deepest() { return tr('boardView.depthStability.stabilizedAtDeepest'); },
};

export interface DepthStabilityDeps {
  source: AppSource;
  getSettings(): ReviewSettings;
  /** Root -> current. */
  currentLine(): AnalysisNode[];
  currentNode(): AnalysisNode;
  rootFen(): string;
  toast(message: string): void;
  /** Node id -> status for the move list, for every node in the current line. */
  onMarkers(markers: Map<string, StabilityStatus>): void;
  onNavigate(nodeId: string): void;
}

/**
 * The depth-stability panel: runs the fast/deep/maximum passes over the current position or the
 * whole current line, and shows where the verdict is still moving between passes. Sequential and
 * cached, so it never blocks normal analysis beyond one pool slot at a time.
 */
export class DepthStabilityPanel {
  private readonly results = new Map<string, PositionStability>();
  private readonly cache = new Map<string, Map<number, PositionEvaluation>>();
  private running = false;
  private cancelled = false;
  private progress = { done: 0, total: 0 };
  private engineMissing = false;
  private readonly clickHandler = (e: Event) => this.click(e);

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: DepthStabilityDeps,
  ) {
    this.host.addEventListener('click', this.clickHandler);
  }

  show(): void {
    this.host.hidden = false;
    this.render();
  }

  hide(): void {
    this.host.hidden = true;
  }

  toggle(): void {
    if (this.host.hidden) this.show();
    else this.hide();
  }

  /** Keep the current-position table in step with the tree; touches only this panel's DOM. */
  refresh(): void {
    if (this.host.hidden) return;
    this.render();
  }

  /** Drop cached samples and results (tree reset). */
  clear(): void {
    this.cancelled = true;
    this.cache.clear();
    this.results.clear();
    this.engineMissing = false;
    this.deps.onMarkers(new Map());
  }

  destroy(): void {
    this.cancelled = true;
    this.host.removeEventListener('click', this.clickHandler);
    this.host.replaceChildren();
    this.host.hidden = true;
  }

  /* ------------------------------------------------------------------- run */

  private analyseCall(): ((fen: string, depth: number) => Promise<PositionEvaluation>) | null {
    const source = this.deps.source;
    const exact = source.analysePositionExact;
    if (exact) return (fen, depth) => exact.call(source, fen, depth);
    const bounded = source.analysePosition;
    if (bounded) return (fen, depth) => bounded.call(source, fen, depth);
    return null;
  }

  private async run(nodes: AnalysisNode[]): Promise<void> {
    if (this.running) return;
    if (!this.analyseCall()) {
      this.engineMissing = true;
      this.render();
      return;
    }
    this.engineMissing = false;
    this.running = true;
    this.cancelled = false;
    this.progress = { done: 0, total: nodes.length };
    this.render();
    for (const node of nodes) {
      if (this.cancelled) break;
      const stability = await this.computeNode(node);
      if (stability) {
        this.results.set(node.id, stability);
        this.progress.done += 1;
        this.deps.onMarkers(this.markerMap());
        this.render();
      }
      if (this.cancelled) break;
    }
    this.running = false;
    this.render();
  }

  /** All three passes for one node, then its stability. Null when cancelled mid-node. */
  private async computeNode(node: AnalysisNode): Promise<PositionStability | null> {
    const depths = passDepths(this.deps.getSettings());
    const evals: (PositionEvaluation | null)[] = [];
    for (const pass of PASS_ORDER) {
      evals.push(await this.fetchEval(node.fen, depths[pass]));
      if (this.cancelled) return null;
    }
    const samples: PassSample[] = [];
    for (const [i, pass] of PASS_ORDER.entries()) {
      const depth = depths[pass];
      const evaluation = evals[i] ?? null;
      const grade = await this.gradeFor(node, depth, evaluation);
      if (this.cancelled) return null;
      samples.push(makeSample(node, pass, depth, evaluation, grade));
    }
    return buildStability(node.fen, samples);
  }

  /** One (fen, depth) evaluation, cached forever; a cached pair is never re-run. */
  private async fetchEval(fen: string, depth: number): Promise<PositionEvaluation | null> {
    let at = this.cache.get(fen);
    if (!at) {
      at = new Map();
      this.cache.set(fen, at);
    }
    const hit = at.get(depth);
    if (hit) return hit;
    const call = this.analyseCall();
    if (!call) return null;
    try {
      const evaluation = await call(fen, depth);
      at.set(depth, evaluation);
      return evaluation;
    } catch (e) {
      this.deps.toast(tr('boardView.depthStability.couldNotAnalyse', { value: localizeError(e) }));
      return null;
    }
  }

  /** The grade of the move leading into `node`, from both sides of it at the same depth. */
  private async gradeFor(
    node: AnalysisNode,
    depth: number,
    after: PositionEvaluation | null,
  ): Promise<MoveClass | null> {
    if (!node.parent || !after) return null;
    const before = await this.fetchEval(node.parent.fen, depth);
    if (!before || this.cancelled) return null;
    const feedback = makeBranchFeedback({
      game: boardGame(this.deps.rootFen()),
      ply: node.ply,
      uci: node.uci,
      san: node.san,
      fenBefore: node.parent.fen,
      before,
      after,
    });
    return feedback.analysis?.class ?? null;
  }

  private markerMap(): Map<string, StabilityStatus> {
    const markers = new Map<string, StabilityStatus>();
    for (const node of this.deps.currentLine()) {
      markers.set(node.id, this.results.get(node.id)?.status ?? 'pending');
    }
    return markers;
  }

  /* ----------------------------------------------------------------- input */

  private click(e: Event): void {
    const target = e.target as HTMLElement;
    const nav = target.closest<HTMLElement>('[data-ds-nav]');
    if (nav) {
      this.deps.onNavigate(nav.dataset['dsNav'] as string);
      return;
    }
    switch (target.closest<HTMLElement>('[data-ds]')?.dataset['ds']) {
      case 'close':
        this.hide();
        return;
      case 'position':
        void this.run([this.deps.currentNode()]);
        return;
      case 'line':
        void this.run(this.deps.currentLine());
        return;
      case 'cancel':
        this.cancelled = true;
        return;
    }
  }

  /* ---------------------------------------------------------------- render */

  private render(): void {
    if (this.host.hidden) return;
    const settings = this.deps.getSettings();
    const depths = passDepths(settings);
    const node = this.deps.currentNode();
    const placeholder: PassSample[] = PASS_ORDER.map((pass) => ({
      pass,
      depth: depths[pass],
      evaluation: null,
      bestUci: null,
      bestSan: null,
      whiteScore: null,
      grade: null,
    }));
    const stability = this.results.get(node.id) ?? buildStability(node.fen, placeholder);

    const actions = this.engineMissing
      ? `<p class="an-muted">${tr('boardView.depthStability.localEngineIsNotAvailable')}</p>`
      : this.running
        ? `<div class="an-stab-actions">
            <button class="chip-btn" data-ds="position" disabled>${tr('boardView.depthStability.checkThisPosition')}</button>
            <button class="chip-btn" data-ds="line" disabled>${tr('boardView.depthStability.checkCurrentLine')}</button>
            <span class="an-stab-progress">${this.progress.done} / ${this.progress.total}</span>
            <button class="chip-btn" data-ds="cancel">${tr('modal.cancel')}</button>
          </div>`
        : `<div class="an-stab-actions">
            <button class="chip-btn" data-ds="position">${tr('boardView.depthStability.checkThisPosition')}</button>
            <button class="chip-btn" data-ds="line">${tr('boardView.depthStability.checkCurrentLine')}</button>
          </div>`;

    const rows = stability.samples
      .map((sample) => {
        const evalCell = !sample.evaluation
          ? '—'
          : sample.evaluation.lines.length
            ? sample.whiteScore
              ? escapeHtml(formatScore(sample.whiteScore))
              : '—'
            : tr('boardView.engineCompare.noLegalMoves');
        const bestCell = sample.bestSan ?? sample.bestUci ?? '—';
        const gradeCell = sample.grade
          ? classBadge(sample.grade, 14, classLabel(settings, sample.grade))
          : '—';
        return `<tr><td>${PASS_LABEL[sample.pass]}</td><td>${sample.depth}</td><td>${evalCell}</td><td>${escapeHtml(bestCell)}</td><td>${gradeCell}</td></tr>`;
      })
      .join('');

    const sensitive = this.deps
      .currentLine()
      .map((n) => ({ node: n, status: this.results.get(n.id)?.status ?? ('pending' as StabilityStatus) }))
      .filter((entry) => isDepthSensitive(entry.status));
    const list = sensitive.length
      ? `<ul class="an-stab-list">${sensitive
          .map(
            (entry) => `<li>
              <span class="an-stab-move">${escapeHtml(moveLabel(this.deps.rootFen(), entry.node))}</span>
              <span class="an-stab-badge is-${entry.status}">${SENSITIVE_LABEL[entry.status] ?? entry.status}</span>
              <button class="chip-btn" data-ds-nav="${entry.node.id}">${tr('coach.show')}</button>
            </li>`,
          )
          .join('')}</ul>`
      : `<p class="an-muted">${tr('boardView.depthStability.noDepthSensitivePositionsFoundYet')}</p>`;

    this.host.innerHTML = `
      <header class="an-card-head">
        <h2>${tr('boardView.depthStability.depthStability', { value: icons.clock(16) })}</h2>
        <button class="icon-btn" data-ds="close" aria-label="${tr('boardView.depthStability.closeDepthStability')}" title="${tr('settings.close')}">${icons.close(16)}</button>
      </header>
      <p class="an-muted an-stab-passes">${tr('boardView.depthStability.fastDeepMaximum', { value: depths.fast, value2: depths.deep, value3: depths.maximum })}</p>
      ${actions}
      <p class="an-stab-banner is-${stability.status}">${escapeHtml(stability.summary)}</p>
      <div class="po-table-wrap">
        <table class="po-table an-stab-table">
          <thead><tr><th>${tr('boardView.depthStability.pass')}</th><th>${tr('settings.depth')}</th><th>${tr('boardView.depthStability.eval')}</th><th>${tr('settings.bestMove')}</th><th>${tr('boardView.depthStability.grade')}</th></tr></thead>
          <tbody>${rows}</tbody>
        </table>
      </div>
      <h3 class="an-stab-list-head">${tr('boardView.depthStability.depthSensitivePositions')}</h3>
      ${list}`;
  }
}
