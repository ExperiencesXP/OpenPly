import { readDeeperPinned } from '../data/coachPrefs';
import type {
  AnalysisPhase,
  AnalysisProgress,
  ContinuousStatus,
  PositionLookupResult,
  QueueSnapshot,
  ReviewTablebaseReport,
} from '../data/appTypes';
import type { ReplySample } from '../logic/risky';
import type { NavFilter } from '../logic/nav';
import type { LayoutMetrics } from '../logic/layout';
import { readVariationLines } from '../data/reviewPrefs';
import type { BranchFeedback } from '../logic/branch';
import type { CompareState } from '../logic/compare';
import type { ThreatViewState } from '../logic/threat';
import type { WhyNotState } from '../logic/whyNot';
import type { CoachChatState } from '../logic/coachChat';
import type { PlayoutComparison } from '../logic/playout';
import type { SpoilerFreeState } from '../logic/spoilerFree';
import type { GradeChange } from '../logic/gradeExplain';
import type { AnalysisDepth } from '../data/types';
import type { InsightsReport } from '../data/insightsTypes';
import type { TrainingAdd } from '../data/puzzleTypes';
import type { ReviewSession, SessionSetup } from '../logic/session';
import type { DecisionJournalState } from '../logic/decisionJournal';
import type { ReviewProgress } from '../logic/reviewProgress';
import type { GuideState } from '../logic/guide';

/** The insights report behind the review's personal context, for one game. */
export interface PersonalContext {
  gameId: string;
  report: InsightsReport;
  /** When it arrived: views key their caches on this, since reports may lack a timestamp. */
  loadedAt: number;
}
import { computeLayout } from '../logic/layout';
import { emptyCoachChat } from '../logic/coachChat';
import type { RichNote } from './noteRewriter';
import {
  DEFAULT_SETTINGS,
  type Arrow,
  type CoachNote,
  type Color,
  type EvaluationSource,
  type Game,
  type GameResult,
  type MoveRecord,
  type OwnerSide,
  type PlyAnalysis,
  type PositionEvaluation,
  type ReviewBundle,
  type ReviewSettings,
  type Score,
  type Span,
} from '../data/types';

/** A short line played on the board from a coach button (Show, Best, Show idea, ...). */
export interface Variation {
  kind: 'show' | 'best' | 'visual' | 'preview';
  /** Positions: fens[0] is the start, fens[i] is after i moves. */
  fens: string[];
  ucis: string[];
  sans: string[];
  idx: number;
  label: string;
  /** Text shown in the card while the line is on the board. */
  note: Span[];
  arrows: Arrow[];
}

export type RetryStatus = 'try' | 'wrong' | 'solved' | 'revealed';

export interface RetryState {
  ply: number;
  status: RetryStatus;
  attempts: number;
  hintShown: boolean;
  /** The last wrong attempt (UCI), drawn briefly. */
  lastWrong: string | null;
  /** Verdict of the accepted move. */
  solvedWith: string | null;
}

export interface ExploreStep {
  fen: string;
  lastMove: [string, string] | null;
  /** Evaluation of this FEN; null until a new branch position has been analysed. */
  evaluation: PositionEvaluation | null;
  /** Move feedback; null for the mainline root or an explicit Explorer board with no move. */
  feedback: BranchFeedback | null;
}

export interface ExploreState {
  fen: string;
  lastMove: [string, string] | null;
  history: ExploreStep[];
  /** Moves stepped back from, still part of the line until another move is played. */
  future?: ExploreStep[];
  /** Ply of the review the board was branched from. */
  from: number;
  evaluation: PositionEvaluation | null;
  feedback: BranchFeedback | null;
}

export interface PendingPromotion {
  from: string;
  to: string;
  color: Color;
  /** Where the attempt came from. */
  context: 'retry' | 'explore' | 'guess' | 'playout' | 'spoiler' | 'journal' | 'whynot';
}

export interface PlayoutState {
  fromPly: number;
  startFen: string;
  userColor: Color;
  rating: number | null;
  fen: string;
  moves: MoveRecord[];
  lastMove: [string, string] | null;
  hintArrow: Arrow | null;
  busy: boolean;
  finished: boolean;
  result: GameResult;
  feedback: string;
  comparison: PlayoutComparison | null;
  inspect: { side: 'original' | 'practice'; offset: number } | null;
}

