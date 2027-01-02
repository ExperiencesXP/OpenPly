import {
  readAnalysisBadges,
  readAnalysisOnlineExplorer,
  writeAnalysisBadges,
  writeAnalysisOnlineExplorer,
} from '../data/analysisPrefs';
import { deeperHtml, missedHtml } from './coachParts';
import { analysisColumns } from '../logic/layout';
import { bindLabels, label } from '../i18n/labels';
import { documentLanguage, onLocaleChange, t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import type { BranchGradeInput, AppSource, ReviewTablebaseReport } from '../data/appTypes';
import { analysisStudies } from '../data/analysisStudies';
import { readAnalysisOpeningCollapsed, writeAnalysisOpeningCollapsed } from '../data/analysisPrefs';
import { Chess } from 'chess.js';
import { moveUci, playUci } from '../data/chessutil';
import type { CoachNote, Color, PlyAnalysis, PositionEvaluation, PositionReply, ReviewSettings, Score } from '../data/types';
import { AnalysisOpeningTracker } from '../logic/analysisOpening';
import { OpeningTranslator, translationTarget } from '../logic/openingTranslator';
import { AnalysisTree, normaliseFen, START_FEN, treeFromText, type AnalysisNode } from '../logic/analysisTree';
import { restoreStudyTree, snapshotStudyTree, type AnalysisStudy, type StudySourceGame, type StudyTree } from '../logic/analysisStudy';
import { LiveSearch } from '../logic/liveSearch';
import { makeBranchFeedback, terminalScore } from '../logic/branch';
import { isTextEntry } from '../logic/keyboard';
import { hasPgnTags, isForTheBoard, ownSide, readPastedText, type PastedGame } from '../logic/pastedGame';
import { formatScore, toWhitePov, whiteWinPct } from '../logic/evalmath';
import { formatRoute, type Route } from '../logic/router';
import { checkTablebaseEligibility, tablebaseOutcome } from '../logic/tablebase';
import { candidateMoves, traceLine } from '../logic/lineStudy';
import { markPgnLocalOnly, pgnIsLocalOnly } from '../logic/pgnExport';
import { openLineStudy } from './lineStudy';
import { AnalysisBoard } from './analysisBoard';
import { boardGame } from './analysisBoardGame';
import { DepthStabilityPanel } from './depthStability';
import { bindImagePaste, isBoardImage, pickBoardImage } from './imageImport';
import { BoardEditor } from './boardEditor';
import { classLabel, spansToHtml, spansToPlain } from './format';
import { classBadge, escapeHtml, icons } from './icons';
import { OpeningExplorer } from './openingExplorer';
import { AnalysisOpeningPanel } from './openingHeader';
import { downloadPgnFile } from './pgnEditDialog';
import { SaveGameDialog } from './saveGameDialog';
import type { StabilityStatus } from '../logic/depthStability';
import { EngineComparePanel } from './engineCompare';
import { PositionMatchesPanel } from './positionMatches';
import { CoachChatDrawer } from './coachChat';
import { openConfirmModal } from './modal';
import { replaceHtml } from './replaceHtml';
import { analysisCoachView, analysisReplies, analysisTalk } from '../logic/analysisCoach';
import { CoachConversation, coachAiConfigured, emptyCoachChat, retell, type CoachAbout } from '../logic/coachChat';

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
  /** Names of the user's own linked accounts, in lower case. */
  ownNames(): ReadonlySet<string>;
  /** A pasted game was saved to the library. */
  gamesChanged(): void;
}

