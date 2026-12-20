import type { AppSource, ReviewTablebaseReport } from '../data/appTypes';
import { analysisStudies } from '../data/analysisStudies';
import { playUci } from '../data/chessutil';
import type { CoachNote, Color, Game, PlyAnalysis, PositionEvaluation, ReviewSettings, Score } from '../data/types';
import { AnalysisTree, normaliseFen, treeFromText, type AnalysisNode } from '../logic/analysisTree';
import { restoreStudyTree, snapshotStudyTree, type AnalysisStudy, type StudySourceGame } from '../logic/analysisStudy';
import { LiveSearch } from '../logic/liveSearch';
import { makeBranchFeedback } from '../logic/branch';
import { formatScore, toWhitePov, whiteWinPct } from '../logic/evalmath';
import { formatRoute, type Route } from '../logic/router';
import { checkTablebaseEligibility } from '../logic/tablebase';
import { candidateMoves, traceLine } from '../logic/lineStudy';
import { openLineStudy } from './lineStudy';
import { AnalysisBoard } from './analysisBoard';
import { DepthStabilityPanel } from './depthStability';
import { bindImagePaste, isBoardImage, pickBoardImage } from './imageImport';
import { BoardEditor } from './boardEditor';
import { classLabel, spansToHtml } from './format';
import { classBadge, escapeHtml, icons } from './icons';
import { OpeningExplorer } from './openingExplorer';
import { downloadPgnFile } from './pgnEditDialog';
import type { StabilityStatus } from '../logic/depthStability';
import { EngineComparePanel } from './engineCompare';
import { CoachChatDrawer } from './coachChat';
import { openConfirmModal } from './modal';
import { chatHistory, emptyCoachChat, failCoachTurn, pushAssistantTurn, pushUserTurn, resetCoachChatMessages, type CoachChatState } from '../logic/coachChat';

/** Depth of the local engine's first look at a position, and of "Go deeper". */
const LOCAL_DEPTH = 18;
const DEEP_DEPTH = 26;
/** How many positions of the current line review mode evaluates ahead of the one on screen. */
const REVIEW_LOOKAHEAD = 60;

type EvalSource = 'tablebase' | 'cloud' | 'local';

interface NodeEval {
  evaluation: PositionEvaluation;
  source: EvalSource;
}

interface Grade {
  analysis: PlyAnalysis;
  note: CoachNote | null;
  key: string;
}

export interface AnalysisDeps {
  source: AppSource;
  go(route: Route): void;
  toast(message: string): void;
  getSettings(): ReviewSettings;
  saveExplorerToken(token: string): Promise<boolean>;
}

const SOURCE_LABEL: Record<EvalSource, string> = {
  tablebase: 'Tablebase',
  cloud: 'Lichess cloud',
  local: 'Local engine',
};