export interface TablebasePanelState {
  open: boolean;
  loading: boolean;
  fen: string;
  report: ReviewTablebaseReport | null;
  error: string | null;
}

export interface PositionMatchesState {
  open: boolean;
  loading: boolean;
  fen: string;
  result: PositionLookupResult | null;
  error: string | null;
}

export interface PinnedBoardState {
  fen: string;
  ply: number;
  label: string;
  lastMove: [string, string] | null;
  score: Score | null;
  fromBranch: boolean;
}

/** A game opened before it has an analysis: what the review shows while the engine works. */
export interface PendingGame {
  id: string;
  /** Header data once `get_game` answered. */
  game: Game | null;
  phase: 'loading' | 'requesting' | 'queued' | 'running' | 'failed' | 'cancelled' | 'noengine';
  message: string | null;
  /** Latest `analysis-progress` for this game. */
  progress: AnalysisProgress | null;
}

/** Live state of the analysis of the open game (partial results are already on screen). */
export interface AnalysisLive {
  status: AnalysisPhase;
  pass: number;
  index: number | null;
  total: number;
  depth: number;
  /** Time budget per position (ms) in Time mode. */
  searchMs?: number | null;
  /** How deep the running request goes; absent from older shells. */
  target?: AnalysisDepth;
}

/** Plies whose class changed in the last refinement; the UI animates them once. */
export interface ChangedPlies {
  plies: number[];
  stamp: number;
}

export interface CloudGrade {
  analysis: PlyAnalysis;
  note: CoachNote | null;
  /** True once the backend's mainline grader confirmed the provisional local grade. */
  confirmed: boolean;
  /** Provenance of the evaluation behind this grade (`'desktop'`, `'lichess'`, etc.). */
  source?: EvaluationSource;
}

export interface AppState {
  games: { id: string; title: string; subtitle: string }[];
  gameId: string;
  bundle: ReviewBundle | null;
  cloudPreview: Record<number, PositionEvaluation | null>;
  cloudPreviewSources?: Record<number, EvaluationSource>;
  /**
   * Provisional grades for the opening moves the Lichess cloud covers, keyed by ply (1-based),
   * shown until the first local analysis pass lands.
   */
  cloudGrades: Record<number, CloudGrade>;
  positionPreviews: Record<number, PositionEvaluation>;
  checkingCoverage: boolean;
  searchingPosition: boolean;
  savingRepertoireReply: boolean;
  guess: { uci: string | null; after: PositionEvaluation | null } | null;
  loadError: string | null;
  pending: PendingGame | null;
  analysis: AnalysisLive | null;
  /** Continuous open-game deepening status, when supported by the source. */
  continuous: ContinuousStatus | null;
  /** Latest queue snapshot for the pending-analysis bar; null on older shells. */
  analysisQueue: QueueSnapshot | null;
  changed: ChangedPlies;
  settings: ReviewSettings;
  screen: 'summary' | 'review';
  /** 0 = start position, n = after ply n. */
  ply: number;
  flipped: boolean;
  autoplay: boolean;
  coachCollapsed: boolean;
  deeperOpen: boolean;
  /** The "More" section is pinned open: navigation keeps it open instead of closing it. */
  deeperPinned: boolean;
  clockOverlay: boolean;
  settingsOpen: boolean;
  gamePickerOpen: boolean;
  filter: NavFilter | null;
  /** The key-moments guide, while it is open. Exclusive with `filter`: both choose the stops. */
  guide: GuideState | null;
  variation: Variation | null;
  retry: RetryState | null;
  explore: ExploreState | null;
  /** The engine's two best lines beside an explored variation, and the search behind them. */
  variationLines: { on: boolean; evaluation: PositionEvaluation | null };
  promotion: PendingPromotion | null;
  /** Plies solved by Retry this session: they feed the adjusted accuracy. */
  retried: number[];
  hover: { uci?: string; square?: string } | null;
  layout: LayoutMetrics;
  expanded: Record<string, boolean>;
  /** Transient one-line message under the controls / in the card (kept short). */
  toast: string | null;
  /** The owner's own history at this game's speed (habits, usual level); null until loaded. */
  personal: PersonalContext | null;
  /** Historical replies keyed by resulting FEN and refutation, scoped to the open game. */
  trickySamples: Record<string, ReplySample[] | null>;
  /** "Train this position" results this session, by `gameId:ply`; `busy` while a request runs. */
  training: Record<string, TrainingAdd | 'busy'>;
  /** Review across games: the running session (kept while its games open) and its setup panel. */
  session: ReviewSession | null;
  sessionSetup: SessionSetup;
  compare: CompareState | null;
  threat: ThreatViewState | null;
  /** "Ask why not…": an engine-checked verdict on any legal candidate (never edits the game). */
  whyNot: WhyNotState | null;
  /** The opt-in "Ask Coach" drawer (hidden unless Coach AI is configured). */
  coachChat: CoachChatState;
  /** Checked rewrites of the built-in notes (opt-in), by `richNoteKey`. */
  richNotes: Readonly<Record<string, RichNote>>;
  /** The user asked for the built-in notes back; applies to every move until they switch again. */
  richNotesHidden: boolean;
  playout: PlayoutState | null;
  spoilerFree: SpoilerFreeState | null;
  tablebase: TablebasePanelState;
  positionMatches: PositionMatchesState;
  /** "Why this grade?"; null until the reader opens or closes it (read through `gradeExplainShown`). */
  gradeExplainOpen: boolean | null;
  gradeChanges: Record<number, GradeChange>;
  pinnedBoard: PinnedBoardState | null;
  exportOpen: boolean;
  /** Session-only owner side override when game_owner_scope === 'session'. */
  sessionOwnerOverride: OwnerSide | null;
  /** Decision journal and longitudinal calibration state. */
  decisionJournal: DecisionJournalState | null;
  /** Persisted resumable review session progress for the open game. */
  reviewProgress: ReviewProgress | null;
}