const SOURCE_LABEL: Record<EvalSource, string> = {
  get tablebase() { return tr('boardView.analysis.tablebase'); },
  get cloud() { return tr('boardView.analysis.lichessCloud'); },
  get local() { return tr('boardView.analysis.localEngine'); },
};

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
  let chess: Chess;
  try {
    chess = new Chess(fen);
  } catch {
    return out;
  }
  const limit = Math.min(pv.length, max);
  for (let i = 0; i < limit; i++) {
    const move = moveUci(chess, pv[i]!);
    if (!move) break;
    out.push(move.san);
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
  private onlineExplorer = readAnalysisOnlineExplorer();
  private openingPanel: AnalysisOpeningPanel | null = null;
  private readonly openingTracker: AnalysisOpeningTracker;
  private readonly openingTranslator: OpeningTranslator;
  private openingCollapsed = readAnalysisOpeningCollapsed();
  private comparePanel!: EngineComparePanel;
  private positionMatches: PositionMatchesPanel | null = null;
  private orientation: Color = 'w';
  private reviewMode = false;
  private coachHtml = '';
  private badges = readAnalysisBadges();
  /** The desktop coach's own grades. They replace the quick local ones, and stay until a newer one is in. */
  private readonly graded = new Map<string, Grade>();
  /** Moves the backend could not grade, by node id, with the evaluations it was asked about. */
  private readonly ungraded = new Map<string, { key: string; error: string }>();
  private gradingNode: AnalysisNode | null = null;
  private engineOn = true;
  /** Space was pressed here before the engine had an answer: its first move is played when it arrives. */
  private bestMoveFen: string | null = null;
  /** Focus was last moved with Tab, not the mouse. (:focus-visible also matches a clicked button once a key goes down.) */
  private tabbed = false;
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
  /** The pasted game on the board and whether it is in the library. It is only stored on request. */
  private pasted: (PastedGame & { more: boolean; state: 'unsaved' | 'saving' | 'saved' | 'duplicate'; error: string }) | null = null;
  /** Whether the board on screen has to stay on this computer, once that is known. */
  private provenance: Promise<boolean> = Promise.resolve(false);
  /** The tree as it was loaded, to tell the user's own moves from the ones that came with it. */
  private loadedTree: StudyTree | null = null;
  private stabilityPanel: DepthStabilityPanel | null = null;
  private stabilityMarks = new Map<string, StabilityStatus>();
  private editor: BoardEditor | null = null;
  private saveDialog: SaveGameDialog | null = null;
  private readonly chat: CoachConversation;
  private chatDrawer: CoachChatDrawer | null = null;
  private chatShown = false;
  /** What the coach last said about each position visited, by the key of its conversation. */
  private readonly talks = new Map<string, PositionReply[]>();
  private talkKey = '';
  private talkBusy = false;
  /** Whether the last talk about a position had its search to go by. */
  private readonly talkSearched = new Map<string, boolean>();
  /** What the chat shows now: a move keeps it until the coach has something about the new position. */
  private chatPainted: { key: string; state: CoachConversation['state'] } | null = null;
  /** The board each card last had a result for. Only that board's next result may be waited for. */
  private readonly painted: Partial<Record<'anEngineCard' | 'anCoach' | 'anTablebase' | 'anEvalbar', AnalysisTree>> = {};
  private readonly evalRevs = new Map<string, number>();
  private evalSeq = 0;
  private evalsResetRev = 0;
  private commentRev = 0;
  private stabilityRev = 0;
  private movesTreeKey = '';
  private movesCurrentId = '';
  private movesBtnById = new Map<string, HTMLButtonElement>();
  private nodesByFen = new Map<string, AnalysisNode[]>();
  private lastEngineHtml = '';

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: AnalysisDeps,
  ) {
    this.studyStore = analysisStudies(deps.source);
    this.openingTracker = new AnalysisOpeningTracker(
      deps.source.lookupOpenings ? (fens) => deps.source.lookupOpenings!(fens) : null,
      () => this.renderOpening(),
      {
        fetchWikibooks: deps.source.wikibooksOpeningDescription
          ? (moves, fen, gameId) => deps.source.wikibooksOpeningDescription!(moves, fen, gameId)
          : null,
      },
    );
    this.openingTranslator = new OpeningTranslator(deps.source, () => this.renderOpening());
    this.chat = new CoachConversation(deps.source, () => this.paintChat());
    let language = documentLanguage();
    onLocaleChange(() => {
      if (language === documentLanguage()) return;
      language = documentLanguage();
      void this.retellCoach();
    });
  }

  /** Say everything again in the page's language, from the searches the board already has. */
  private async retellCoach(): Promise<void> {
    this.forgetGrades();
    this.movesTreeKey = '';
    this.talks.clear();
    this.talkSearched.clear();
    this.talkKey = '';
    const ask = this.deps.source.positionTalk?.bind(this.deps.source);
    const { messages } = this.chat.state;
    const keys = new Set(messages.flatMap((m) => (m.builtIn && m.about ? [m.about.key] : [])));
    for (const key of keys) {
      const node = this.tree.find(key);
      if (node && ask) await this.hear(node, ask).catch(() => undefined);
    }
    const told = retell(
      this.chat.state,
      (about) => analysisReplies(this.talks.get(about.key) ?? [], emptyCoachChat(), about),
      (answer, cls) => spansToPlain(answer, cls, this.settings()),
    );
    this.chat.state = told;
    if (!this.active || !this.built) return;
    this.renderCoach();
    this.paintChat();
    void this.hearCoach();
  }

  /** What the coach says about `node`. A finished game has something to say without any search. */
  private async hear(node: AnalysisNode, ask: NonNullable<AppSource['positionTalk']>): Promise<void> {
    const evaluation = this.searched(node.fen);
    const before = node.parent ? this.searched(node.parent.fen) : null;
    this.talkSearched.set(node.id, !!evaluation);
    this.talks.set(node.id, await ask(evaluation ?? { fen: node.fen, depth: 0, lines: [] }, before, before ? node.uci : null));
  }

  private build(): void {
    this.built = true;
    this.host.innerHTML = `
      <div class="analysis" id="analysisRoot" data-review="off">
        <header class="an-head">
          <h1 class="an-title" tabindex="-1" id="analysisTitle" ${label('nav.analysisBoard')}></h1>
          <div class="an-tools" role="toolbar" ${label('nav.analysisBoard', 'aria-label')}>
            <label class="an-switch" ${label('boardView.analysis.gradeTheMovesAndShowThe', 'title')}>
              <input type="checkbox" id="anReview"><span class="an-switch-track" aria-hidden="true"></span><span ${label('boardView.analysis.reviewMode')}></span>
            </label>
            <label class="an-switch" ${label('boardView.analysis.useTheLocalEngineWhenThe', 'title')}>
              <input type="checkbox" id="anEngine" checked><span class="an-switch-track" aria-hidden="true"></span><span ${label('engine.fallbackName')}></span>
            </label>
            ${this.deps.source.analyseInfinite ? `<label class="an-switch" ${label('boardView.analysis.keepAnalysingTheCurrentPositionLocally', 'title')}>
              <input type="checkbox" id="anInfinite"><span class="an-switch-track" aria-hidden="true"></span><span ${label('boardView.analysis.infinite')}></span>
            </label>` : ''}
            <button class="chip-btn" data-an="load" aria-expanded="false" aria-controls="anLoad" ${label('boardView.analysis.pasteAFENOrPGN', 'title')}>${icons.file(14)}<span ${label('boardView.analysis.pastePGN')}></span></button>
            <button class="chip-btn" data-an="image" ${label('boardView.analysis.dropAPNGOrJPEGOr', 'title')} ${label('boardView.analysis.fromScreenshotPasteImage')}></button>
            <button class="icon-btn" data-an="compare" ${label('boardView.analysis.compareEngines', 'aria-label')} ${label('boardView.analysis.compareEngines', 'title')}>${icons.columns(20)}</button>
            <button class="icon-btn" data-an="findGames" aria-pressed="false" aria-controls="anFindGames" ${label('boardView.reviewPanels.findThisPositionInMyGames', 'aria-label')} ${label('boardView.reviewPanels.findThisPositionInMyGames', 'title')}>${icons.search(20)}</button>
            <button class="icon-btn" data-an="badges" aria-pressed="false" disabled ${label('boardView.analysis.gradeBadges', 'aria-label')} ${label('boardView.analysis.gradeBadges', 'title')}>${icons.star(20)}</button>
            <button class="icon-btn" data-an="flip" ${label('boardView.analysis.flipTheBoard', 'aria-label')} ${label('boardView.analysis.flipTheBoard', 'title')}>${icons.flip(20)}</button>
            <button class="icon-btn" data-an="editBoard" ${label('boardView.analysis.editBoard', 'aria-label')} ${label('boardView.analysis.editBoard', 'title')}>${icons.edit(20)}</button>
            <button class="icon-btn" data-an="copyPgn" ${label('boardView.analysis.copyThePGN', 'aria-label')} ${label('boardView.analysis.copyThePGN', 'title')}>${icons.download(20)}</button>
            <button class="icon-btn" data-an="stability" ${label('boardView.analysis.depthStability', 'aria-label')} ${label('boardView.analysis.depthStability', 'title')}>${icons.clock(20)}</button>
            <button class="icon-btn" data-an="reset" ${label('boardView.analysis.newBoardFromTheStartingPosition', 'aria-label')} ${label('boardView.analysis.newBoard', 'title')}>${icons.retry(20)}</button>
          </div>
        </header>
        <div class="an-load" id="anLoad" hidden>
          <label for="anLoadText" ${label('boardView.analysis.pasteAFENOrAPGN')}></label>
          <textarea id="anLoadText" rows="6" spellcheck="false" aria-describedby="anLoadHint" ${label('libraryView.import.example', 'placeholder')}></textarea>
          <p class="an-muted" id="anLoadHint" ${label('boardView.analysis.pasteHint')}></p>
          <label for="anLoadFile" ${label('boardView.analysis.openAFENOrPGNFile')}></label>
          <input type="file" id="anLoadFile" accept=".fen,.pgn,.txt">
          <p class="an-muted" id="anLoadError" role="alert"></p>
          <div class="an-load-actions"><button class="chip-btn" data-primary data-an="loadApply" ${label('boardView.analysis.load')}></button><button class="chip-btn" data-an="openEditor" ${label('boardView.analysis.openBoardEditor')}></button><button class="chip-btn" data-an="load" ${label('modal.cancel')}></button></div>
        </div>
        <section class="an-game" id="anGame" ${label('boardView.analysis.pastedGame', 'aria-label')} hidden>
          <b class="an-game-who" id="anGameWho"></b>
          <span class="an-muted" id="anGameState"></span>
          <button class="chip-btn" data-an="saveGame" ${label('boardView.analysis.savesTheGameAsPasted', 'title')} ${label('settings.saveToLibrary')}></button>
        </section>
        <p class="sr-only" id="anGameStatus" role="status"></p>
        <div class="an-body">
          <section class="an-board-col" ${label('boardView.analysis.board', 'aria-label')}>
            <div class="an-boardwrap">
              <div class="an-evalbar" id="anEvalbar" aria-hidden="true"><i></i><span></span></div>
              <div class="an-board" id="anBoard"></div>
            </div>
            <nav class="an-nav" ${label('boardView.analysis.moveNavigation', 'aria-label')}>
              <button class="icon-btn" data-an="first" ${label('summary.startPosition', 'aria-label')}>${icons.first(20)}</button>
              <button class="icon-btn" data-an="prev" ${label('boardView.analysis.previousMove', 'aria-label')}>${icons.prev(20)}</button>
              <button class="icon-btn" data-an="next" ${label('boardView.analysis.nextMove', 'aria-label')}>${icons.next(20)}</button>
              <button class="icon-btn" data-an="last" ${label('boardView.analysis.endOfTheLine', 'aria-label')}>${icons.last(20)}</button>
            </nav>
          </section>
          <aside class="an-side">
            <section class="an-card an-engine" id="anEngineCard" ${label('summary.evaluation', 'aria-label')} aria-live="polite"></section>
            <div class="an-coach-chat" id="anCoachChat"></div>
            <section class="an-card an-find-games" id="anFindGames" hidden></section>
            <section class="an-card an-compare" id="anCompare" hidden></section>
            <section class="an-card an-coach" id="anCoach" tabindex="0" ${label('oneCoach.title', 'aria-label')} aria-live="polite" hidden></section>
            <section class="an-card an-moves" id="anMoves" ${label('boardView.analysis.moves', 'aria-label')}></section>
            <div class="an-opening-host" id="anOpening"></div>
            <section class="an-card an-stability" id="anStability" hidden></section>
            <section class="an-card an-study" aria-labelledby="anStudyHeading">
              <header class="an-card-head"><h2 id="anStudyHeading" ${label('boardView.analysis.studies')}></h2></header>
              <label for="anStudySelect" ${label('boardView.analysis.savedStudies')}></label>
              <select id="anStudySelect"><option value="" ${label('boardView.analysis.selectAStudy')}></option></select>
              <label for="anStudyName" ${label('boardView.analysis.studyName')}></label>
              <input id="anStudyName" maxlength="120" autocomplete="off">
              <label for="anStudyComment" ${label('boardView.analysis.positionComment')}></label>
              <textarea id="anStudyComment" rows="2"></textarea>
              <div class="an-study-actions">
                <button class="chip-btn" data-primary data-an="saveStudy" ${label('boardView.analysis.saveStudy')}></button>
                <button class="chip-btn" data-an="deleteStudy" hidden ${label('boardView.analysis.deleteStudy')}></button>
                <button class="chip-btn" data-an="sourceGame" hidden ${label('boardView.analysis.sourceGame')}></button>
              </div>
              <div class="an-study-actions">
                <button class="chip-btn" data-an="copyFen" ${label('boardView.analysis.copyFEN')}></button>
                <button class="chip-btn" data-an="downloadStudy" ${label('boardView.analysis.downloadPGN')}></button>
                <button class="chip-btn" data-an="studyPractice" ${label('boardView.analysis.practiseFromHere')}></button>
                <button class="chip-btn" data-an="studyRepertoire" ${label('boardView.analysis.addLineToRepertoire')}></button>
              </div>
              <p class="an-muted" id="anStudyStatus" role="status" hidden></p>
            </section>
            <section class="an-card an-tb" id="anTablebase" hidden></section>
            <div class="an-explorer" id="anExplorer"></div>
            <div class="an-fen"><label for="anFen">FEN</label><input id="anFen" spellcheck="false" autocomplete="off"><button class="chip-btn" data-an="copyFen" ${label('boardView.analysis.copyTheFEN', 'title')} ${label('boardView.analysis.copyFEN')}></button></div>
          </aside>
        </div>
        <div id="anEditor"></div>
      </div>`;
    bindLabels(this.host, () => {
      if (this.active) {
        this.render(false);
        this.positionMatches?.rerender();
      }
    });
    if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.fitColumns()).observe(this.$('analysisRoot'));
    this.board = new AnalysisBoard(this.$('anBoard'), (uci) => this.play(uci));
    this.openingPanel = new AnalysisOpeningPanel(
      this.$('anOpening'),
      () => this.toggleOpeningPanel(),
      (action) => this.openingTranslator.act(action),
    );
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
        this.stabilityRev++;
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
    this.positionMatches = new PositionMatchesPanel(this.$('anFindGames'), {
      source: this.deps.source,
      openGame: (gameId, ply) => this.deps.go({ name: 'review', gameId, ply }),
      onToggle: (open) => {
        this.host.querySelector<HTMLElement>('[data-an="findGames"]')?.setAttribute('aria-pressed', String(open));
      },
      onCloseWithFocus: () => {
        this.host.querySelector<HTMLElement>('[data-an="findGames"]')?.focus({ preventScroll: true });
      },
    });
    bindImagePaste(this.host, file => this.openEditor(file));
    document.addEventListener('paste', (e) => this.onPaste(e));
    this.host.addEventListener('dragover', e => {
      if (e.dataTransfer?.types.includes('Files')) e.preventDefault();
    });
    this.host.addEventListener('drop', e => {
      if (!e.dataTransfer?.files.length) return;
      e.preventDefault();
      const image = Array.from(e.dataTransfer.files).find(isBoardImage);
      if (image) this.openEditor(image);
      else this.deps.toast(tr('boardView.analysis.dropAPNGOrJPEGImage'));
    });
    this.chatDrawer = new CoachChatDrawer(
      this.$('anCoachChat'),
      {
        toggle: (open) => this.chat.set({ ...this.chat.state, open }),
        ask: (question, model) => this.askCoach(question, model),
        tell: (reply) => this.chat.tell(reply, spansToPlain(reply.answer, 'best', this.settings()), 'best', this.coachAbout()),
        clear: () => this.chat.reset(),
        playLine: (fen, line) => this.playCoachLine(fen, line),
        goTo: (about) => {
          if (this.tree.goTo(about.key)) this.render();
          else this.deps.toast(tr('boardView.analysis.thatLineStartsFromAPosition'));
        },
      },
      { scope: 'position', box: 'analysis', steady: true, placeholder: () => tr('boardView.analysis.askAboutThisPositionEG') },
    );
    this.host.addEventListener('click', (e) => this.onClick(e));
    this.host.addEventListener('change', (e) => this.onChange(e));
    this.host.addEventListener('input', (e) => {
      const field = e.target as HTMLTextAreaElement;
      if (field.id === 'anStudyComment') {
        const had = Boolean(this.tree.current.comment);
        this.tree.current.comment = field.value;
        if (had !== Boolean(field.value)) this.commentRev++;
      }
    });
    document.addEventListener('pointerdown', () => { this.tabbed = false; }, true);
    document.addEventListener('keydown', (e) => { if (e.key === 'Tab') this.tabbed = true; }, true);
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
      this.saveDialog?.close();
      this.live.stop();
      this.positionMatches?.deactivate();
      this.openingTracker.cancelPending();
      this.openingTranslator.sync(null);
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
        if (route.sourceGameId) {
          this.sourceGame = { gameId: route.sourceGameId, ply: route.sourcePly };
        }
      } else if (!tree) {
        this.deps.toast(tr('boardView.analysis.thatPositionIsNotAValid'));
      }
    }
    if (entered) {
      void this.studyAction(async () => { this.studies = await this.studyStore.list(); });
      this.positionMatches?.activate();
    }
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
            this.deps.toast(tr('boardView.analysis.thatPositionIsNotLegal'));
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
                r.valid ? [] : r.errors.length ? r.errors : [tr('boardView.analysis.theDesktopBackendRejectedThatPosition')],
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
      this.evalRevs.clear();
      this.evalsResetRev++;
      this.failed.clear();
      // A screenshot study's conversation must not travel as history with a later question.
      if (this.localOnly) this.chat.reset();
    }
    this.movesTreeKey = '';
    this.lastEngineHtml = '';
    this.localOnly = localOnly;
    this.tree = tree;
    this.openingTracker.reset(tree);
    this.lastRoutePosition = '';
    this.studyId = null;
    this.sourceGame = null;
    this.pasted = null;
    this.loadedTree = null;
    if (this.built) {
      this.$('anGameStatus').textContent = '';
      (this.$('anStudyName') as HTMLInputElement).value = '';
      this.studyStatus('');
    }
    this.forgetGrades();
    this.queue = [];
    this.stabilityPanel?.clear();
    this.stabilityMarks = new Map();
    this.orientation = tree.root.fen.split(' ')[1] === 'b' ? 'b' : 'w';
    this.provenance = localOnly ? Promise.resolve(true) : this.inheritProvenance();
  }

  /* ------------------------------------------------------------ pasted games */

  /** Ctrl+V on the board. Fields, open dialogs, files and text that is not chess keep their paste. */
  private onPaste(e: ClipboardEvent): void {
    if (!this.active || e.defaultPrevented || e.clipboardData?.files.length) return;
    if (isTextEntry(e.target as HTMLInputElement | null)) return;
    const dialogs = document.querySelectorAll('dialog[open], [aria-modal="true"], .eng-pop');
    if ([...dialogs].some((el) => el.getClientRects().length)) return;
    const text = e.clipboardData?.getData('text/plain') ?? '';
    if (!isForTheBoard(text)) return;
    if (readPastedText(text)) {
      e.preventDefault();
      void this.loadText(text);
    } else if (hasPgnTags(text)) {
      this.deps.toast(tr('boardView.analysis.couldNotReadAFENOr'));
    }
  }

  /** Put a pasted game or position on the board, without storing it. False when it cannot be read. */
  private async loadText(pasted: string): Promise<boolean> {
    const read = readPastedText(pasted);
    if (!read) return false;
    const before = this.tree;
    if (this.hasEdits() && !(await openConfirmModal({
      title: tr('boardView.analysis.discardUnsavedChanges'),
      text: tr('boardView.analysis.loadingDiscardsTheUnsaved'),
      confirmLabel: tr('boardView.analysis.discardAndLoad'),
      danger: true,
    }))) return true;
    if (before !== this.tree) return true;
    const { tree, text, game, more } = read;
    // An exported screenshot game says so in its header.
    this.reset(tree, pgnIsLocalOnly(text));
    this.loadedTree = snapshotStudyTree(tree);
    if (game) {
      this.pasted = { ...game, more, state: 'unsaved', error: '' };
      this.orientation = ownSide(game, this.deps.ownNames()) ?? this.orientation;
    }
    if (!this.built) return true;
    const panel = this.$('anLoad');
    const focused = panel.contains(document.activeElement);
    (this.$('anLoadText') as HTMLTextAreaElement).value = '';
    this.showLoadPanel(false);
    if (focused) this.focusTitle();
    this.render();
    this.$('anGameStatus').textContent = this.pasted
      ? `${this.pastedWho()}. ${this.pastedState()}`
      : tr('boardView.analysis.positionLoaded');
    return true;
  }

  private showLoadPanel(open: boolean): void {
    this.$('anLoad').hidden = !open;
    this.host.querySelector('.an-tools [data-an="load"]')!.setAttribute('aria-expanded', String(open));
  }

  private closeLoadPanel(): void {
    this.showLoadPanel(false);
    this.host.querySelector<HTMLElement>('.an-tools [data-an="load"]')!.focus();
  }

  /** Whether the board holds moves, comments or a name that the user added and did not save. */
  private hasEdits(): boolean {
    const saved = this.studies.find((item) => item.id === this.studyId);
    const draft = snapshotStudyTree(this.tree);
    const name = this.built ? this.studyName() : '';
    if (name !== (saved?.name ?? '')) return true;
    const start = saved?.tree ?? this.loadedTree;
    if (!start) return !!(draft.moves.length || draft.comment);
    return JSON.stringify({ ...draft, selected: 0 }) !== JSON.stringify({ ...start, selected: 0 });
  }

  /** Store the pasted game, as it was pasted, through the normal import. Only the button calls this. */
  private async savePasted(): Promise<void> {
    const game = this.pasted;
    if (!game || game.state !== 'unsaved') return;
    game.state = 'saving';
    game.error = '';
    this.renderPasted();
    try {
      // A board that turned out to come from a screenshot keeps that restriction in the library.
      const local = await this.provenance;
      const outcome = await this.deps.source.importPgn(local ? markPgnLocalOnly(game.pgn) : game.pgn);
      if (outcome.inserted) game.state = 'saved';
      else if (outcome.updated + outcome.duplicates) game.state = 'duplicate';
      else throw new Error(outcome.errors[0] ?? tr('libraryView.import.noGamesWereImported'));
      this.deps.gamesChanged();
    } catch (error) {
      game.state = 'unsaved';
      game.error = localizeError(error);
    }
    if (game !== this.pasted || !this.built) return;
    // The button goes away once the game is saved.
    if (game.state !== 'unsaved' && document.activeElement?.matches('[data-an="saveGame"]')) this.focusTitle();
    this.renderPasted();
    this.renderMoves();
    this.$('anGameStatus').textContent = this.pastedState();
  }

  /** The bar above the board then offers to save the game as pasted, so the other button needs its own name. */
  private pasteUnsaved(): boolean {
    return this.pasted?.state === 'unsaved' || this.pasted?.state === 'saving';
  }

  private pastedWho(): string {
    const game = this.pasted!;
    const player = (name: string, elo: number | null) => (elo ? `${name} (${elo})` : name);
    const players = `${player(game.white ?? tr('summary.white'), game.whiteElo)} – ${player(game.black ?? tr('summary.black'), game.blackElo)}`;
    return game.result ? `${players} · ${game.result}` : players;
  }

  private pastedState(): string {
    const game = this.pasted!;
    const state = {
      unsaved: tr('boardView.analysis.notSavedToYourLibrary'),
      saving: tr('boardView.analysis.savingToYourLibrary'),
      saved: tr('boardView.analysis.savedToYourLibrary'),
      duplicate: tr('boardView.analysis.alreadyInYourLibrary'),
    }[game.state];
    return [game.error, state, game.more ? tr('boardView.analysis.onlyTheFirstGame') : ''].filter(Boolean).join(' · ');
  }

  private renderPasted(): void {
    if (!this.built) return;
    const el = this.$('anGame');
    el.hidden = !this.pasted;
    if (!this.pasted) return;
    const who = this.$('anGameWho');
    who.textContent = who.title = this.pastedWho();
    const state = this.$('anGameState');
    state.textContent = state.title = this.pastedState();
    const save = el.querySelector<HTMLButtonElement>('[data-an="saveGame"]')!;
    save.hidden = this.pasted.state === 'saved' || this.pasted.state === 'duplicate';
    save.setAttribute('aria-disabled', String(this.pasted.state === 'saving'));
  }

  /* -------------------------------------------------------------- provenance */

  /**
   * A board opened from a screenshot-derived game or position keeps that restriction, including
   * for the moves then played on it, which the archive has never seen.
   */
  private async inheritProvenance(): Promise<boolean> {
    const tree = this.tree;
    await Promise.resolve(); // The caller names the source game after `reset`.
    if (tree !== this.tree) return true;
    let local: boolean;
    try {
      local = await this.deps.source.positionIsLocalOnly?.(tree.root.fen, this.sourceGame?.gameId ?? null) ?? false;
    } catch {
      local = true;
    }
    if (local && tree === this.tree) {
      this.localOnly = true;
      this.render();
    }
    return local;
  }

  /**
   * Call before these positions leave the board for Practice or a repertoire. The desktop records
   * screenshot-derived ones and keeps refusing to send them; if it cannot, this throws and the
   * handoff does not happen.
   */
  private async recordLocalOnly(fens: string[]): Promise<void> {
    const source = this.deps.source;
    const gameId = this.sourceGame?.gameId;
    const local = this.localOnly || (!!gameId && await source.gameIsLocalOnly?.(gameId) === true);
    if (local) await source.markLocalOnlyPositions?.(fens);
  }

  /* --------------------------------------------------------------- Ask Coach */

  private paintChat(): void {
    if (!this.chatDrawer) return;
    const { chat } = this;
    const settings = this.settings();
    if (!this.chatShown) {
      this.chatShown = true;
      // Without a model the questions are all there is, so they are in view from the start.
      if (!coachAiConfigured(settings)) chat.state = { ...chat.state, open: true };
    }
    // Kept, so a question to the model leaves out what no longer holds.
    chat.state = analysisTalk(chat.state, this.talks);
    const about = this.coachAbout();
    const { fen } = this.tree.current;
    const canAsk = !!this.deps.source.coachChat;
    const shown = this.chatPainted;
    const waiting = !!shown && shown.key !== about.key && shown.state === chat.state && !!this.deps.source.positionTalk
      && (this.settling(fen) || this.talkSearched.get(about.key) !== !!this.searched(fen));
    // The questions on screen are about the position before: not to be pressed any more.
    for (const part of this.$('anCoachChat').querySelectorAll('.cc-starters, .cc-next')) part.toggleAttribute('inert', waiting);
    if (waiting) return;
    this.chatPainted = { key: about.key, state: chat.state };
    this.chatDrawer.update(chat.state, settings, canAsk,
      analysisCoachView(chat.state, this.talks.get(about.key) ?? (shown ? [] : undefined), about, fen, this.searched(fen), settings, canAsk));
  }

  /** The search of a position, when a search it is: a tablebase result has no line to explain. */
  private searched(fen: string): PositionEvaluation | null {
    const ev = this.evals.get(fen);
    return ev && ev.source !== 'tablebase' ? { ...ev.evaluation, fen } : null;
  }

  /**
   * Hear what the coach has to say about the position on the board, again whenever its search or
   * the coach's voice has changed. One question at a time: an endless search reports often.
   */
  private async hearCoach(): Promise<void> {
    const ask = this.deps.source.positionTalk?.bind(this.deps.source);
    if (!ask || this.talkBusy) return;
    const node = this.tree.current;
    const evaluation = this.searched(node.fen);
    const before = node.parent ? this.searched(node.parent.fen) : null;
    const { coach_persona, coach_detail } = this.settings();
    const key = JSON.stringify([node.id, evaluation, before, coach_persona, coach_detail, documentLanguage()]);
    if (key === this.talkKey) return;
    this.talkKey = key;
    this.talkBusy = true;
    try {
      await this.hear(node, ask);
    } catch {
      this.talks.delete(node.id);
    } finally {
      this.talkBusy = false;
    }
    if (!this.active || !this.built) return;
    this.paintChat();
    void this.hearCoach();
  }

  private coachAbout(): CoachAbout {
    const node = this.tree.current;
    const label = node.parent
      ? `${node.parent.fen.split(' ')[5]}${node.parent.fen.split(' ')[1] === 'b' ? '\u2026' : '.'} ${node.san}`
      : tr(node.fen === START_FEN ? 'coachChat.aboutStart' : 'coachChat.aboutBoard');
    return { key: node.id, label, ply: node.ply };
  }

  /** A position chat about the board on screen; the shell gathers the engine facts itself. */
  private askCoach(question: string, model: string): void {
    void this.chat.ask(question, this.coachAbout(), {
      scope: 'position',
      fen: this.tree.current.fen,
      gameId: this.sourceGame?.gameId ?? null,
      ply: null,
      localOnly: this.localOnly,
      model: model || null,
    });
  }

  /** Play a verified chip's line from the position it was checked in, when that is on the board's line. */
  private playCoachLine(fen: string, ucis: string[]): void {
    const key = (f: string) => f.split(' ').slice(0, 4).join(' ');
    const current = this.tree.current;
    const start = key(current.fen) === key(fen) ? current : this.tree.line().find((n) => key(n.fen) === key(fen)) ?? null;
    if (!start) {
      this.deps.toast(tr('boardView.analysis.thatLineStartsFromAPosition'));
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

  /** Play the first engine line's move, as the engine card shows it. */
  private playBestMove(): void {
    const fen = this.tree.current.fen;
    const best = this.displayedEval(fen)?.evaluation.lines[0]?.uci;
    this.bestMoveFen = !best && this.settling(fen) ? fen : null;
    if (best) this.play(best);
  }

  private onClick(e: Event): void {
    this.bestMoveFen = null;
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
      if (!lines.length) return this.deps.toast(tr('boardView.analysis.noLegalContinuationAvailable'));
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
        case 'explorerOnline':
        case 'explorerOffline':
          this.onlineExplorer = action.dataset['action'] === 'explorerOnline';
          writeAnalysisOnlineExplorer(this.onlineExplorer);
          this.render(false);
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
      case 'badges':
        this.badges = !this.badgesOn();
        writeAnalysisBadges(this.badges);
        break;
      case 'flip': this.orientation = this.orientation === 'w' ? 'b' : 'w'; break;
      case 'reset': this.reset(new AnalysisTree()); break;
      case 'deeper': this.goDeeper(); break;
      case 'stability': this.stabilityPanel?.toggle(); break;
      case 'compare': this.comparePanel.toggle(); return;
      case 'findGames': this.positionMatches?.toggle(this.tree.current.fen, this.sourceGame?.gameId ?? null); return;
      case 'promote': this.tree.promote(target.closest<HTMLElement>('[data-id]')?.dataset['id'] ?? this.tree.current.id); break;
      case 'delete': this.tree.remove(this.tree.current.id); break;
      case 'image':
        pickBoardImage(file => this.openEditor(file));
        return;
      case 'editBoard':
        this.openEditor();
        return;
      case 'openEditor':
        this.showLoadPanel(false);
        this.openEditor();
        return;
      case 'copyFen':
        void navigator.clipboard?.writeText(this.tree.current.fen).then(
          () => this.deps.toast(tr('boardView.analysis.fenCopied')),
          () => this.deps.toast(tr('boardView.analysis.couldNotCopyTheFEN')),
        );
        return;
      case 'load': {
        if (this.$('anLoad').hidden) {
          this.showLoadPanel(true);
          this.$('anLoadError').textContent = '';
          this.$('anLoadText').focus();
        } else {
          this.closeLoadPanel();
        }
        return;
      }
      case 'loadApply':
        void this.loadText((this.$('anLoadText') as HTMLTextAreaElement).value).then((read) => {
          this.$('anLoadError').textContent = read ? '' : tr('boardView.analysis.couldNotReadAFENOr');
        });
        return;
      case 'saveGame':
        void this.savePasted();
        return;
      case 'saveBoardGame':
        this.openSaveGameDialog();
        return;
      case 'copyPgn':
        void this.copyText(this.studyPgn(), 'PGN');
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
        void this.studyAction(() => this.practisePosition());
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
        this.deps.toast(tr('boardView.analysis.thatIsNotAValidFEN'));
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
        () => { this.$('anLoadError').textContent = tr('boardView.analysis.couldNotReadTheFile'); },
      );
      t.value = '';
    }
  }

  private onKey(e: KeyboardEvent): void {
    const target = e.target as HTMLElement;
    if (e.key === 'Escape' && !this.$('anLoad').hidden && (target === document.body || target.closest('#anLoad, .an-tools [data-an="load"]'))) {
      e.preventDefault();
      this.closeLoadPanel();
      return;
    }
    const tag = target.tagName;
    if (e.key === ' ' && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && !target.closest('dialog, .eng-pop')) {
      // A control reached by keyboard keeps Space for itself; one that was only clicked does not.
      const control = target.closest('button, a, summary, [role="button"], input[type="checkbox"]');
      if (control ? !this.tabbed : !/^(INPUT|TEXTAREA|SELECT)$/.test(tag) && !target.isContentEditable) {
        e.preventDefault();
        if (!e.repeat) this.playBestMove();
        return;
      }
    }
    this.bestMoveFen = null;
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
    const fn = moves[e.key === 'F' ? 'f' : e.key];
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
      this.studyStatus(localizeError(error));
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
      this.studyStatus(tr('boardView.analysis.thisStudyCouldNotBeOpened'));
      return;
    }
    if (this.hasEdits()) {
      const discard = await openConfirmModal({
        title: tr('boardView.analysis.discardUnsavedChanges'),
        text: tr('boardView.analysis.openingAnotherStudyDiscardsTheUnsaved'),
        confirmLabel: tr('boardView.analysis.discardAndOpen'),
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

  private openSaveGameDialog(): void {
    if (!this.saveDialog) {
      this.saveDialog = new SaveGameDialog(this.deps.source, {
        onGamesChanged: () => this.deps.gamesChanged(),
        onOpenGame: (gameId) => this.deps.go({ name: 'review', gameId }),
        onFocusLost: () => this.focusTitle(),
      });
    }
    this.saveDialog.open({
      tree: this.tree,
      localOnly: this.localOnly,
      provenance: this.provenance,
      ownNames: this.deps.ownNames(),
    });
  }

  private async saveStudy(): Promise<void> {
    const name = this.studyName();
    if (!name) {
      this.$('anStudyName').focus();
      this.studyStatus(tr('boardView.analysis.enterAStudyName'));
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
    this.studyStatus(tr('boardView.analysis.studySaved'));
  }

  private async deleteStudy(): Promise<void> {
    const id = this.studyId;
    if (!id) return;
    const confirmed = await openConfirmModal({
      title: tr('boardView.analysis.deleteThisStudy'),
      text: tr('boardView.analysis.theStudyIsDeletedFromThis'),
      confirmLabel: tr('boardView.analysis.deleteStudy'),
      danger: true,
    });
    if (!confirmed) return;
    await this.studyStore.remove(id);
    this.studies = this.studies.filter((item) => item.id !== id);
    if (this.studyId === id) {
      this.reset(new AnalysisTree());
      this.render();
    }
    this.studyStatus(tr('boardView.analysis.studyDeleted'));
  }

  private async copyText(text: string, label: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.studyStatus(tr('boardView.analysis.copied', { value: label }));
    } catch {
      this.studyStatus(tr('boardView.analysis.couldNotCopyThe', { value: label }));
    }
  }

  private studyPgn(): string {
    const pgn = this.tree.toPgn(this.studyName() || 'OpenPly Study');
    return this.localOnly ? markPgnLocalOnly(pgn) : pgn;
  }

  private downloadStudy(): void {
    const name = this.studyName() || 'OpenPly Study';
    downloadPgnFile(this.studyPgn(), `${name.replace(/[<>:"/\\|?*\u0000-\u001F]/g, '_')}.pgn`, 'application/x-chess-pgn');
  }

  private async practisePosition(): Promise<void> {
    const fen = this.tree.current.fen;
    const userColor = fen.split(' ')[1] === 'b' ? 'b' : 'w';
    await this.recordLocalOnly(this.tree.line().map((node) => node.fen));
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
      this.studyStatus(tr('boardView.analysis.playALineBeforeAddingIt'));
      return;
    }
    const color = this.orientation;
    if (!line.some((node) => node.parent?.fen.split(' ')[1] === color)) {
      this.studyStatus(tr('boardView.analysis.flipTheBoardToChooseThe'));
      return;
    }
    const side = color === 'w' ? tr('summary.white') : tr('summary.black');
    const base = `${this.studyName() || tr('boardView.analysis.studyLine')} · ${side}`;
    const pgn = this.tree.linePgn();
    await this.recordLocalOnly(this.tree.line().map((node) => node.fen));
    const repertoires = await this.deps.source.practiceRepertoires();
    const names = new Set(repertoires.map((repertoire) => repertoire.name.toLowerCase()));
    let name = base;
    for (let n = 2; names.has(name.toLowerCase()); n++) name = `${base} (${n})`;
    const repertoire = await this.deps.source.practiceImportRepertoire(name, color, pgn, Math.min(40, line.length));
    if (!repertoire.positions.length) throw new Error(tr('boardView.analysis.theLineContainsNoRepertoireMoves'));
    this.studyStatus(tr('boardView.analysis.addedToPracticeOpenings', { value: name }));
  }

  private renderStudy(refresh = false): void {
    const select = this.$('anStudySelect') as HTMLSelectElement;
    if (refresh) {
      select.replaceChildren(new Option(tr('boardView.analysis.selectAStudy'), ''));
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

  /** The move list gets its own column when the window has room and the setting allows it. */
  fitColumns(): void {
    if (!this.built) return;
    const root = this.$('analysisRoot');
    if (!root.clientWidth) return;
    const two = this.settings().analysis_layout !== 'classic' && analysisColumns(root.clientWidth, window.innerWidth, window.innerHeight);
    root.dataset['movesCol'] = two ? 'yes' : 'no';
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
          this.setEval(job.fen, result);
          if (this.built && this.reviewMode) this.patchMovesForFen(job.fen);
        }
      } else {
        this.failed.add(job.fen);
      }
    } catch (e) {
      this.failed.add(job.fen);
      if (job.fen === this.tree.current.fen && job.depth > LOCAL_DEPTH) this.deps.toast(tr('boardView.analysis.couldNotAnalyse', { value: localizeError(e) }));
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
        const cloud = await src.cloudEvalFen(fen, this.sourceGame?.gameId ?? null);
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
      const report = await this.deps.source.reviewTablebase!(fen, this.sourceGame?.gameId ?? null);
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
      this.evals.forEach((v, k) => {
        if (v.source !== 'local') {
          this.evals.delete(k);
          this.evalRevs.delete(k);
        }
      });
      this.forgetGrades();
      this.evalsResetRev++;
      this.movesTreeKey = '';
      this.render();
    } catch (e) {
      this.deps.toast(tr('boardView.analysis.couldNotEnableTablebaseLookups', { value: localizeError(e) }));
    }
  }

  /** A search of this position is running or about to: its result will replace what is on screen. */
  private settling(fen: string): boolean {
    if (this.displayedEval(fen)) return false;
    return this.inFlight === fen || this.queue.some((job) => job.fen === fen) || (this.live.running && this.tree.current.fen === fen);
  }

  /**
   * Between a move and its result a card keeps what it shows instead of emptying, so the panel stays
   * still. It cannot be used meanwhile, as its moves belong to the position before.
   */
  private hold(id: keyof AnalysisView['painted'], waiting: boolean): boolean {
    const held = waiting && this.painted[id] === this.tree;
    const el = this.$(id);
    el.toggleAttribute('data-held', held);
    el.toggleAttribute('inert', held);
    return held;
  }

  private setEval(fen: string, result: NodeEval): void {
    this.evals.set(fen, result);
    this.evalRevs.set(fen, ++this.evalSeq);
    if (this.bestMoveFen === fen) {
      // After the caller has painted this result.
      queueMicrotask(() => {
        if (this.active && this.bestMoveFen === fen && this.tree.current.fen === fen) this.playBestMove();
      });
    }
  }

  private forgetGrades(): void {
    this.grades.clear();
    this.graded.clear();
    this.ungraded.clear();
    this.coachHtml = '';
  }

  /** One at a time: the move on the board first, then the others still without a grade. */
  private async askForGrade(node: AnalysisNode, input: BranchGradeInput, key: string): Promise<void> {
    const ask = this.deps.source.gradeBranchMove?.bind(this.deps.source);
    if (!ask || this.gradingNode) return;
    this.gradingNode = node;
    const tree = this.tree;
    const gameId = this.sourceGame?.gameId;
    let grade: Grade | null = null;
    try {
      const result = await ask({ ...input, game: gameId ? { ...input.game, id: gameId } : input.game });
      grade = { analysis: { ...result.analysis, ply: node.ply, think_ms: null, pressure: null }, note: result.note && { ...result.note, time: [] }, key };
    } catch (e) {
      // Keep an earlier backend grade. Asked again once a deeper search lands.
      grade = this.graded.get(node.id) ?? null;
      if (grade) grade = { ...grade, key };
      else if (tree === this.tree) this.ungraded.set(node.id, { key, error: localizeError(e) });
    }
    this.gradingNode = null;
    if (tree !== this.tree) {
      if (this.active && this.built && this.reviewMode) this.renderCoach();
      return;
    }
    if (grade) {
      this.graded.set(node.id, grade);
      this.ungraded.delete(node.id);
    }
    if (!this.active || !this.built || !this.reviewMode) return;
    this.renderCoach();
    this.patchMovesForFen(node.fen);
    // On to the next move of the line that has no grade yet.
    for (const other of this.tree.line()) {
      if (this.gradingNode) break;
      this.grade(other);
    }
  }

  private grade(node: AnalysisNode): Grade | null {
    if (!node.parent) return null;
    const before = this.evals.get(node.parent.fen);
    const terminal = terminalScore(node.fen);
    const after = this.evals.get(node.fen) ?? (terminal ? { evaluation: { fen: node.fen, depth: 0, lines: [] }, source: 'local' as const } : undefined);
    if (!before || !after) return null;
    const beforeRev = this.evalRevs.get(node.parent.fen) ?? 0;
    const afterRev = this.evalRevs.get(node.fen) ?? 0;
    const key = `${documentLanguage()}|${before.source}${before.evaluation.depth}:${beforeRev}|${after.source}${after.evaluation.depth}:${afterRev}`;
    const own = this.graded.get(node.id);
    if (own?.key === key) return own;
    const hit = this.grades.get(node.id);
    const input = {
      game: boardGame(this.tree.root.fen),
      ply: node.ply,
      uci: node.uci,
      san: node.san,
      fenBefore: node.parent.fen,
      before: before.evaluation,
      after: after.evaluation,
    };
    if (!before.evaluation.lines.length || (!after.evaluation.lines.length && !terminal)) return null;
    if (this.deps.source.gradeBranchMove) {
      if (this.ungraded.get(node.id)?.key !== key) void this.askForGrade(node, input, key);
      // A newer search changes little: the grade on screen stays until its successor is ready.
      return own ?? null;
    }
    // Without a backend to grade the move, a local estimate stands.
    if (hit?.key === key) return hit;
    const feedback = makeBranchFeedback(input);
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
        this.setEval(ev.fen, { evaluation: ev, source: 'local' });
      }
      this.board.arrows(ev.lines.slice(0, 2).map((line) => line.uci));
      this.renderEvalBar(this.displayedEval(ev.fen));
      if (this.reviewMode) {
        this.renderCoach();
        this.patchMovesForFen(ev.fen);
      }
    }
    this.renderEngine();
    void this.hearCoach();
  }

  private render(schedule = true): void {
    if (!this.built || !this.active) return;
    const node = this.tree.current;
    const toggle = this.host.querySelector<HTMLInputElement>('#anInfinite');
    if (toggle) toggle.checked = this.infinite;
    this.live.follow(this.deps.source, this.infinite ? node.fen : null, () => this.refreshLive());
    // Before painting, so that the cards know a result is on its way.
    if (schedule) this.schedule();
    this.comparePanel.setFen(node.fen);
    this.positionMatches?.setPosition(node.fen, this.sourceGame?.gameId ?? null);
    const root = this.$('analysisRoot');
    root.dataset['review'] = this.reviewMode ? 'on' : 'off';
    this.fitColumns();
    (this.$('anReview') as HTMLInputElement).checked = this.reviewMode;
    (this.$('anEngine') as HTMLInputElement).checked = this.engineOn;
    const badges = this.host.querySelector<HTMLButtonElement>('[data-an="badges"]')!;
    badges.disabled = !this.reviewMode;
    badges.setAttribute('aria-pressed', String(this.reviewMode && this.badgesOn()));
    const fenInput = this.$('anFen') as HTMLInputElement;
    if (document.activeElement !== fenInput) fenInput.value = node.fen;
    this.board.set(node.fen, this.orientation, node.uci ? [node.uci.slice(0, 2), node.uci.slice(2, 4)] : null);
    const ev = this.displayedEval(node.fen);
    this.board.arrows(ev ? ev.evaluation.lines.slice(0, 2).map((l) => l.uci) : []);
    this.renderEvalBar(ev);
    this.renderPasted();
    this.renderEngine();
    this.renderCoach();
    this.renderMoves();
    this.openingTracker.sync(this.tree, {
      wikibooksEnabled: this.settings().opening_wikibooks === true,
      localOnly: this.localOnly,
      gameId: this.sourceGame?.gameId ?? null,
    });
    this.renderStudy();
    this.renderTablebase();
    this.stabilityPanel?.refresh();
    this.paintChat();
    void this.hearCoach();
    this.explorer.update({ fen: node.fen, gameId: this.sourceGame?.gameId ?? null, open: !this.localOnly, online: this.onlineExplorer, tokenSaved: !!this.settings().lichess_explorer_token?.trim() });
  }

  private whiteScore(ev: NodeEval | undefined, fen?: string): Score | null {
    const targetFen = ev?.evaluation.fen ?? fen;
    const terminal = targetFen ? terminalScore(targetFen) : null;
    if (terminal && (!ev?.evaluation.lines[0] || terminal.kind === 'mate')) {
      return toWhitePov(terminal, targetFen!.split(' ')[1] === 'b' ? 'b' : 'w');
    }
    const line = ev?.evaluation.lines[0];
    if (!ev || !line) return null;
    return toWhitePov(line.score, ev.evaluation.fen.split(' ')[1] === 'b' ? 'b' : 'w');
  }

  private renderEvalBar(ev: NodeEval | undefined): void {
    const bar = this.$('anEvalbar');
    const score = this.whiteScore(ev, this.tree.current.fen);
    const pct = score ? whiteWinPct(score) : 50;
    bar.dataset['flip'] = String(this.orientation === 'b');
    if (this.hold('anEvalbar', !ev && this.settling(this.tree.current.fen))) return;
    if (ev) this.painted.anEvalbar = this.tree;
    (bar.querySelector('i') as HTMLElement).style.setProperty('--white', `${pct}%`);
    (bar.querySelector('span') as HTMLElement).textContent = score ? formatScore(score) : '';
  }

  private renderEngine(): void {
    const el = this.$('anEngineCard');
    const node = this.tree.current;
    const ev = this.displayedEval(node.fen);
    const busy = this.inFlight === node.fen;
    if (this.hold('anEngineCard', !ev && this.settling(node.fen))) {
      const status = el.querySelector('.an-engine-status');
      if (status) {
        status.textContent = tr('boardView.analysis.evaluating');
        this.lastEngineHtml = '';
      }
      return;
    }
    if (ev) this.painted.anEngineCard = this.tree;
    const score = this.whiteScore(ev, node.fen);
    const terminal = terminalScore(node.fen);
    const depth = ev && ev.source !== 'tablebase' && ev.evaluation.depth > 0 ? ` ${tr('boardView.analysis.depth', { value: ev.evaluation.depth })}` : '';
    const chip = ev ? `<span class="an-src is-${ev.source}">${SOURCE_LABEL[ev.source]}${depth}</span>` : '';
    const lines = ev
      ? ev.evaluation.lines.slice(0, 3).map((line) => {
          const white = toWhitePov(line.score, node.fen.split(' ')[1] === 'b' ? 'b' : 'w');
          const movesUci = candidateMoves(line.uci, line.pv);
          const sans = sanLine(node.fen, movesUci);
          const pv = escapeHtml(movesUci.slice(0, sans.length).join(' '));
          const moves = sans.map((san, i) => `<button class="an-pv-move" data-pv="${pv}" data-upto="${i + 1}">${escapeHtml(san)}</button>`).join('');
          return `<li><b class="an-score">${ev.source === 'tablebase' ? escapeHtml(this.tablebaseLabel(node.fen)) : formatScore(white)}</b><span class="an-pv">${moves || `<i>${tr('boardView.analysis.noMoves')}</i>`}</span></li>`;
        }).join('')
      : '';
    const status = this.infinite
      ? `${this.live.running ? tr('boardView.analysis.analysingContinuously') : escapeHtml(this.live.error || tr('boardView.analysis.searchFinished'))}`
      : busy
        ? tr('boardView.analysis.evaluating')
        : !ev && this.failed.has(node.fen)
          ? this.engineOn ? tr('boardView.analysis.noEvaluationAvailableForThisPosition') : tr('boardView.analysis.notInTheCloudTurnThe')
          : !ev && !this.engineOn && !this.settings().cloud_evals
            ? tr('boardView.analysis.turnOnTheEngineOrCloud')
            : '';
    const canDeeper = !this.infinite && !terminal && !!this.deps.source.analysePosition && !busy && !(ev?.source === 'local' && ev.evaluation.depth >= DEEP_DEPTH) && ev?.source !== 'tablebase';
    const html = `<header class="an-card-head"><h2>${score ? `<span class="an-big">${formatScore(score)}</span>` : tr('summary.evaluation')}</h2>${chip}${canDeeper ? `<button class="chip-btn" data-an="deeper" title="${tr('boardView.analysis.analyseWithTheLocalEngineTo', { value: DEEP_DEPTH })}">${icons.deepen(14)}<span>${tr('boardView.analysis.deeper')}</span></button>` : ''}</header><ol class="an-lines">${lines}</ol><div class="an-engine-foot">${lines ? `<button class="chip-btn" data-study-lines>${tr('boardView.analysis.previewLines')}</button>` : ''}<p class="an-muted an-engine-status">${status}</p></div>`;
    if (html === this.lastEngineHtml) return;
    this.lastEngineHtml = html;
    replaceHtml(el, html);
  }

  private tablebaseLabel(fen: string): string {
    const report = this.tablebase.get(fen);
    if (!report || report === 'error' || !report.outcome) return '';
    const n = report.dtm ?? report.dtz;
    return `${tablebaseOutcome(report.outcome)}${n != null && report.outcome !== 'draw' ? ` (${report.dtm != null ? 'DTM' : 'DTZ'} ${Math.abs(n)})` : ''}`;
  }

  private badgesOn(): boolean {
    return this.badges ?? this.settings().show_class_on_board;
  }

  private renderCoach(): void {
    const el = this.$('anCoach');
    const node = this.tree.current;
    const shown = this.reviewMode && this.badgesOn() ? this.grade(node) : null;
    this.board.badge(shown ? { square: node.uci.slice(2, 4), cls: shown.analysis.class } : null);
    el.hidden = !this.reviewMode;
    if (!this.reviewMode) return;
    const grade = this.grade(node);
    if (this.hold('anCoach', !!node.parent && !grade && (this.settling(node.fen) || this.settling(node.parent.fen) || !!this.gradingNode))) return;
    delete el.dataset['cls'];
    if (!node.parent) {
      const html = `<p class="an-muted">${tr('boardView.analysis.playOrStepToAMove')}</p>`;
      if (html !== this.coachHtml || !el.firstElementChild) {
        this.coachHtml = html;
        el.innerHTML = html;
      }
      return;
    }
    if (!grade) {
      const failed = this.ungraded.get(node.id);
      const text = failed
        ? tr('reviewAction.branchUnavailable', { error: escapeHtml(failed.error) })
        : tr('boardView.analysis.gradingBothPositionsNeedAnEvaluation', { value: escapeHtml(node.san) });
      const html = `<p class="an-muted">${text}</p>`;
      if (html !== this.coachHtml || !el.firstElementChild) {
        this.coachHtml = html;
        el.innerHTML = html;
      }
      return;
    }
    const s = this.settings();
    const p = grade.analysis;
    const note = grade.note;
    const head = note ? spansToHtml(note.headline, p.class, s) : tr('boardView.analysis.is', { value: escapeHtml(p.san), value2: escapeHtml(classLabel(s, p.class).toLowerCase()) });
    const parts: string[] = [];
    if (note?.why.length) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s)}</p>`);
    if (note?.missed?.length && p.best_class === 'great') parts.push(missedHtml(s, note));
    if (note?.better.length) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s)}</p>`);
    // Another mate is no better than the one played.
    const best = !node.san.endsWith('#') && p.best_uci && p.best_uci !== p.uci && node.parent ? playUci(node.parent.fen, p.best_uci)?.move.san : null;
    if (best && !note?.better.length) parts.push(`<p class="better">${tr('boardView.analysis.bestWas', { value: escapeHtml(best) })}</p>`);
    if (note?.aside?.length) parts.push(`<p class="aside">${spansToHtml(note.aside, p.class, s)}</p>`);
    if (note?.deeper.length) parts.push(deeperHtml(s, p, note));
    el.dataset['cls'] = p.class;
    this.painted.anCoach = this.tree;
    const html = `<header class="an-coach-head">${classBadge(p.class, 24, classLabel(s, p.class))}<h2>${head}</h2></header>${parts.join('')}`;
    if (html === this.coachHtml && el.firstElementChild) return;
    this.coachHtml = html;
    el.innerHTML = html;
  }

  /** Depth-stability dot for a move button, when the position's verdict is depth-sensitive. */
  private stabilityMark(n: AnalysisNode): string {
    const status = this.stabilityMarks.get(n.id);
    if (status === 'changing') {
      return `<span class="an-stab is-changing" title="${tr('boardView.analysis.verdictStillChangingAtTheDeepest')}" aria-label="${tr('boardView.analysis.depthSensitiveStillChanging')}"></span>`;
    }
    if (status === 'stabilized_deepest') {
      return `<span class="an-stab is-stabilized_deepest" title="${tr('boardView.analysis.stabilizedOnlyAtTheDeepestPass')}" aria-label="${tr('boardView.analysis.depthSensitiveStabilizedAtTheDeepest')}"></span>`;
    }
    return '';
  }

  private moveButtonParts(n: AnalysisNode, s: ReviewSettings): { label: string; inner: string } {
    const m = this.tree.moveNumber(n);
    const grade = this.reviewMode ? this.grade(n) : null;
    const badge = grade ? classBadge(grade.analysis.class, 14, classLabel(s, grade.analysis.class)) : '';
    const label = `${m.number}${m.white ? '.' : '...'} ${n.san}${grade ? `, ${classLabel(s, grade.analysis.class)}` : ''}${n.comment ? tr('boardView.analysis.withComment') : ''}`;
    const inner = `${badge}${escapeHtml(n.san)}${n.comment ? '<span aria-hidden="true"> ·</span>' : ''}${this.stabilityMark(n)}`;
    return { label, inner };
  }

  /** Update only the move button(s) whose grade depends on `fen`, avoiding a full tree rebuild. */
  private patchMovesForFen(fen: string): void {
    if (!this.movesTreeKey) {
      this.renderMoves();
      return;
    }
    const affected = this.nodesByFen.get(fen);
    if (!affected?.length) return;
    const s = this.settings();
    for (const node of affected) {
      const btn = this.movesBtnById.get(node.id);
      if (!btn) continue;
      const { label, inner } = this.moveButtonParts(node, s);
      if (btn.getAttribute('aria-label') !== label) btn.setAttribute('aria-label', label);
      if (btn.innerHTML !== inner) btn.innerHTML = inner;
    }
  }

  private renderMoves(): void {
    const el = this.$('anMoves');
    const tree = this.tree;
    const s = this.settings();
    const current = tree.current;
    const treeKey = `${documentLanguage()}|${tree.root.id}|${tree.revision}|${this.commentRev}|${this.reviewMode}|${this.stabilityRev}|${this.evalsResetRev}|${this.pasteUnsaved()}|${JSON.stringify(s.class_labels)}`;
    const inSide = !!(current.parent && current.parent.children[0] !== current);

    if (treeKey === this.movesTreeKey) {
      if (current.id !== this.movesCurrentId) {
        const prevBtn = this.movesBtnById.get(this.movesCurrentId);
        if (prevBtn) {
          prevBtn.classList.remove('is-current');
          prevBtn.removeAttribute('aria-current');
        }
        const nextBtn = this.movesBtnById.get(current.id);
        if (nextBtn) {
          nextBtn.classList.add('is-current');
          nextBtn.setAttribute('aria-current', 'true');
        }
        this.movesCurrentId = current.id;
        const promote = el.querySelector<HTMLButtonElement>('[data-an="promote"]');
        const del = el.querySelector<HTMLButtonElement>('[data-an="delete"]');
        const disabledFocused = (promote && document.activeElement === promote && !inSide)
          || (del && document.activeElement === del && !current.parent);
        if (promote) promote.disabled = !inSide;
        if (del) del.disabled = !current.parent;
        if (disabledFocused) {
          if (!el.hasAttribute('tabindex')) el.tabIndex = -1;
          el.focus({ preventScroll: true });
        }
        if (nextBtn) {
          const list = el.querySelector<HTMLElement>('.an-movetext');
          if (list) {
            const move = nextBtn.getBoundingClientRect();
            const box = list.getBoundingClientRect();
            if (move.top < box.top) list.scrollTop -= box.top - move.top;
            else if (move.bottom > box.bottom) list.scrollTop += move.bottom - box.bottom;
          }
        }
      }
      return;
    }

    const byFen = new Map<string, AnalysisNode[]>();
    const indexNode = (fen: string, node: AnalysisNode): void => {
      let bucket = byFen.get(fen);
      if (!bucket) {
        bucket = [];
        byFen.set(fen, bucket);
      }
      bucket.push(node);
    };
    const cell = (n: AnalysisNode, forceNumber: boolean): string => {
      indexNode(n.fen, n);
      if (n.parent && n.parent.fen !== n.fen) indexNode(n.parent.fen, n);
      const m = tree.moveNumber(n);
      const num = m.white ? `<span class="an-n">${m.number}.</span>` : forceNumber ? `<span class="an-n">${m.number}…</span>` : '';
      const { label, inner } = this.moveButtonParts(n, s);
      return `${num}<button class="an-move${n === current ? ' is-current' : ''}" data-node="${n.id}" aria-label="${escapeHtml(label)}"${n === current ? ' aria-current="true"' : ''}>${inner}</button>`;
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
    const body = `<div class="an-movetext"${tree.root.children.length ? '' : ' tabindex="0"'}>${tree.root.children.length
      ? line(tree.root, true, 0)
      : `<p class="an-muted">${tr('boardView.analysis.movePiecesOnTheBoardTo')}</p>`}</div>`;
    // Always there, so that the first move or a side line does not push the cards below down.
    const tools = `<div class="an-move-tools"><button class="chip-btn" data-an="promote"${inSide ? '' : ' disabled'}>${icons.gitBranch(14)}<span>${tr('boardView.analysis.makeMainLine')}</span></button><button class="chip-btn" data-an="delete"${current.parent ? '' : ' disabled'}>${icons.trash(14)}<span>${tr('boardView.analysis.deleteFromHere')}</span></button><button class="chip-btn" data-an="saveBoardGame" title="${escapeHtml(tr('boardView.analysis.saveGame.titleHint'))}">${icons.download(14)}<span>${tr(this.pasteUnsaved() ? 'boardView.analysis.saveGame.withDetails' : 'settings.saveToLibrary')}</span></button></div>`;
    const scroll = el.querySelector('.an-movetext')?.scrollTop ?? 0;
    replaceHtml(el, `<header class="an-card-head"><h2>${tr('boardView.analysis.moves')}</h2></header>${body}${tools}`);
    this.movesTreeKey = treeKey;
    this.movesCurrentId = current.id;
    this.nodesByFen = byFen;
    this.movesBtnById = new Map();
    for (const btn of el.querySelectorAll<HTMLButtonElement>('.an-move[data-node]')) {
      this.movesBtnById.set(btn.dataset['node']!, btn);
    }
    // Only the list scrolls: scrollIntoView would move the whole panel along with it.
    const list = el.querySelector<HTMLElement>('.an-movetext')!;
    list.scrollTop = scroll;
    const move = this.movesBtnById.get(current.id)?.getBoundingClientRect();
    if (!move) return;
    const box = list.getBoundingClientRect();
    if (move.top < box.top) list.scrollTop -= box.top - move.top;
    else if (move.bottom > box.bottom) list.scrollTop += move.bottom - box.bottom;
  }

  private toggleOpeningPanel(): void {
    this.openingCollapsed = !this.openingCollapsed;
    writeAnalysisOpeningCollapsed(this.openingCollapsed);
    this.renderOpening();
  }

  private renderOpening(): void {
    if (!this.active || !this.built || !this.openingPanel) return;
    const { snapshot } = this.openingTracker;
    const online = this.settings().opening_wikibooks === true && !this.localOnly && snapshot.standardStart;
    const language = documentLanguage();
    const target = online ? translationTarget(this.settings(), language, this.deps.source) : null;
    this.openingTranslator.sync(target && snapshot.wikibooks ? {
      request: { moves: snapshot.moves, fen: this.tree.current.fen, game_id: this.sourceGame?.gameId ?? null, language },
      source: snapshot.wikibooks.text,
      target,
    } : null);
    this.openingPanel.update({
      snapshot,
      collapsed: this.openingCollapsed,
      online,
      translatable: target !== null,
      translation: this.openingTranslator.view,
    });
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
    const held = this.hold('anTablebase', !report);
    if (report) this.painted.anTablebase = this.tree;
    if (!report) {
      if (!held) replaceHtml(el, `<header class="an-card-head"><h2>${tr('boardView.analysis.tablebaseMore', { value: icons.tablebase(16) })}</h2></header><p class="an-muted">${tr('boardView.analysis.checkingTheSyzygyTablebase')}</p>`);
      if (!this.queue.some((j) => j.fen === fen) && this.inFlight !== fen) void this.readTablebase(fen).then(() => this.render(false));
      return;
    }
    if (report === 'error') {
      replaceHtml(el, `<header class="an-card-head"><h2>${tr('boardView.analysis.tablebaseMore', { value: icons.tablebase(16) })}</h2></header><p class="an-muted">${tr('boardView.analysis.theTablebaseCouldNotBeReached')}</p>`);
      return;
    }
    if (report.requires_opt_in) {
      replaceHtml(el, `<header class="an-card-head"><h2>${tr('boardView.analysis.tablebaseMore', { value: icons.tablebase(16) })}</h2></header><p class="an-muted">${escapeHtml(report.reason ?? tr('boardView.analysis.tablebaseLookupsAreOff'))}</p><button class="chip-btn" data-primary data-action="enableTablebase">${tr('boardView.analysis.enableTablebaseLookup')}</button>`);
      return;
    }
    const rows = report.moves.map((m) => `<tr><td><button class="link" data-action="playTablebaseMove" data-uci="${escapeHtml(m.uci)}">${escapeHtml(m.san)}</button></td><td><span class="tb-outcome is-${escapeHtml(m.outcome)}">${escapeHtml(tablebaseOutcome(m.outcome))}</span></td><td>${m.dtz ?? '–'}</td><td>${m.dtm ?? '–'}</td></tr>`).join('');
    replaceHtml(el, `<header class="an-card-head"><h2>${tr('boardView.analysis.tablebaseMore', { value: icons.tablebase(16) })}</h2>${report.outcome ? `<span class="tb-outcome is-${escapeHtml(report.outcome)}">${escapeHtml(this.tablebaseLabel(fen))}</span>` : ''}</header>${rows ? `<div class="po-table-wrap"><table class="po-table"><thead><tr><th>${tr('insights.move')}</th><th>${tr('boardView.analysis.result')}</th><th>DTZ</th><th>DTM</th></tr></thead><tbody>${rows}</tbody></table></div>` : ''}`);
  }
}