/** The game the grader and coach templates need; the analysis board has no players or clock. */
function boardGame(rootFen: string): Game {
  const nobody = { name: 'Analysis', rating: null, title: null };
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

/** A tablebase verdict as an evaluation, so lines, the eval bar and grades read it like any other. */
function tablebaseEvaluation(report: ReviewTablebaseReport): PositionEvaluation | null {
  if (!report.eligible || report.requires_opt_in || !report.outcome) return null;
  const best = report.moves[0];
  const value = report.outcome === 'win' ? 10000 : report.outcome === 'loss' ? -10000 : 0;
  const score: Score = { kind: 'cp', value };
  return {
    fen: report.fen,
    depth: 0,
    lines: best ? [{ uci: best.uci, score, pv: [best.uci], depth: 0, nodes: null }] : [],
  };
}

function sanLine(fen: string, pv: readonly string[], max = 10): string[] {
  const out: string[] = [];
  let at = fen;
  for (const uci of pv.slice(0, max)) {
    const played = playUci(at, uci);
    if (!played) break;
    out.push(played.move.san);
    at = played.chess.fen();
  }
  return out;
}

/**
 * The analysis board: free play from any position with side lines, the Lichess cloud, Syzygy
 * tablebases and the local engine for evaluation, and the opening explorer always beside it.
 * Review mode adds the game reviewer's move grades and coach comments to the moves played.
 */
export class AnalysisView {
  private tree = new AnalysisTree();
  private board!: AnalysisBoard;
  private explorer!: OpeningExplorer;
  private comparePanel!: EngineComparePanel;
  private orientation: Color = 'w';
  private reviewMode = false;
  private engineOn = true;
  private localOnly = false;
  private infinite = false;
  private readonly live = new LiveSearch();
  private active = false;
  private built = false;
  private evals = new Map<string, NodeEval>();
  private failed = new Set<string>();
  private grades = new Map<string, Grade>();
  private tablebase = new Map<string, ReviewTablebaseReport | 'error'>();
  private queue: { fen: string; depth: number }[] = [];
  private inFlight: string | null = null;
  private lastRoutePosition = '';
  private readonly studyStore: ReturnType<typeof analysisStudies>;
  private studies: AnalysisStudy[] = [];
  private studyId: string | null = null;
  private sourceGame: StudySourceGame | null = null;
  private studyBusy = false;
  private stabilityPanel: DepthStabilityPanel | null = null;
  private stabilityMarks = new Map<string, StabilityStatus>();
  private editor: BoardEditor | null = null;
  private chat: CoachChatState = emptyCoachChat();
  private chatDrawer: CoachChatDrawer | null = null;
  private chatToken = 0;

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: AnalysisDeps,
  ) {
    this.studyStore = analysisStudies(deps.source);
  }

  private build(): void {
    this.built = true;
    this.host.innerHTML = `
      <div class="analysis" id="analysisRoot" data-review="off">
        <header class="an-head">
          <h1 class="an-title" tabindex="-1" id="analysisTitle">Analysis board</h1>
          <div class="an-tools" role="toolbar" aria-label="Analysis board">
            <label class="an-switch" title="Grade the moves and show the reviewer's comments">
              <input type="checkbox" id="anReview"><span class="an-switch-track" aria-hidden="true"></span><span>Review mode</span>
            </label>
            <label class="an-switch" title="Use the local engine when the cloud and tablebases have no answer">
              <input type="checkbox" id="anEngine" checked><span class="an-switch-track" aria-hidden="true"></span><span>Engine</span>
            </label>
            ${this.deps.source.analyseInfinite ? `<label class="an-switch" title="Keep analysing the current position locally until stopped">
              <input type="checkbox" id="anInfinite"><span class="an-switch-track" aria-hidden="true"></span><span>Infinite</span>
            </label>` : ''}
            <button class="chip-btn" data-an="image" title="Drop a PNG or JPEG, or press Ctrl+V. Images stay on this device.">From screenshot / paste image</button>
            <button class="icon-btn" data-an="compare" aria-label="Compare engines" title="Compare engines">${icons.columns(20)}</button>
            <button class="icon-btn" data-an="flip" aria-label="Flip the board" title="Flip the board">${icons.flip(20)}</button>
            <button class="icon-btn" data-an="editBoard" aria-label="Edit board" title="Edit board">${icons.edit(20)}</button>
            <button class="icon-btn" data-an="load" aria-label="Paste a FEN or PGN" title="Paste a FEN or PGN">${icons.file(20)}</button>
            <button class="icon-btn" data-an="copyPgn" aria-label="Copy the PGN" title="Copy the PGN">${icons.download(20)}</button>
            <button class="icon-btn" data-an="stability" aria-label="Depth stability" title="Depth stability">${icons.clock(20)}</button>
            <button class="icon-btn" data-an="reset" aria-label="New board from the starting position" title="New board">${icons.retry(20)}</button>
          </div>
        </header>
        <div class="an-load" id="anLoad" hidden>
          <label for="anLoadText">Paste a FEN or a PGN</label>
          <textarea id="anLoadText" rows="3" spellcheck="false" placeholder="rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"></textarea>
          <label for="anLoadFile">Open a FEN or PGN file</label>
          <input type="file" id="anLoadFile" accept=".fen,.pgn,.txt">
          <p class="an-muted" id="anLoadError" role="alert"></p>
          <div class="an-load-actions"><button class="chip-btn" data-primary data-an="loadApply">Load</button><button class="chip-btn" data-an="openEditor">Open board editor</button><button class="chip-btn" data-an="load">Cancel</button></div>
        </div>
        <div class="an-body">
          <section class="an-board-col" aria-label="Board">
            <div class="an-boardwrap">
              <div class="an-evalbar" id="anEvalbar" aria-hidden="true"><i></i><span></span></div>
              <div class="an-board" id="anBoard"></div>
            </div>
            <nav class="an-nav" aria-label="Move navigation">
              <button class="icon-btn" data-an="first" aria-label="Start position">${icons.first(20)}</button>
              <button class="icon-btn" data-an="prev" aria-label="Previous move">${icons.prev(20)}</button>
              <button class="icon-btn" data-an="next" aria-label="Next move">${icons.next(20)}</button>
              <button class="icon-btn" data-an="last" aria-label="End of the line">${icons.last(20)}</button>
            </nav>
          </section>
          <aside class="an-side">
            <section class="an-card an-engine" id="anEngineCard" aria-label="Evaluation" aria-live="polite"></section>
            <div class="an-coach-chat" id="anCoachChat"></div>
            <section class="an-card an-compare" id="anCompare" hidden></section>
            <section class="an-card an-coach" id="anCoach" aria-live="polite" hidden></section>
            <section class="an-card an-moves" id="anMoves" aria-label="Moves"></section>
            <section class="an-card an-stability" id="anStability" hidden></section>
            <section class="an-card an-study" aria-labelledby="anStudyHeading">
              <header class="an-card-head"><h2 id="anStudyHeading">Studies</h2></header>
              <label for="anStudySelect">Saved studies</label>
              <select id="anStudySelect"><option value="">Select a study</option></select>
              <label for="anStudyName">Study name</label>
              <input id="anStudyName" maxlength="120" autocomplete="off">
              <label for="anStudyComment">Position comment</label>
              <textarea id="anStudyComment" rows="2"></textarea>
              <div class="an-study-actions">
                <button class="chip-btn" data-primary data-an="saveStudy">Save study</button>
                <button class="chip-btn" data-an="deleteStudy" hidden>Delete study</button>
                <button class="chip-btn" data-an="sourceGame" hidden>Source game</button>
              </div>
              <div class="an-study-actions">
                <button class="chip-btn" data-an="copyFen">Copy FEN</button>
                <button class="chip-btn" data-an="downloadStudy">Download PGN</button>
                <button class="chip-btn" data-an="studyPractice">Practise from here</button>
                <button class="chip-btn" data-an="studyRepertoire">Add line to repertoire</button>
              </div>
              <p class="an-muted" id="anStudyStatus" role="status" hidden></p>
            </section>
            <section class="an-card an-tb" id="anTablebase" hidden></section>
            <div class="an-explorer" id="anExplorer"></div>
            <div class="an-fen"><label for="anFen">FEN</label><input id="anFen" spellcheck="false" autocomplete="off"><button class="chip-btn" data-an="copyFen" title="Copy the FEN">Copy FEN</button></div>
          </aside>
        </div>
        <div id="anEditor"></div>
      </div>`;
    this.board = new AnalysisBoard(this.$('anBoard'), (uci) => this.play(uci));
    this.explorer = new OpeningExplorer(this.$('anExplorer'), this.deps.source, (token) => this.deps.saveExplorerToken(token));
    this.stabilityPanel = new DepthStabilityPanel(this.$('anStability'), {
      source: this.deps.source,
      getSettings: () => this.deps.getSettings(),
      currentLine: () => this.tree.line(),
      currentNode: () => this.tree.current,
      rootFen: () => this.tree.root.fen,
      toast: (message) => this.deps.toast(message),
      onMarkers: (markers) => {
        this.stabilityMarks = markers;
        this.renderMoves();
      },
      onNavigate: (id) => {
        if (this.tree.goTo(id)) this.render();
      },
    });
    this.comparePanel = new EngineComparePanel(this.$('anCompare'), {
      source: this.deps.source,
      getSettings: () => this.settings(),
      toast: (message) => this.deps.toast(message),
      currentFen: () => this.tree.current.fen,
      openSettings: () => this.deps.go({ name: 'settings', section: 'engine' }),
      onLoadFen: (fen) => {
        this.openFen(fen);
        this.render();
      },
    });
    bindImagePaste(this.host, file => this.openEditor(file));
    this.host.addEventListener('dragover', e => {
      if (e.dataTransfer?.types.includes('Files')) e.preventDefault();
    });
    this.host.addEventListener('drop', e => {
      if (!e.dataTransfer?.files.length) return;
      e.preventDefault();
      const image = Array.from(e.dataTransfer.files).find(isBoardImage);
      if (image) this.openEditor(image);
      else this.deps.toast('Drop a PNG or JPEG image.');
    });
    this.chatDrawer = new CoachChatDrawer(
      this.$('anCoachChat'),
      {
        toggle: (open) => this.setChat({ ...this.chat, open }),
        ask: (question, model) => void this.askCoach(question, model),
        clear: () => {
          this.chatToken++;
          this.setChat(resetCoachChatMessages(this.chat));
        },
        playLine: (fen, line) => this.playCoachLine(fen, line),
      },
      { scope: 'position', box: 'analysis', placeholder: 'Ask about this position, e.g. “What is the plan for White?”' },
    );
    this.host.addEventListener('click', (e) => this.onClick(e));
    this.host.addEventListener('change', (e) => this.onChange(e));
    this.host.addEventListener('input', (e) => {
      const field = e.target as HTMLTextAreaElement;
      if (field.id === 'anStudyComment') this.tree.current.comment = field.value;
    });
    document.addEventListener('keydown', (e) => {
      if (this.active && !e.defaultPrevented) this.onKey(e);
    });
    this.host.addEventListener('wheel', (e) => this.onWheel(e), { passive: false });
  }

  private $(id: string): HTMLElement {
    return this.host.querySelector<HTMLElement>(`#${id}`) as HTMLElement;
  }

  /** The shell calls this on every route change. */
  setActive(active: boolean, route?: Extract<Route, { name: 'analysis' }>): void {
    const entered = active && !this.active;
    this.active = active;
    if (!active) {
      this.editor?.close();
      this.live.stop();
      return;
    }
    if (!this.built) this.build();
    if (route?.image) this.openEditor(route.image);
    if (route?.fen) {
      const tree = treeFromText(route.fen);
      const position = formatRoute(route);
      if (tree && (position !== this.lastRoutePosition || tree.root.fen !== this.tree.root.fen)) {
        this.reset(tree);
        this.lastRoutePosition = position;
        if (route.sourceGameId) this.sourceGame = { gameId: route.sourceGameId, ply: route.sourcePly };
      } else if (!tree) {
        this.deps.toast('That position is not a valid FEN');
      }
    }
    if (entered) void this.studyAction(async () => { this.studies = await this.studyStore.list(); });
    this.render();
    requestAnimationFrame(() => this.board.redraw());
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#analysisTitle')?.focus({ preventScroll: true });
  }

  /** Open a position (from the review or a deep link) without going through the hash. */
  openFen(fen: string): void {
    const tree = treeFromText(fen);
    if (tree) this.reset(tree, this.localOnly);
  }

  /** The visual board editor, lazily built on its own overlay host inside the analysis root. */
  private openEditor(image?: File): void {
    if (!this.editor) {
      const source = this.deps.source;
      this.editor = new BoardEditor(this.$('anEditor'), {
        onApply: (fen, fromImage) => {
          const normalised = normaliseFen(fen);
          if (!normalised) {
            this.deps.toast('That position is not legal');
            return;
          }
          this.reset(new AnalysisTree(normalised), fromImage || this.localOnly);
          if (fromImage) {
            this.engineOn = true;
            this.failed.clear();
          }
          this.render();
        },
        onClose: () => { /* the editor is a separate overlay; nothing to restore here */ },
        currentFen: () => this.tree.current.fen,
        validateRemote: source.validatePosition
          ? (fen) =>
              source.validatePosition!(fen).then((r) =>
                r.valid ? [] : r.errors.length ? r.errors : ['The desktop backend rejected that position.'],
              )
          : undefined,
      });
    }
    if (image) void this.editor.importImage(image);
    else this.editor.open();
  }

  private reset(tree: AnalysisTree, localOnly = false): void {
    if (this.localOnly !== localOnly) {
      this.evals.clear();
      this.failed.clear();
    }
    this.localOnly = localOnly;
    this.tree = tree;
    this.lastRoutePosition = '';
    this.studyId = null;
    this.sourceGame = null;
    if (this.built) {
      (this.$('anStudyName') as HTMLInputElement).value = '';
      this.studyStatus('');
    }
    this.grades.clear();
    this.queue = [];
    this.stabilityPanel?.clear();
    this.stabilityMarks = new Map();
    this.orientation = tree.root.fen.split(' ')[1] === 'b' ? 'b' : 'w';
  }

  /* --------------------------------------------------------------- Ask Coach */

  private setChat(next: CoachChatState): void {
    this.chat = next;
    this.paintChat();
  }

  private paintChat(): void {
    this.chatDrawer?.update(this.chat, this.settings(), !!this.deps.source.coachChat);
  }

  /** A position chat about the board on screen; the shell gathers the engine facts itself. */
  private async askCoach(question: string, model: string): Promise<void> {
    const text = question.trim();
    const ask = this.deps.source.coachChat?.bind(this.deps.source);
    if (!text || this.chat.busy || !ask) return;
    const history = chatHistory(this.chat);
    const ticket = ++this.chatToken;
    this.setChat(pushUserTurn(this.chat, text));
    try {
      const reply = await ask({
        scope: 'position',
        fen: this.tree.current.fen,
        gameId: this.sourceGame?.gameId ?? null,
        ply: null,
        history,
        question: text,
        model: model || null,
      });
      if (ticket !== this.chatToken) return;
      this.setChat(pushAssistantTurn(this.chat, reply));
    } catch (e) {
      if (ticket !== this.chatToken) return;
      this.setChat(failCoachTurn(this.chat, e instanceof Error ? e.message : String(e)));
    }
  }

  /** Play a verified chip's line from the position it was checked in, when that is on the board's line. */
  private playCoachLine(fen: string, ucis: string[]): void {
    const key = (f: string) => f.split(' ').slice(0, 4).join(' ');
    const current = this.tree.current;
    const start = key(current.fen) === key(fen) ? current : this.tree.line().find((n) => key(n.fen) === key(fen)) ?? null;
    if (!start) {
      this.deps.toast('That line starts from a position that is no longer on the board');
      return;
    }
    this.tree.goTo(start.id);
    for (const uci of ucis) if (!this.tree.play(uci)) break;
    this.render();
  }

  /* ------------------------------------------------------------------ input */

  private play(uci: string): void {
    if (!this.tree.play(uci)) {
      this.render();
      return;
    }
    this.render();
  }

  private onClick(e: Event): void {
    const target = e.target as HTMLElement;
    const node = target.closest<HTMLElement>('[data-node]');
    if (node) {
      this.tree.goTo(node.dataset['node'] as string);
      this.render();
      return;
    }
    if (target.closest('[data-study-lines]')) {
      const node = this.tree.current;
      const ev = this.displayedEval(node.fen);
      if (!ev) return;
      const turn = node.fen.split(' ')[1] === 'w' ? 'w' : 'b';
      const lines = ev.evaluation.lines.slice(0, 3).map(line => ({
        name: ev.source === 'tablebase' ? this.tablebaseLabel(node.fen) : formatScore(toWhitePov(line.score, turn)),
        steps: traceLine(node.fen, candidateMoves(line.uci, line.pv)),
      })).filter(line => line.steps.length);
      if (!lines.length) return this.deps.toast('No legal continuation available.');
      openLineStudy({
        fen: node.fen, orientation: this.orientation, lines,
        insert: moves => {
          if (!this.active || this.tree.current !== node) return;
          for (const move of moves) {
            if (!this.tree.play(move)) break;
          }
          this.render();
        },
      });
      return;
    }
    const pv = target.closest<HTMLElement>('[data-pv]');
    if (pv) {
      for (const uci of (pv.dataset['pv'] as string).split(' ').slice(0, Number(pv.dataset['upto'] ?? 1))) {
        if (!this.tree.play(uci)) break;
      }
      this.render();
      return;
    }
    const action = target.closest<HTMLElement>('[data-action]');
    if (action) {
      switch (action.dataset['action']) {
        case 'playOpeningMove':
        case 'playTablebaseMove':
          this.play(action.dataset['uci'] as string);
          return;
        case 'openGame':
          this.deps.go({ name: 'review', gameId: action.dataset['id'] as string, ply: Number(action.dataset['ply']) || undefined });
          return;
        case 'explorerDatabase':
          this.explorer.setDatabase(action.dataset['database'] as 'masters' | 'lichess');
          return;
        case 'saveExplorerToken':
          void this.explorer.saveExplorerToken(this.host.querySelector<HTMLInputElement>('#explorerToken')?.value ?? '');
          return;
        case 'enableTablebase':
          void this.enableTablebase();
          return;
      }
    }
    const an = target.closest<HTMLElement>('[data-an]')?.dataset['an'];
    switch (an) {
      case 'first': this.tree.first(); break;
      case 'prev': this.tree.back(); break;
      case 'next': this.tree.forward(); break;
      case 'last': this.tree.last(); break;
      case 'flip': this.orientation = this.orientation === 'w' ? 'b' : 'w'; break;
      case 'reset': this.reset(new AnalysisTree()); break;
      case 'deeper': this.goDeeper(); break;
      case 'stability': this.stabilityPanel?.toggle(); break;
      case 'compare': this.comparePanel.toggle(); return;
      case 'promote': this.tree.promote(target.closest<HTMLElement>('[data-id]')?.dataset['id'] ?? this.tree.current.id); break;
      case 'delete': this.tree.remove(this.tree.current.id); break;
      case 'image':
        pickBoardImage(file => this.openEditor(file));
        return;
      case 'editBoard':
        this.openEditor();
        return;
      case 'openEditor':
        this.$('anLoad').hidden = true;
        this.openEditor();
        return;
      case 'copyFen':
        void navigator.clipboard?.writeText(this.tree.current.fen).then(
          () => this.deps.toast('FEN copied'),
          () => this.deps.toast('Could not copy the FEN'),
        );
        return;
      case 'load': {
        const panel = this.$('anLoad');
        panel.hidden = !panel.hidden;
        if (!panel.hidden) {
          this.$('anLoadError').textContent = '';
          this.$('anLoadText').focus();
        }
        return;
      }
      case 'loadApply': {
        const text = (this.$('anLoadText') as HTMLTextAreaElement).value;
        const tree = treeFromText(text);
        if (!tree) {
          this.$('anLoadError').textContent = 'Could not read a FEN or a single PGN game';
          return;
        }
        this.reset(tree);
        this.$('anLoad').hidden = true;
        break;
      }
      case 'copyPgn':
        void this.copyText(this.tree.toPgn(this.studyName() || 'OpenPly Study'), 'PGN');
        return;
      case 'copyFen':
        void this.copyText(this.tree.current.fen, 'FEN');
        return;
      case 'downloadStudy':
        this.downloadStudy();
        return;
      case 'saveStudy':
        void this.studyAction(() => this.saveStudy());
        return;
      case 'deleteStudy':
        void this.studyAction(() => this.deleteStudy());
        return;
      case 'sourceGame':
        if (this.sourceGame) this.deps.go({ name: 'review', ...this.sourceGame });
        return;
      case 'studyPractice':
        this.practisePosition();
        return;
      case 'studyRepertoire':
        void this.studyAction(() => this.addStudyLine());
        return;
      default:
        return;
    }
    this.render();
  }

  private onChange(e: Event): void {
    const t = e.target as HTMLInputElement;
    if (t.id === 'anReview') {
      this.reviewMode = t.checked;
      this.render();
    } else if (t.id === 'anInfinite') {
      this.infinite = t.checked;
      if (this.infinite) this.engineOn = true;
      this.render();
    } else if (t.id === 'anEngine') {
      this.engineOn = t.checked;
      if (!this.engineOn) this.infinite = false;
      else this.failed.clear();
      if (!this.engineOn) this.queue = this.queue.filter((j) => !this.needsLocal(j.fen));
      this.render();
    } else if (t.id === 'anFen') {
      const tree = treeFromText(t.value);
      if (tree) {
        this.reset(tree, this.localOnly);
        this.render();
      } else {
        this.deps.toast('That is not a valid FEN');
        t.value = this.tree.current.fen;
      }
    } else if (t.id === 'anStudySelect') {
      void this.openStudy(t.value);
    } else if (t.id === 'anLoadFile') {
      const file = t.files?.[0];
      if (file) void file.text().then(
        (content) => {
          this.$('anLoadError').textContent = '';
          (this.$('anLoadText') as HTMLTextAreaElement).value = content;
        },
        () => { this.$('anLoadError').textContent = 'Could not read the file'; },
      );
      t.value = '';
    }
  }

  private onKey(e: KeyboardEvent): void {
    const target = e.target as HTMLElement;
    const tag = target.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable || e.metaKey || e.ctrlKey || e.altKey) return;
    if (target.closest('dialog, .eng-pop')) return;
    const moves: Record<string, () => boolean | void> = {
      ArrowLeft: () => this.tree.back(),
      ArrowRight: () => this.tree.forward(),
      ArrowUp: () => this.tree.first(),
      ArrowDown: () => this.tree.last(),
      Home: () => this.tree.first(),
      End: () => this.tree.last(),
      f: () => { this.orientation = this.orientation === 'w' ? 'b' : 'w'; },
    };
    const fn = moves[e.key];
    if (!fn) return;
    e.preventDefault();
    fn();
    this.render();
  }

  private onWheel(e: WheelEvent): void {
    if (!(e.target as HTMLElement).closest('.an-board')) return;
    e.preventDefault();
    if (e.deltaY > 0) this.tree.forward();
    else if (e.deltaY < 0) this.tree.back();
    this.render();
  }

  private studyName(): string {
    return (this.$('anStudyName') as HTMLInputElement).value.trim();
  }

  private studyStatus(message: string): void {
    const status = this.$('anStudyStatus');
    status.textContent = message;
    status.hidden = !message;
  }

  private async studyAction(action: () => Promise<void>): Promise<void> {
    if (this.studyBusy) return;
    this.studyBusy = true;
    this.studyStatus('');
    this.renderStudy();
    try {
      await action();
    } catch (error) {
      this.studyStatus(error instanceof Error ? error.message : String(error));
    } finally {
      this.studyBusy = false;
      this.renderStudy(true);
    }
  }

  private async openStudy(id: string): Promise<void> {
    const study = this.studies.find((item) => item.id === id);
    const select = this.$('anStudySelect') as HTMLSelectElement;
    select.value = this.studyId ?? '';
    if (!study || study.id === this.studyId) return;
    const tree = restoreStudyTree(study.tree);
    if (!tree) {
      this.studyStatus('This study could not be opened');
      return;
    }
    const saved = this.studies.find((item) => item.id === this.studyId);
    const draft = snapshotStudyTree(this.tree);
    const hasEdits = saved
      ? JSON.stringify({ ...draft, selected: 0 }) !== JSON.stringify({ ...saved.tree, selected: 0 }) || this.studyName() !== saved.name
      : !!(draft.moves.length || draft.comment || this.studyName());
    if (hasEdits) {
      const discard = await openConfirmModal({
        title: 'Discard unsaved changes?',
        text: 'Opening another study discards the unsaved changes to this one.',
        confirmLabel: 'Discard and open',
        danger: true,
      });
      if (!discard) return;
    }
    this.reset(tree, study.localOnly);
    this.studyId = study.id;
    this.sourceGame = study.sourceGame;
    (this.$('anStudyName') as HTMLInputElement).value = study.name;
    this.render();
  }

  private async saveStudy(): Promise<void> {
    const name = this.studyName();
    if (!name) {
      this.$('anStudyName').focus();
      this.studyStatus('Enter a study name');
      return;
    }
    const tree = this.tree;
    const study: AnalysisStudy = {
      id: this.studyId ?? crypto.randomUUID(),
      name,
      sourceGame: this.sourceGame,
      localOnly: this.localOnly,
      tree: snapshotStudyTree(tree),
    };
    await this.studyStore.save(study);
    if (this.tree === tree) this.studyId = study.id;
    this.studies = [study, ...this.studies.filter((item) => item.id !== study.id)];
    this.studyStatus('Study saved');
  }

  private async deleteStudy(): Promise<void> {
    const id = this.studyId;
    if (!id) return;
    const confirmed = await openConfirmModal({
      title: 'Delete this study?',
      text: 'The study is deleted from this computer. This cannot be undone.',
      confirmLabel: 'Delete study',
      danger: true,
    });
    if (!confirmed) return;
    await this.studyStore.remove(id);
    this.studies = this.studies.filter((item) => item.id !== id);
    if (this.studyId === id) {
      this.reset(new AnalysisTree());
      this.render();
    }
    this.studyStatus('Study deleted');
  }

  private async copyText(text: string, label: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.studyStatus(`${label} copied`);
    } catch {
      this.studyStatus(`Could not copy the ${label}`);
    }
  }

  private downloadStudy(): void {
    const name = this.studyName() || 'OpenPly Study';
    downloadPgnFile(this.tree.toPgn(name), `${name.replace(/[<>:"/\\|?*\u0000-\u001F]/g, '_')}.pgn`, 'application/x-chess-pgn');
  }

  private practisePosition(): void {
    const fen = this.tree.current.fen;
    const userColor = fen.split(' ')[1] === 'b' ? 'b' : 'w';
    const route = { name: 'train', section: 'practice' } as const;
    window.addEventListener('hashchange', () => {
      if (location.hash === formatRoute(route)) {
        window.dispatchEvent(new CustomEvent('openply:practice', { detail: { fen, userColor } }));
      }
    }, { once: true });
    this.deps.go(route);
  }

  private async addStudyLine(): Promise<void> {
    const line = this.tree.line().slice(1);
    if (!line.length) {
      this.studyStatus('Play a line before adding it to your repertoire');
      return;
    }
    const color = this.orientation;
    if (!line.some((node) => node.parent?.fen.split(' ')[1] === color)) {
      this.studyStatus('Flip the board to choose the side that plays this line');
      return;
    }
    const side = color === 'w' ? 'White' : 'Black';
    const base = `${this.studyName() || 'Study line'} · ${side}`;
    const pgn = this.tree.linePgn();
    const repertoires = await this.deps.source.practiceRepertoires();
    const names = new Set(repertoires.map((repertoire) => repertoire.name.toLowerCase()));
    let name = base;
    for (let n = 2; names.has(name.toLowerCase()); n++) name = `${base} (${n})`;
    const repertoire = await this.deps.source.practiceImportRepertoire(name, color, pgn, Math.min(40, line.length));
    if (!repertoire.positions.length) throw new Error('The line contains no repertoire moves');
    this.studyStatus(`Added ${name} to Practice → Openings`);
  }

  private renderStudy(refresh = false): void {
    const select = this.$('anStudySelect') as HTMLSelectElement;
    if (refresh) {
      select.replaceChildren(new Option('Select a study', ''));
      for (const study of this.studies) select.add(new Option(study.name, study.id));
    }
    select.value = this.studyId ?? '';
    select.disabled = this.studyBusy;
    const comment = this.$('anStudyComment') as HTMLTextAreaElement;
    if (comment.value !== this.tree.current.comment) comment.value = this.tree.current.comment;
    const remove = this.host.querySelector<HTMLButtonElement>('[data-an="deleteStudy"]')!;
    remove.hidden = !this.studyId;
    remove.disabled = this.studyBusy;
    this.host.querySelector<HTMLButtonElement>('[data-an="sourceGame"]')!.hidden = !this.sourceGame;
    this.host.querySelector<HTMLButtonElement>('[data-an="saveStudy"]')!.disabled = this.studyBusy;
    this.host.querySelector<HTMLButtonElement>('[data-an="studyRepertoire"]')!.disabled = this.studyBusy;
  }

  /* ------------------------------------------------------------- evaluation */

  private settings(): ReviewSettings {
    return this.deps.getSettings();
  }

  private needsLocal(fen: string): boolean {
    return !this.evals.has(fen);
  }

  private tablebaseEligible(fen: string): boolean {
    return !this.localOnly && !!this.deps.source.reviewTablebase && checkTablebaseEligibility(fen).eligible;
  }

  /** Ask for evaluations: the position on screen first, then (in review mode) the rest of its line. */
  private schedule(): void {
    const current = this.tree.current;
    const wanted: string[] = [current.fen];
    if (this.reviewMode) {
      const line = this.tree.line();
      const at = line.indexOf(current);
      // The position before the current move first (its grade needs both sides), then the line.
      if (current.parent) wanted.push(current.parent.fen);
      for (const n of [...line.slice(at + 1, at + 1 + REVIEW_LOOKAHEAD), ...line.slice(0, at).reverse()]) wanted.push(n.fen);
    }
    const jobs = [...new Set(wanted)]
      .filter((fen) => !(this.infinite && fen === current.fen) && !this.evals.has(fen) && !this.failed.has(fen))
      .map((fen) => ({ fen, depth: LOCAL_DEPTH }));
    const deep = this.queue.filter((j) => j.depth > LOCAL_DEPTH);
    this.queue = [...deep.filter((j) => j.fen === current.fen), ...jobs, ...deep.filter((j) => j.fen !== current.fen)];
    void this.pump();
  }

  private goDeeper(): void {
    const fen = this.tree.current.fen;
    if (!this.deps.source.analysePosition) return;
    this.queue = [{ fen, depth: DEEP_DEPTH }, ...this.queue.filter((j) => j.fen !== fen)];
    void this.pump();
  }

  private async pump(): Promise<void> {
    if (this.inFlight) return;
    const job = this.queue.shift();
    if (!job) return;
    this.inFlight = job.fen;
    if (job.fen === this.tree.current.fen) this.renderEngine();
    try {
      const result = await this.evaluate(job.fen, job.depth);
      if (result) {
        // Ignore an online job that was already running when the image arrived.
        if (this.localOnly && result.source !== 'local') return;
        const previous = this.evals.get(job.fen);
        if (!previous || result.source === 'tablebase' || result.evaluation.depth >= previous.evaluation.depth) {
          this.evals.set(job.fen, result);
        }
        this.grades.clear();
      } else {
        this.failed.add(job.fen);
      }
    } catch (e) {
      this.failed.add(job.fen);
      if (job.fen === this.tree.current.fen && job.depth > LOCAL_DEPTH) this.deps.toast(`Could not analyse: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      this.inFlight = null;
      if (this.active && this.built) this.render(false);
      void this.pump();
    }
  }

  /** Tablebase first (exact), then the Lichess cloud, then the local engine. */
  private async evaluate(fen: string, depth: number): Promise<NodeEval | null> {
    const src = this.deps.source;
    if (depth > LOCAL_DEPTH && src.analysePosition) {
      const evaluation = src.analysePositionExact
        ? await src.analysePositionExact(fen, depth)
        : await src.analysePosition(fen, depth);
      return { evaluation, source: 'local' };
    }
    if (this.tablebaseEligible(fen)) {
      const report = await this.readTablebase(fen);
      const evaluation = report ? tablebaseEvaluation(report) : null;
      if (evaluation) return { evaluation, source: 'tablebase' };
    }
    if (!this.localOnly && this.settings().cloud_evals && src.cloudEvalFen) {
      try {
        const cloud = await src.cloudEvalFen(fen);
        if (cloud?.lines.length) return { evaluation: cloud, source: 'cloud' };
      } catch {
        // Fall through to the local engine.
      }
    }
    if (this.engineOn && src.analysePosition) {
      return { evaluation: await src.analysePosition(fen, depth), source: 'local' };
    }
    return null;
  }

  private async readTablebase(fen: string): Promise<ReviewTablebaseReport | null> {
    const hit = this.tablebase.get(fen);
    if (hit) return hit === 'error' ? null : hit;
    try {
      const report = await this.deps.source.reviewTablebase!(fen);
      this.tablebase.set(fen, report);
      return report;
    } catch {
      this.tablebase.set(fen, 'error');
      return null;
    }
  }

  private async enableTablebase(): Promise<void> {
    try {
      await this.deps.source.practiceSetTablebase(true);
      this.tablebase.clear();
      this.failed.clear();
      this.evals.forEach((v, k) => { if (v.source !== 'local') this.evals.delete(k); });
      this.render();
    } catch (e) {
      this.deps.toast(`Could not enable tablebase lookups: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  private grade(node: AnalysisNode): Grade | null {
    if (!node.parent) return null;
    const before = this.evals.get(node.parent.fen);
    const after = this.evals.get(node.fen);
    if (!before || !after) return null;
    const key = `${before.source}${before.evaluation.depth}|${after.source}${after.evaluation.depth}`;
    const hit = this.grades.get(node.id);
    if (hit?.key === key) return hit;
    const feedback = makeBranchFeedback({
      game: boardGame(this.tree.root.fen),
      ply: node.ply,
      uci: node.uci,
      san: node.san,
      fenBefore: node.parent.fen,
      before: before.evaluation,
      after: after.evaluation,
    });
    if (!feedback.analysis) return null;
    const grade = { analysis: feedback.analysis, note: feedback.note, key };
    this.grades.set(node.id, grade);
    return grade;
  }

  /* ----------------------------------------------------------------- render */

  private displayedEval(fen: string): NodeEval | undefined {
    const evaluation = this.live.evaluation;
    if (evaluation?.fen === fen) return { evaluation, source: 'local' };
    // Never label a cached result as the depth of a newly started search.
    return this.live.running ? undefined : this.evals.get(fen);
  }

  private refreshLive(): void {
    const ev = this.live.evaluation;
    if (ev) {
      const previous = this.evals.get(ev.fen);
      if (!previous || (previous.source !== 'tablebase' && previous.evaluation.depth <= ev.depth)) {
        this.evals.set(ev.fen, { evaluation: ev, source: 'local' });
        this.grades.clear();
      }
      this.board.arrows(ev.lines.slice(0, 2).map((line) => line.uci));
      this.renderEvalBar(this.displayedEval(ev.fen));
      if (this.reviewMode) {
        this.renderCoach();
        this.renderMoves();
      }
    }
    this.renderEngine();
  }

  private render(schedule = true): void {
    if (!this.built || !this.active) return;
    const node = this.tree.current;
    const toggle = this.host.querySelector<HTMLInputElement>('#anInfinite');
    if (toggle) toggle.checked = this.infinite;
    this.live.follow(this.deps.source, this.infinite ? node.fen : null, () => this.refreshLive());
    this.comparePanel.setFen(node.fen);
    const root = this.$('analysisRoot');
    root.dataset['review'] = this.reviewMode ? 'on' : 'off';
    (this.$('anReview') as HTMLInputElement).checked = this.reviewMode;
    (this.$('anEngine') as HTMLInputElement).checked = this.engineOn;
    const fenInput = this.$('anFen') as HTMLInputElement;
    if (document.activeElement !== fenInput) fenInput.value = node.fen;
    this.board.set(node.fen, this.orientation, node.uci ? [node.uci.slice(0, 2), node.uci.slice(2, 4)] : null);
    const ev = this.displayedEval(node.fen);
    this.board.arrows(ev ? ev.evaluation.lines.slice(0, 2).map((l) => l.uci) : []);
    this.renderEvalBar(ev);
    this.renderEngine();
    this.renderCoach();
    this.renderMoves();
    this.renderStudy();
    this.renderTablebase();
    this.stabilityPanel?.refresh();
    this.paintChat();
    this.explorer.update({ fen: node.fen, open: !this.localOnly, tokenSaved: !!this.settings().lichess_explorer_token?.trim() });
    if (schedule) this.schedule();
  }

  private whiteScore(ev: NodeEval | undefined): Score | null {
    const line = ev?.evaluation.lines[0];
    if (!ev || !line) return null;
    return toWhitePov(line.score, ev.evaluation.fen.split(' ')[1] === 'b' ? 'b' : 'w');
  }

  private renderEvalBar(ev: NodeEval | undefined): void {
    const bar = this.$('anEvalbar');
    const score = this.whiteScore(ev);
    const pct = score ? whiteWinPct(score) : 50;
    bar.dataset['flip'] = String(this.orientation === 'b');
    (bar.querySelector('i') as HTMLElement).style.setProperty('--white', `${pct}%`);
    (bar.querySelector('span') as HTMLElement).textContent = score ? formatScore(score) : '';
  }

  private renderEngine(): void {
    const el = this.$('anEngineCard');
    const node = this.tree.current;
    const ev = this.displayedEval(node.fen);
    const busy = this.inFlight === node.fen;
    const score = this.whiteScore(ev);
    const depth = ev && ev.source !== 'tablebase' && ev.evaluation.depth > 0 ? ` · depth ${ev.evaluation.depth}` : '';
    const chip = ev ? `<span class="an-src is-${ev.source}">${SOURCE_LABEL[ev.source]}${depth}</span>` : '';
    const lines = ev
      ? ev.evaluation.lines.slice(0, 3).map((line) => {
          const white = toWhitePov(line.score, node.fen.split(' ')[1] === 'b' ? 'b' : 'w');
          const movesUci = candidateMoves(line.uci, line.pv);
          const sans = sanLine(node.fen, movesUci);
          const pv = escapeHtml(movesUci.slice(0, sans.length).join(' '));
          const moves = sans.map((san, i) => `<button class="an-pv-move" data-pv="${pv}" data-upto="${i + 1}">${escapeHtml(san)}</button>`).join('');
          return `<li><b class="an-score">${ev.source === 'tablebase' ? escapeHtml(this.tablebaseLabel(node.fen)) : formatScore(white)}</b><span class="an-pv">${moves || '<i>No moves</i>'}</span></li>`;
        }).join('')
      : '';
    const status = this.infinite
      ? `<p class="an-muted">${this.live.running ? 'Analysing continuously…' : escapeHtml(this.live.error || 'Search finished.')}</p>`
      : busy
        ? '<p class="an-muted">Evaluating…</p>'
        : !ev && this.failed.has(node.fen)
          ? `<p class="an-muted">${this.engineOn ? 'No evaluation available for this position.' : 'Not in the cloud. Turn the engine on to analyse it here.'}</p>`
          : !ev && !this.engineOn && !this.settings().cloud_evals
            ? '<p class="an-muted">Turn on the engine, or cloud evaluations in Settings, to evaluate positions.</p>'
            : '';
    const canDeeper = !this.infinite && !!this.deps.source.analysePosition && !busy && !(ev?.source === 'local' && ev.evaluation.depth >= DEEP_DEPTH) && ev?.source !== 'tablebase';
    el.innerHTML = `<header class="an-card-head"><h2>${score ? `<span class="an-big">${formatScore(score)}</span>` : 'Evaluation'}</h2>${chip}${canDeeper ? `<button class="chip-btn" data-an="deeper" title="Analyse with the local engine to depth ${DEEP_DEPTH}">${icons.deepen(14)}<span>Deeper</span></button>` : ''}</header>${lines ? `<ol class="an-lines">${lines}</ol><button class="chip-btn" data-study-lines>Preview lines</button>` : ''}${status}`;
  }

  private tablebaseLabel(fen: string): string {
    const report = this.tablebase.get(fen);
    if (!report || report === 'error' || !report.outcome) return '';
    const n = report.dtm ?? report.dtz;
    return `${report.outcome === 'win' ? 'Win' : report.outcome === 'loss' ? 'Loss' : 'Draw'}${n != null && report.outcome !== 'draw' ? ` (${report.dtm != null ? 'DTM' : 'DTZ'} ${Math.abs(n)})` : ''}`;
  }

  private renderCoach(): void {
    const el = this.$('anCoach');
    const node = this.tree.current;
    el.hidden = !this.reviewMode;
    if (!this.reviewMode) return;
    if (!node.parent) {
      el.innerHTML = '<p class="an-muted">Play or step to a move to see how it grades.</p>';
      return;
    }
    const grade = this.grade(node);
    if (!grade) {
      el.innerHTML = `<p class="an-muted">Grading ${escapeHtml(node.san)}… both positions need an evaluation.</p>`;
      return;
    }
    const s = this.settings();
    const p = grade.analysis;
    const note = grade.note;
    const head = note ? spansToHtml(note.headline, p.class, s) : `${escapeHtml(p.san)} is ${escapeHtml(classLabel(s, p.class).toLowerCase())}`;
    const parts: string[] = [];
    if (note?.why.length) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s)}</p>`);
    if (note?.better.length) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s)}</p>`);
    const best = p.best_uci && p.best_uci !== p.uci && node.parent ? playUci(node.parent.fen, p.best_uci)?.move.san : null;
    if (best && !note?.better.length) parts.push(`<p class="better">Best was ${escapeHtml(best)}.</p>`);
    el.dataset['cls'] = p.class;
    el.innerHTML = `<header class="an-coach-head">${classBadge(p.class, 24, classLabel(s, p.class))}<h2>${head}</h2></header>${parts.join('')}`;
  }

  /** Depth-stability dot for a move button, when the position's verdict is depth-sensitive. */
  private stabilityMark(n: AnalysisNode): string {
    const status = this.stabilityMarks.get(n.id);
    if (status === 'changing') {
      return '<span class="an-stab is-changing" title="Verdict still changing at the deepest pass" aria-label="Depth-sensitive: still changing"></span>';
    }
    if (status === 'stabilized_deepest') {
      return '<span class="an-stab is-stabilized_deepest" title="Stabilized only at the deepest pass" aria-label="Depth-sensitive: stabilized at the deepest pass"></span>';
    }
    return '';
  }

  private renderMoves(): void {
    const el = this.$('anMoves');
    const tree = this.tree;
    const s = this.settings();
    const current = tree.current;
    const cell = (n: AnalysisNode, forceNumber: boolean): string => {
      const m = tree.moveNumber(n);
      const num = m.white ? `<span class="an-n">${m.number}.</span>` : forceNumber ? `<span class="an-n">${m.number}…</span>` : '';
      const grade = this.reviewMode ? this.grade(n) : null;
      const badge = grade ? classBadge(grade.analysis.class, 14, classLabel(s, grade.analysis.class)) : '';
      const label = `${m.number}${m.white ? '.' : '...'} ${n.san}${grade ? `, ${classLabel(s, grade.analysis.class)}` : ''}`;
      return `${num}<button class="an-move${n === current ? ' is-current' : ''}" data-node="${n.id}" aria-label="${escapeHtml(label + (n.comment ? ', with comment' : ''))}"${n === current ? ' aria-current="true"' : ''}>${badge}${escapeHtml(n.san)}${n.comment ? '<span aria-hidden="true"> ·</span>' : ''}${this.stabilityMark(n)}</button>`;
    };
    const line = (parent: AnalysisNode, forceNumber: boolean, depth: number): string => {
      const out: string[] = [];
      let at = parent;
      let force = forceNumber;
      while (at.children.length) {
        const [main, ...sides] = at.children as [AnalysisNode, ...AnalysisNode[]];
        out.push(cell(main, force));
        force = false;
        if (sides.length) {
          const inner = sides.map((side) => `<span class="an-var">${cell(side, true)}${line(side, false, depth + 1)}</span>`).join('');
          out.push(depth === 0 ? `<div class="an-vars">${inner}</div>` : inner);
          force = true;
        }
        at = main;
      }
      return out.join('');
    };
    const body = tree.root.children.length
      ? `<div class="an-movetext">${line(tree.root, true, 0)}</div>`
      : '<p class="an-muted">Move pieces on the board to start a line. Moves that already exist are reused; new ones from an earlier position become side lines.</p>';
    const inSide = current.parent && current.parent.children[0] !== current;
    const tools = current.parent
      ? `<div class="an-move-tools">${inSide ? `<button class="chip-btn" data-an="promote">${icons.gitBranch(14)}<span>Make main line</span></button>` : ''}<button class="chip-btn" data-an="delete">${icons.trash(14)}<span>Delete from here</span></button></div>`
      : '';
    el.innerHTML = `<header class="an-card-head"><h2>Moves</h2></header>${body}${tools}`;
    el.querySelector<HTMLElement>('.is-current')?.scrollIntoView({ block: 'nearest' });
  }

  private renderTablebase(): void {
    const el = this.$('anTablebase');
    const fen = this.tree.current.fen;
    if (!this.tablebaseEligible(fen)) {
      el.hidden = true;
      return;
    }
    el.hidden = false;
    const report = this.tablebase.get(fen);
    if (!report) {
      el.innerHTML = `<header class="an-card-head"><h2>${icons.tablebase(16)} Tablebase</h2></header><p class="an-muted">Checking the Syzygy tablebase…</p>`;
      if (!this.queue.some((j) => j.fen === fen) && this.inFlight !== fen) void this.readTablebase(fen).then(() => this.render(false));
      return;
    }
    if (report === 'error') {
      el.innerHTML = `<header class="an-card-head"><h2>${icons.tablebase(16)} Tablebase</h2></header><p class="an-muted">The tablebase could not be reached.</p>`;
      return;
    }
    if (report.requires_opt_in) {
      el.innerHTML = `<header class="an-card-head"><h2>${icons.tablebase(16)} Tablebase</h2></header><p class="an-muted">${escapeHtml(report.reason ?? 'Tablebase lookups are off.')}</p><button class="chip-btn" data-primary data-action="enableTablebase">Enable tablebase lookup</button>`;
      return;
    }
    const rows = report.moves.map((m) => `<tr><td><button class="link" data-action="playTablebaseMove" data-uci="${escapeHtml(m.uci)}">${escapeHtml(m.san)}</button></td><td><span class="tb-outcome is-${escapeHtml(m.outcome)}">${escapeHtml(m.outcome)}</span></td><td>${m.dtz ?? '–'}</td><td>${m.dtm ?? '–'}</td></tr>`).join('');
    el.innerHTML = `<header class="an-card-head"><h2>${icons.tablebase(16)} Tablebase</h2>${report.outcome ? `<span class="tb-outcome is-${escapeHtml(report.outcome)}">${escapeHtml(this.tablebaseLabel(fen))}</span>` : ''}</header>${rows ? `<div class="po-table-wrap"><table class="po-table"><thead><tr><th>Move</th><th>Result</th><th>DTZ</th><th>DTM</th></tr></thead><tbody>${rows}</tbody></table></div>` : ''}`;
  }
}