export function initialState(width: number, height: number): AppState {
  return {
    games: [],
    gameId: '',
    bundle: null,
    cloudPreview: {},
    cloudPreviewSources: {},
    cloudGrades: {},
    positionPreviews: {},
    checkingCoverage: false,
    searchingPosition: false,
    savingRepertoireReply: false,
    guess: null,
    loadError: null,
    pending: null,
    analysis: null,
    continuous: null,
    analysisQueue: null,
    changed: { plies: [], stamp: 0 },
    settings: { ...DEFAULT_SETTINGS },
    screen: 'summary',
    ply: 0,
    flipped: false,
    autoplay: false,
    coachCollapsed: false,
    deeperOpen: readDeeperPinned(),
    deeperPinned: readDeeperPinned(),
    clockOverlay: true,
    settingsOpen: false,
    gamePickerOpen: false,
    filter: null,
    guide: null,
    variation: null,
    retry: null,
    explore: null,
    variationLines: { on: readVariationLines(), evaluation: null },
    promotion: null,
    retried: [],
    hover: null,
    layout: computeLayout(width, height),
    expanded: {},
    toast: null,
    personal: null,
    trickySamples: {},
    training: {},
    session: null,
    sessionSetup: { open: false, spec: { kind: 'blunders', scope: 'recent' }, loading: false, error: null },
    compare: null,
    threat: null,
    whyNot: null,
    coachChat: emptyCoachChat(),
    richNotes: {},
    richNotesHidden: false,
    playout: null,
    spoilerFree: null,
    tablebase: { open: false, loading: false, fen: '', report: null, error: null },
    positionMatches: { open: false, loading: false, fen: '', result: null, error: null },
    gradeExplainOpen: null,
    gradeChanges: {},
    pinnedBoard: null,
    exportOpen: false,
    sessionOwnerOverride: null,
    decisionJournal: null,
    reviewProgress: null,
  };
}

type Listener = (s: AppState, prev: AppState) => void;

export class Store {
  state: AppState;
  private listeners = new Set<Listener>();
  private pending: AppState | null = null;
  private scheduled = false;

  constructor(initial: AppState) {
    this.state = initial;
  }

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /** Merge a patch and notify (batched to one notification per frame). */
  set(patch: Partial<AppState>): void {
    const prev = this.pending ?? this.state;
    this.state = { ...this.state, ...patch };
    if (!this.scheduled) {
      this.pending = prev;
      this.scheduled = true;
      queueMicrotask(() => this.flush());
    }
  }

  private flush(): void {
    this.scheduled = false;
    const prev = this.pending as AppState;
    this.pending = null;
    for (const l of this.listeners) l(this.state, prev);
  }
}
