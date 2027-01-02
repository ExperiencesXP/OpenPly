import { localizeError } from '../i18n/errors';
import { languageChoice, languages, onLocaleChange, setLanguage, t as tr } from '../i18n';
import { keepTabInView } from './tabs';
import type { AppSource, EngineStatus, LinkBrowserId, RemoteBranch, Unsubscribe, UpdaterStatus } from '../data/appTypes';
import type { ReviewSettings, UpdateMode } from '../data/types';
import { DEFAULT_BOUNDARY_MARGIN_PCT, DEFAULT_DEPTHS, MAX_BOUNDARY_MARGIN_PCT, baseName, engineHealth, pastedEnginePath, stockfishSetup, validateBoundaryMargin, validateDepths } from '../logic/engine';
import { formatSeconds, validateTimeLimits } from '../logic/timedAnalysis';
import { DEFAULT_MISS_DELAY, validateMissDelay } from '../logic/missDelay';
import { chromiumInstallId, isLinkBrowserId, knownChromiumExtensionId } from '../logic/linkBrowsers';
import { currentSection, isAtBottom, isScrollKey, sectionScrollTop } from '../logic/scroll';
import type { Route } from '../logic/router';
import type { Controller } from '../state/actions';
import type { AccountsModel } from '../state/accounts';
import type { LiveModel } from '../state/live';
import { AccountsPanel } from './accounts';
import type { Tips } from './tips';
import { escapeHtml, icons } from './icons';
import { DiagnosticsPanel } from './diagnosticsSettings';
import { emptyLinkState, linkSection, type LinkJob, type LinkSectionState } from './linkSettings';
import { openConfirmModal, openWarningModal } from './modal';
import { backupSection, emptyBackupState, type BackupSectionState } from './backupSettings';
import { collectWebPreferences } from '../data/webPrefs';
import {
  analysisSection,
  appearanceSection,
  boardCoachSection,
  classNamesSection,
  cloudSection,
  handleLabelChange,
  handleSettingsAction,
  handleVoiceChange,
  handleVoiceInput,
  handleVolumeChange,
  handleVolumeInput,
  layersSection,
  queueSection,
  voiceSection,
} from './settings';
import { aboutSection } from './aboutSection';
import { formatBytes, updaterSection, validateBranchName, type UpdateSectionState } from './updateSettings';
import { engineAdvancedSection, validateEngineUciForm, validateSyzygyFolderInput } from './engineOptionsSettings';
import { lichessTokenSection, validateLichessSyncToken, type LichessTokenSectionState } from './lichessTokenSettings';
import { addModelPatch, CoachAiSetup, coachAiPatch, coachAiSection, defaultPatch, pinPatch, useOllamaPatch, type CoachModelsState } from './coachAiSettings';
import { voicePanelKey, voiceSettingsLanguage } from './voiceSettings';
import { scrollBehavior } from './motion';
import type { InstallerLayout } from './engineInstall';

interface Deps {
  source: AppSource;
  installHtml(layout: InstallerLayout): string;
  engineChanged(): void;
  /** Whether the engine is searching right now. */
  engineSearching(): boolean;
  ctl: Controller;
  accounts: AccountsModel;
  live: LiveModel;
  go(route: Route): void;
  openShortcuts(): void;
  tips: Pick<Tips, 'enabled' | 'setEnabled' | 'restart' | 'startTour' | 'openSpeed'>;
}

interface Section {
  id: string;
  title: string;
  el: HTMLElement;
  /** What the section's markup depends on; it is rebuilt only when this changes. */
  key(): string;
  html(): string;
  after?(): void;
}

const sections = (): [string, string][] => [
  ['engine', tr('engine.dialog')],
  ['cloud', tr('settings.cloud')],
  ['coachai', 'Coach AI'],
  ['analysis', tr('nav.analysis')],
  ['review', tr('nav.review')],
  ['puzzles', tr('training.puzzles.puzzles')],
  ['voice', tr('settings.voice')],
  ['appearance', tr('settings.appearance')],
  ['tips', tr('tips.section')],
  ['names', tr('settings.classNames')],
  ['accounts', tr('settings.accounts')],
  ['link', 'Ply Link'],
  ['live', tr('settings.duringGames')],
  ['backup', tr('settings.backup')],
  ['updates', tr('settings.updates')],
  ['diagnostics', tr('diagnostics.title')],
  ['about', tr('about.title')],
];

/** The manual engine and comparison-engine path fields. Browsing only fills the field. */
export function enginePathFieldsHtml(
  settings: Pick<ReviewSettings, 'engine_path' | 'engine_compare_path'>,
  canPickEngine: boolean,
  canPickCompare: boolean,
): string {
  return `<div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('settings.engineFile')}</span><span class="set-hint">${tr('settings.engineFileHelp')}</span></div>
    <form class="inline-form" data-form="enginePath"><label class="field"><span class="sr-only">${tr('settings.enginePath')}</span><input name="path" type="text" value="${escapeHtml(settings.engine_path ?? '')}" placeholder="C:\\Chess\\stockfish\\stockfish.exe" spellcheck="false" autocomplete="off" aria-label="${tr('settings.enginePath')}" /></label>${canPickEngine ? `<button class="chip-btn" type="button" data-action="pickEngine">${escapeHtml(tr('engineInstall.browse'))}</button>` : ''}<button class="chip-btn" type="submit" data-primary>${tr('settings.useThisFile')}</button><button class="chip-btn" type="button" data-action="clearEnginePath" ${settings.engine_path ? '' : 'disabled'}>${tr('settings.searchAutomatically')}</button></form></div>
    <div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('settings.comparisonEngine')}</span><span class="set-hint">${tr('settings.comparisonEngineHelp')}</span></div>
    <form class="inline-form" data-form="compareEnginePath"><label class="field"><span class="sr-only">${tr('settings.comparisonEnginePath')}</span><input name="comparePath" type="text" value="${escapeHtml(settings.engine_compare_path ?? '')}" placeholder="C:\\Chess\\lc0\\lc0.exe" spellcheck="false" autocomplete="off" aria-label="${tr('settings.comparisonEnginePath')}" /></label>${canPickCompare ? `<button class="chip-btn" type="button" data-action="pickCompareEngine">${escapeHtml(tr('engineInstall.browse'))}</button>` : ''}<button class="chip-btn" type="submit" data-primary>${tr('settings.useThisFile')}</button><button class="chip-btn" type="button" data-action="clearCompareEnginePath" ${settings.engine_compare_path ? '' : 'disabled'}>${tr('settings.clear')}</button></form></div>`;
}

/** Fill one path field from a desktop picker. A cancelled or failed picker leaves the field as typed. */
export async function fillPickedPath(
  host: Pick<HTMLElement, 'querySelector'>,
  selector: string,
  pick: (() => Promise<string | null>) | undefined,
  onError: () => void,
): Promise<void> {
  if (!pick) return;
  try {
    const path = await pick();
    const input = host.querySelector<HTMLInputElement>(selector);
    if (path && input) {
      input.value = path;
      input.focus();
    }
  } catch {
    onError();
  }
}

/** Everything configurable: review, engine, accounts, the Ply Link host, during-game opt-in and updates. */
export class SettingsView {
  private engine: EngineStatus | null = null;
  private engineError: string | null = null;
  private engineMsg: { ok: boolean; text: string } | null = null;
  private analysisMsg: { ok: boolean; text: string } | null = null;
  private engineAdvancedOpen = false;
  private puzzleMsg: { ok: boolean; text: string } | null = null;
  private link: LinkSectionState = emptyLinkState();
  private liveBusy = false;
  private coachAiMsg: { ok: boolean; text: string } | null = null;
  private coachAiModels: CoachModelsState | null = null;
  private coachAiModelsTicket = 0;
  private readonly coachAiSetup: CoachAiSetup;
  private liveError: string | null = null;
  private lichessToken: LichessTokenSectionState = { open: false, msg: null };
  private lichessTokenKey = '';
  private backup: BackupSectionState = emptyBackupState();
  private readonly diagnostics: DiagnosticsPanel;
  private update: UpdateSectionState = {
    status: null,
    branches: [],
    checking: false,
    loadingBranches: false,
    error: null,
    msg: null,
    advancedOpen: false,
  };
  private unlistenUpdater: Unsubscribe | null = null;
  private prereqsChecked = false;
  private sections: Section[] = [];
  private keys = new Map<string, string>();
  private panel: AccountsPanel | null = null;
  private active = false;
  private refreshTimer: number | null = null;
  private scrollFrame: number | null = null;
  /** The section last jumped to, held until the reader scrolls or moves elsewhere. */
  private requested: string | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private onKeyDown: ((e: KeyboardEvent) => void) | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: Deps,
  ) {
    this.coachAiSetup = new CoachAiSetup(deps.source, () => {
      this.keys.delete('coachai');
      this.render();
    });
    this.diagnostics = new DiagnosticsPanel(deps.source, (focus) => {
      this.render();
      if (focus) host.querySelector<HTMLElement>(`#set-diagnostics ${focus}`)?.focus({ preventScroll: true });
    });
    host.setAttribute('aria-labelledby', 'setTitle');
    host.innerHTML = `
      <header class="view-head"><div class="vh-title"><h1 id="setTitle" tabindex="-1">${tr('nav.settings')}</h1></div>
        <button class="chip-btn" id="setShortcuts" type="button" data-action="openShortcuts" aria-keyshortcuts="?" aria-label="${tr('shortcuts.title')}" title="${tr('shortcuts.title')}"><kbd aria-hidden="true">?</kbd><span data-shortcuts-label>${tr('shortcuts.title')}</span></button>
      </header>
      <div class="view-body set-body">
        <nav class="set-nav" aria-label="${tr('settings.settingsSections')}">${sections().map(([id, label]) => `<a href="#/settings?section=${id}" data-jump="${id}">${label}</a>`).join('')}</nav>
        <div class="set-main" id="setMain">${sections().map(([id, label]) => `<section class="card set-card" id="set-${id}" aria-labelledby="set-${id}-h" data-section="${id}"><h2 id="set-${id}-h" class="sr-only">${label}</h2><div class="set-inner"></div></section>`).join('')}</div>
      </div>`;
    const inner = (id: string) => host.querySelector<HTMLElement>(`#set-${id} .set-inner`) as HTMLElement;
    const st = () => deps.ctl.store.state.settings;
    const noLabels = (s: ReviewSettings) => {
      const { class_labels: _l, ...rest } = s;
      void _l;
      return JSON.stringify(rest);
    };
    this.sections = [
      { id: 'engine', title: tr('engine.dialog'), el: inner('engine'), key: () => JSON.stringify([this.engine, this.engineError, this.engineMsg, this.engineAdvancedOpen, st().engine_path, st().engine_compare_path, st().engine_depths, st().engine_threads, st().engine_syzygy_path, st().engine_uci_options, st().boundary_margin_pct]), html: () => this.engineHtml() },
      { id: 'cloud', title: tr('settings.cloudEvaluations'), el: inner('cloud'), key: () => JSON.stringify([st().cloud_evals, st().cloud_cdb_evals, st().cloud_import_evals, st().opening_wikibooks]), html: () => cloudSection(st()) },
      { id: 'coachai', title: 'Coach AI', el: inner('coachai'), key: () => JSON.stringify([st().coach_ai_provider, st().coach_ai_ollama_url, st().coach_ai_ollama_model, st().coach_ai_base_url, st().coach_ai_model, st().coach_ai_ollama_pinned, st().coach_ai_pinned, Boolean(st().coach_ai_api_key?.trim()), st().coach_ai_rewrite_notes, st().coach_ai_separate, st().coach_ai_reasoning, st().coach_ai_translate_openings, st().coach_ai_translate_model, st().coach_ai_translate_language, this.coachAiMsg, this.coachAiModels, this.coachAiSetup.state]), html: () => coachAiSection(st(), this.coachAiMsg, !!deps.source.coachListModels, this.coachAiModels, this.coachAiSetup.state) },
      { id: 'analysis', title: tr('nav.analysis'), el: inner('analysis'), key: () => JSON.stringify([noLabels(st()), this.analysisMsg]), html: () => analysisSection(st(), { recompute: false, timeLimitsForm: true, analysisMsg: this.analysisMsg }) + queueSection(st()) },
      { id: 'review', title: tr('nav.review'), el: inner('review'), key: () => noLabels(st()), html: () => boardCoachSection(st()) + layersSection(st()) },
      { id: 'puzzles', title: tr('training.puzzles.puzzles'), el: inner('puzzles'), key: () => JSON.stringify([st().missed_puzzle_delay, this.puzzleMsg]), html: () => this.puzzlesHtml() },
      { id: 'voice', title: tr('settings.voice'), el: inner('voice'), key: () => JSON.stringify([st().voice, st().voice_skip_better, st().voice_options, deps.ctl.voice.voices(voiceSettingsLanguage()).map((v) => v.name), deps.ctl.voice.menu().neural, voicePanelKey()]), html: () => voiceSection(st(), deps.ctl.voice.menu(voiceSettingsLanguage())) },
      { id: 'appearance', title: tr('settings.appearance'), el: inner('appearance'), key: () => st().theme, html: () => appearanceSection(st(), this.languageSelector()) },
      { id: 'tips', title: tr('tips.section'), el: inner('tips'), key: () => String(deps.tips.enabled), html: () => this.tipsHtml() },
      { id: 'names', title: tr('settings.classNames'), el: inner('names'), key: () => Object.keys(st().class_labels).sort().join(','), html: () => classNamesSection(st()) },
      { id: 'accounts', title: tr('settings.accounts'), el: inner('accounts'), key: () => 'static', html: () => `<section><h3>${tr('settings.accounts')}</h3><p class="set-hint pad">${tr('settings.linkedAccountsKeepTheLibrary')}</p><div id="setAcct"></div><div id="setLichessToken"></div></section>`, after: () => { this.mountAccounts(); this.lichessTokenKey = ''; this.renderLichessToken(); } },
      { id: 'link', title: 'Ply Link', el: inner('link'), key: () => JSON.stringify(this.link), html: () => linkSection(this.link) },
      { id: 'live', title: tr('settings.duringGames'), el: inner('live'), key: () => JSON.stringify([st().sealed_live, this.liveBusy, this.liveError]), html: () => this.liveHtml() },
      {
        id: 'backup',
        title: tr('settings.backup'),
        el: inner('backup'),
        key: () => JSON.stringify([this.backup, st().secrets_in_keychain]),
        html: () => backupSection(this.backup, this.backupAvailable(), st().secrets_in_keychain === true),
      },
      {
        id: 'updates',
        title: tr('settings.updates'),
        el: inner('updates'),
        key: () => JSON.stringify([
          this.update,
          st().update_mode,
          st().update_channel,
          st().update_branch,
          st().update_check_on_startup,
          st().update_allow_unprotected,
          st().update_build_dir,
          Boolean(st().update_github_token?.trim()),
        ]),
        html: () => updaterSection(st(), this.update, Boolean(this.deps.source.pickUpdateBuildFolder)),
        after: () => this.scrollUpdateLog(),
      },
      { id: 'diagnostics', title: tr('diagnostics.title'), el: inner('diagnostics'), key: () => JSON.stringify(this.diagnostics.state), html: () => this.diagnostics.html() },
      { id: 'about', title: tr('about.title'), el: inner('about'), key: () => 'static', html: aboutSection },
    ];
    onLocaleChange(() => {
      host.querySelector('#setTitle')!.textContent = tr('nav.settings');
      const shortcutsButton = host.querySelector<HTMLElement>('#setShortcuts');
      if (shortcutsButton) {
        shortcutsButton.title = tr('shortcuts.title');
        shortcutsButton.setAttribute('aria-label', shortcutsButton.title);
        const label = shortcutsButton.querySelector<HTMLElement>('[data-shortcuts-label]');
        if (label) label.textContent = tr('shortcuts.title');
      }
      host.querySelector('.set-nav')!.setAttribute('aria-label', tr('settings.settingsSections'));
      for (const [id, label] of sections()) {
        host.querySelector(`[data-jump="${id}"]`)!.textContent = label;
        host.querySelector(`#set-${id}-h`)!.textContent = label;
      }
      this.keys.clear();
      this.lichessTokenKey = '';
      this.render();
      host.querySelector<HTMLSelectElement>('[data-language]')?.focus({ preventScroll: true });
    });
    this.bind();
    deps.ctl.store.subscribe(() => this.render());
    deps.ctl.voice.onVoicesChanged(() => this.render());
    deps.live.on(() => this.scheduleEngineRefresh());
    if (deps.source.onUpdaterStatus) {
      void deps.source.onUpdaterStatus((status: UpdaterStatus) => {
        this.update = { ...this.update, status };
        this.render();
      }).then((off) => {
        this.unlistenUpdater = off;
      }).catch(() => undefined);
    }
    this.render();
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#setTitle')?.focus({ preventScroll: true });
  }

  setActive(active: boolean, route?: Extract<Route, { name: 'settings' }>): void {
    this.active = active;
    if (!active) return;
    void this.refreshEngine();
    void this.refreshLink();
    void this.refreshUpdater();
    void this.refreshBackup();
    this.render();
    if (route?.section) this.jump(route.section);
  }

  private jump(id: string): void {
    this.requested = id;
    this.scrollToSection(id, scrollBehavior());
    this.markCurrentSection(id);
  }

  private scrollToSection(id: string, behavior: ScrollBehavior): void {
    const body = this.host.querySelector<HTMLElement>('.set-body');
    const el = this.host.querySelector<HTMLElement>(`#set-${id}`);
    if (!body || !el) return;
    // scrollIntoView also scrolls every scrollable ancestor. On the real app that moved the whole
    // view and carried the section navigation off screen. Only the settings body owns this jump.
    body.scrollTo({
      top: sectionScrollTop({
        cardTop: el.getBoundingClientRect().top,
        bodyTop: body.getBoundingClientRect().top,
        scrollTop: body.scrollTop,
        maxScroll: Math.max(0, body.scrollHeight - body.clientHeight),
        stickyOffset: this.stickyNavHeight(),
      }),
      behavior,
    });
  }

  /**
   * A new window size, or content that loaded late, moves the sections: put the requested one back.
   * Not while a field has focus, so an on-screen keyboard cannot scroll it out of view.
   */
  private realign(): void {
    if (!this.active) return;
    const focused = document.activeElement;
    if (this.requested && !(this.host.contains(focused) && focused?.matches('input, select, textarea'))) {
      this.scrollToSection(this.requested, 'auto');
    }
    this.scheduleSectionUpdate();
  }

  /** Hand the highlight back to the scroll position once the reader takes over. */
  private watchReader(body: HTMLElement): void {
    const release = () => {
      this.requested = null;
    };
    body.addEventListener('wheel', release, { passive: true });
    body.addEventListener('touchmove', release, { passive: true });
    // The body itself is only hit on its scrollbar and the space around the cards.
    body.addEventListener('pointerdown', (e) => {
      if (e.target === body) release();
    });
    // Keys scroll the last clicked area even without focus in it, so they arrive at the document.
    this.onKeyDown = (e) => {
      const target = e.target as Element;
      const taken = target.matches('input, select, textarea') || (e.key === ' ' && target.matches('button, summary'));
      if (this.active && isScrollKey(e.key, taken)) release();
    };
    document.addEventListener('keydown', this.onKeyDown);
    // Tabbing into another section scrolls there.
    body.addEventListener('focusin', (e) => {
      const section = (e.target as HTMLElement).closest<HTMLElement>('[data-section]');
      if (section && section.dataset['section'] !== this.requested) release();
    });
  }

  private stickyNavHeight(): number {
    const nav = this.host.querySelector<HTMLElement>('.set-nav');
    return nav && getComputedStyle(nav).flexDirection === 'row' ? nav.getBoundingClientRect().height : 0;
  }

  private markCurrentSection(id: string): void {
    this.host.querySelectorAll('.set-nav a').forEach((a) => {
      const current = (a as HTMLElement).dataset['jump'] === id;
      a.classList.toggle('is-current', current);
      if (current) a.setAttribute('aria-current', 'location');
      else a.removeAttribute('aria-current');
    });
    keepTabInView(this.host.querySelector<HTMLElement>('.set-nav'));
  }

  private scheduleSectionUpdate(): void {
    if (this.scrollFrame != null) return;
    this.scrollFrame = requestAnimationFrame(() => {
      this.scrollFrame = null;
      if (!this.active) return;
      const body = this.host.querySelector<HTMLElement>('.set-body');
      if (!body) return;
      const edge = body.getBoundingClientRect().top + this.stickyNavHeight() + 8;
      const tops = this.sections.map((sec) => ({
        id: sec.id,
        top: this.host.querySelector<HTMLElement>(`#set-${sec.id}`)?.getBoundingClientRect().top ?? Number.POSITIVE_INFINITY,
      }));
      const id = currentSection(tops, edge, isAtBottom(body.scrollTop, body.scrollHeight - body.clientHeight), this.requested);
      if (id) this.markCurrentSection(id);
    });
  }

  private render(): void {
    for (const sec of this.sections) {
      const key = sec.key();
      if (this.keys.get(sec.id) === key) continue;
      // Do not rebuild a section the user is typing in.
      if (sec.el.contains(document.activeElement) && document.activeElement?.matches('input:not([type="checkbox"])')) continue;
      this.keys.set(sec.id, key);
      const focused = sec.el.querySelector<HTMLInputElement>('[data-action="pauseType"]:focus')?.value;
      const voicePicker = sec.el.querySelector('select[data-voice]:focus')?.id;
      sec.el.innerHTML = sec.html();
      if (voicePicker) sec.el.querySelector<HTMLElement>(`#${voicePicker}`)?.focus({ preventScroll: true });
      if (focused) sec.el.querySelector<HTMLElement>(`[data-action="pauseType"][value="${focused}"]`)?.focus({ preventScroll: true });
      sec.after?.();
    }
    this.renderLichessToken();
  }

  private renderLichessToken(): void {
    const slot = this.host.querySelector<HTMLElement>('#setLichessToken');
    if (!slot) return;
    const st = this.deps.ctl.store.state.settings;
    const key = JSON.stringify([Boolean(st.lichess_sync_token?.trim()), st.secrets_in_keychain, this.lichessToken]);
    if (this.lichessTokenKey === key) return;
    if (slot.contains(document.activeElement) && document.activeElement?.matches('input:not([type="checkbox"])')) return;
    this.lichessTokenKey = key;
    slot.innerHTML = lichessTokenSection(st, this.lichessToken);
  }

  /* ------------------------------------------------------------------ sections */

  private languageSelector(): string {
    const options = { auto: tr('settings.systemLanguage'), ...languages };
    return `<label class="set-row"><span class="set-label">${tr('settings.language')}</span>
      <select class="voice-select" data-language>${Object.entries(options).map(([code, name]) =>
        `<option value="${code}"${code === languageChoice() ? ' selected' : ''}>${name}</option>`).join('')}</select></label>`;
  }

  private engineHtml(): string {
    const e = this.engine;
    const s = this.deps.ctl.store.state.settings;
    const health = engineHealth(e, this.deps.engineSearching());
    const depths = s.engine_depths ?? DEFAULT_DEPTHS;
    const maxThreads = Math.max(1, e?.max_threads ?? Math.max(1, (navigator.hardwareConcurrency || 4) - 1));
    const defaultThreads = Math.min(2, maxThreads);
    const threads = Math.max(1, Math.min(maxThreads, s.engine_threads ?? defaultThreads));
    const margin = s.boundary_margin_pct ?? DEFAULT_BOUNDARY_MARGIN_PCT;
    const label = health === 'missing' ? tr('settings.noEngineFound') : health === 'busy' ? tr('settings.working') : tr('engine.status.ready');
    const status = this.engineError
      ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${escapeHtml(this.engineError)}</span></p>`
      : e
        ? `<div class="eng-card is-${health}">
            <span class="eng-dot" aria-hidden="true"></span>
            <div class="eng-main"><b>${escapeHtml(e.name ?? (e.path ? baseName(e.path) : tr('engine.none')))}</b><span class="eng-path" title="${escapeHtml(e.path ?? '')}">${escapeHtml(e.path ?? tr('settings.openplySearchesTheUsualPlaces'))}</span></div>
            <span class="eng-state">${label}</span>
            <dl class="eng-facts"><div><dt>${tr('engine.threads')}</dt><dd>${e.threads}</dd></div><div><dt>${tr('engine.hash')}</dt><dd>${tr('settings.mb', { hash_mb: e.hash_mb })}</dd></div><div><dt>${tr('settings.queued')}</dt><dd>${e.queued}</dd></div></dl>
          </div>`
        : `<p class="muted" role="status">${tr('settings.lookingForTheEngine')}</p>`;
    const candidates =
      e && e.candidates.length > 0
        ? `<div class="eng-list" role="radiogroup" aria-label="${tr('settings.enginesFound')}">${e.candidates
            .map((c) => {
              const on = c.path === e.path;
              return `<button class="eng-opt" role="radio" aria-checked="${on}" data-action="useEngine" data-path="${escapeHtml(c.path)}"><span class="eng-radio" aria-hidden="true"></span><span><b>${escapeHtml(c.name)}</b><small>${escapeHtml(c.path)}</small></span></button>`;
            })
            .join('')}</div>`
        : '';
    const versions = this.deps.installHtml('full');
    const msg = this.engineMsg ? `<p class="set-msg ${this.engineMsg.ok ? 'is-ok' : 'is-warn'}" role="${this.engineMsg.ok ? 'status' : 'alert'}">${this.engineMsg.ok ? icons.check(15) : icons.warn(15)}<span>${escapeHtml(this.engineMsg.text)}</span></p>` : '';
    return `<section>
      <h3>${tr('engine.dialog')}</h3>
      <p class="set-hint pad">${tr('settings.enginePrivacy')}</p>
      ${status}
      ${e?.configured_unavailable ? `<p class="set-msg is-warn" role="status">${icons.warn(15)}<span>${tr(e.path ? 'engine.sessionFallback' : 'engine.savedUnavailable')}</span></p>` : ''}
      ${e && !this.engineError && health === 'missing' ? `<div class="set-row is-stack"><div class="set-text">
        <span class="set-label">${tr('settings.setUpStockfish')}</span>
        <div data-engine-install="full">${this.deps.installHtml('full')}</div>
        <span class="set-hint">${escapeHtml(tr('engineInstall.manualSetup', { hint: stockfishSetup(navigator.platform) }))}</span>
        <span class="set-hint">${tr('settings.pasteTheFullPathBelow')}</span>
      </div></div>` : ''}
      ${e && !this.engineError && health !== 'missing' && versions ? `<div class="set-row is-stack"><div class="set-text">
        <span class="set-label">${escapeHtml(tr('engineInstall.versions'))}</span>
        <span class="set-hint">${escapeHtml(tr('engineInstall.versionsHelp'))}</span>
        <div data-engine-install="full">${versions}</div>
      </div></div>` : ''}
      ${candidates}
      ${enginePathFieldsHtml(s, Boolean(this.deps.source.pickEngineFile), Boolean(this.deps.source.pickCompareEngineFile))}
      <div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('engine.threads')}</span><span class="set-hint">${tr('settings.moreThreadsAnalyseFasterBut', { defaultThreads, maxThreads })}</span></div>
        <form class="thr" data-form="threads">
          <input class="thr-range" type="range" name="threads" min="1" max="${maxThreads}" step="1" value="${threads}" aria-label="${tr('settings.engineThreads')}" aria-valuetext="${threads} ${threads === 1 ? tr('settings.thread') : tr('settings.threads')}" ${maxThreads === 1 ? 'disabled' : ''} />
          <div class="thr-scale" aria-hidden="true"><span>1</span><span>${maxThreads}</span></div>
          <div class="thr-side"><span class="thr-read"><b data-thr-value>${threads}</b><span>${threads === 1 ? tr('settings.thread') : tr('settings.threads')}${s.engine_threads == null ? ` \u00b7 ${escapeHtml(tr('engineInstall.defaultTag'))}` : ''}</span></span>
            <button class="chip-btn" type="button" data-action="resetThreads" ${s.engine_threads == null ? 'disabled' : ''}>${tr('settings.backTo', { defaultThreads })}</button></div>
        </form></div>
      <div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('settings.searchDepthPerPass')}</span><span class="set-hint">${tr('settings.depthHelp')}</span></div>
        <form class="inline-form depths" data-form="depths">
          <label class="field num"><span>${tr('settings.fastLabel')}</span><input name="fast" inputmode="numeric" value="${depths.fast}" aria-label="${tr('settings.fastPassDepth')}" /></label>
          <label class="field num"><span>${tr('settings.deepLabel')}</span><input name="deep" inputmode="numeric" value="${depths.deep}" aria-label="${tr('settings.deepPassDepth')}" /></label>
          <label class="field num"><span>${tr('settings.maximumLabel')}</span><input name="maximum" inputmode="numeric" value="${depths.maximum}" aria-label="${tr('settings.maximumPassDepth')}" /></label>
          <button class="chip-btn" type="submit" data-primary>${tr('settings.saveDepths')}</button><button class="chip-btn" type="button" data-action="resetDepths" ${s.engine_depths ? '' : 'disabled'}>${tr('settings.reset')}</button>
        </form></div>
      <div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('settings.gradeBoundaryReCheck')}</span><span class="set-hint">${tr('settings.boundaryHelp', { DEFAULT_BOUNDARY_MARGIN_PCT, MAX_BOUNDARY_MARGIN_PCT })}</span></div>
        <form class="inline-form depths" data-form="boundaryMargin">
          <label class="field num"><span>${tr('settings.margin')}</span><input name="margin" inputmode="decimal" value="${margin}" aria-label="${tr('settings.gradeBoundaryMarginPercent')}" /></label>
          <button class="chip-btn" type="submit" data-primary>${tr('settings.saveMargin')}</button><button class="chip-btn" type="button" data-action="resetBoundaryMargin" ${margin === DEFAULT_BOUNDARY_MARGIN_PCT ? 'disabled' : ''}>${tr('settings.reset')}</button>
        </form></div>
      ${engineAdvancedSection(s, e, this.engineAdvancedOpen, Boolean(this.deps.source.pickSyzygyFolder))}
      ${msg}
    </section>`;
  }

  private tipsHtml(): string {
    return `<section>
      <h3>${tr('tips.section')}</h3>
      <div class="set-row"><div class="set-text"><span class="set-label">${tr('tips.show')}</span><span class="set-hint">${tr('tips.showHelp')}</span></div>
        <button class="switch" role="switch" aria-checked="${this.deps.tips.enabled}" aria-label="${tr('tips.show')}" data-action="toggleTips"><span class="switch-track"><span class="switch-thumb"></span></span></button></div>
      <div class="set-row is-stack"><div class="inline-form">
        <button class="chip-btn" type="button" data-action="startTour">${tr('tips.startTour')}</button>
        <button class="chip-btn" type="button" data-action="fasterAnalysis">${tr('speed.title')}</button>
        <button class="chip-btn" type="button" data-action="restartTips">${tr('tips.restart')}</button></div></div>
    </section>`;
  }

  private puzzlesHtml(): string {
    const { days, up_to } = this.deps.ctl.store.state.settings.missed_puzzle_delay ?? DEFAULT_MISS_DELAY;
    const msg = this.puzzleMsg;
    return `<section>
      <h3>${tr('training.puzzles.puzzles')}</h3>
      <div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('settings.missDelay')}</span><span class="set-hint">${tr('settings.missDelayHelp')}</span></div>
        <form class="inline-form depths" data-form="missDelay">
          <label class="field num"><span>${tr('settings.missDays')}</span><input name="days" inputmode="numeric" autocomplete="off" value="${days}" aria-label="${tr('settings.missDaysLabel')}" /></label>
          <label class="field num"><span>${tr('settings.missUpTo')}</span><input name="up_to" inputmode="numeric" autocomplete="off" value="${up_to ?? ''}" aria-label="${tr('settings.missUpToLabel')}" /></label>
          <button class="chip-btn" type="submit" data-primary>${tr('settings.missSave')}</button>
        </form></div>
      ${msg ? `<p class="set-msg ${msg.ok ? 'is-ok' : 'is-warn'}" role="${msg.ok ? 'status' : 'alert'}">${msg.ok ? icons.check(15) : icons.warn(15)}<span>${escapeHtml(msg.text)}</span></p>` : ''}
    </section>`;
  }

  private async saveMissDelay(days: string, upTo: string): Promise<void> {
    // A focused field would keep the section from showing the result.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    const check = validateMissDelay(days, upTo);
    const ok = check.ok && await this.deps.ctl.updateSettings({ missed_puzzle_delay: check.delay });
    this.puzzleMsg = ok ? { ok, text: tr('settings.missDelaySaved') }
      : { ok, text: check.ok ? this.deps.ctl.lastSettingsError ?? tr('settings.saveFailed') : check.message };
    this.keys.delete('puzzles');
    this.render();
    const field = (name: string) => this.host.querySelector<HTMLInputElement>(`[data-form="missDelay"] [name="${name}"]`);
    const [first, last] = [field('days'), field('up_to')];
    if (!first || !last) return;
    // What was refused stays to be corrected.
    if (!ok) [first.value, last.value] = [days, upTo];
    if (document.activeElement === document.body) first.focus({ preventScroll: true });
  }

  private liveHtml(): string {
    const on = this.deps.ctl.store.state.settings.sealed_live === true;
    const err = this.liveError ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${escapeHtml(this.liveError)}</span></p>` : '';
    return `<section>
      <h3>${tr('settings.duringGameAnalysis')}</h3>
      <div class="set-row"><div class="set-text"><span class="set-label">${tr('settings.liveAnalysis')}</span>
        <span class="set-hint">${tr('settings.liveAnalysisWarning')}</span></div>
        <button class="switch" role="switch" aria-checked="${on}" aria-label="${tr('settings.duringGameAnalysis')}" data-action="toggleLive" ${this.liveBusy ? 'disabled' : ''}><span class="switch-track"><span class="switch-thumb"></span></span></button></div>
      ${on ? `<p class="set-msg is-warn" role="status">${icons.shield(15)}<span>${tr('settings.onYouConfirmedTheWarning')} <button class="link" data-action="readWarning">${tr('settings.readItAgain')}</button></span></p>` : ''}
      ${err}
    </section>`;
  }

  private mountAccounts(): void {
    this.panel?.destroy();
    const el = this.host.querySelector<HTMLElement>('#setAcct');
    this.panel = el ? new AccountsPanel(el, this.deps.accounts, { goLibrary: () => this.deps.go({ name: 'library' }) }) : null;
  }

  /* -------------------------------------------------------------------- engine */

  showInstalledEngine(status: EngineStatus): void {
    this.engine = status;
    this.engineError = null;
    this.engineMsg = { ok: true, text: tr('settings.engineReady', { name: status.name ?? 'Stockfish' }) };
    this.render();
  }

  private async pickPath(
    selector: string,
    preserve: readonly string[],
    pick: (() => Promise<string | null>) | undefined,
    onError: () => void,
  ): Promise<void> {
    const typed = preserve.map((field) => [field, this.host.querySelector<HTMLInputElement>(field)?.value] as const);
    await fillPickedPath(this.host, selector, pick, () => {
      // A focused input would suppress the result render.
      const active = document.activeElement;
      if (active instanceof HTMLInputElement && this.host.contains(active)) active.blur();
      onError();
      this.render();
      // Keep unsaved path text when the failed picker result is painted.
      for (const [field, value] of typed) {
        const input = this.host.querySelector<HTMLInputElement>(field);
        if (input && value !== undefined) input.value = value;
      }
    });
  }

  private pickEngine(): Promise<void> {
    return this.pickPath(
      '[data-form="enginePath"] input',
      ['[data-form="enginePath"] input', '[data-form="compareEnginePath"] input'],
      this.deps.source.pickEngineFile?.bind(this.deps.source),
      () => { this.engineMsg = { ok: false, text: tr('settings.filePickerFailed') }; },
    );
  }

  private pickCompareEngine(): Promise<void> {
    return this.pickPath(
      '[data-form="compareEnginePath"] input',
      ['[data-form="enginePath"] input', '[data-form="compareEnginePath"] input'],
      this.deps.source.pickCompareEngineFile?.bind(this.deps.source),
      () => { this.engineMsg = { ok: false, text: tr('settings.filePickerFailed') }; },
    );
  }

  private pickUpdateBuildDir(): Promise<void> {
    return this.pickPath(
      '[data-form="updateBuildDir"] input',
      ['[data-form="updateBuildDir"] input'],
      this.deps.source.pickUpdateBuildFolder?.bind(this.deps.source),
      () => { this.update = { ...this.update, msg: { ok: false, text: tr('settings.folderPickerFailed') } }; },
    );
  }

  private pickSyzygyFolder(): Promise<void> {
    return this.pickPath(
      '[data-form="syzygyPath"] input',
      ['[data-form="syzygyPath"] input'],
      this.deps.source.pickSyzygyFolder?.bind(this.deps.source),
      () => { this.engineMsg = { ok: false, text: tr('settings.folderPickerFailed') }; },
    );
  }

  /** The engine started or finished work: its card follows. */
  engineWorkChanged(): void {
    this.scheduleEngineRefresh();
  }

  private scheduleEngineRefresh(): void {
    if (!this.active || this.refreshTimer != null) return;
    this.refreshTimer = window.setTimeout(() => {
      this.refreshTimer = null;
      void this.refreshEngine();
    }, 800);
  }

  private async refreshEngine(): Promise<void> {
    try {
      this.engine = await this.deps.source.engineStatus();
      this.engineError = null;
    } catch (e) {
      this.engineError = tr('settings.couldNotReadTheEngine', { value: localizeError(e) });
    }
    this.render();
  }

  private async saveEngine(patch: Partial<ReviewSettings>, okText: string): Promise<void> {
    const ok = await this.deps.ctl.updateSettings(patch);
    if (ok && 'engine_path' in patch) this.deps.engineChanged();
    this.engineMsg = ok ? { ok: true, text: okText } : { ok: false, text: this.deps.ctl.lastSettingsError ?? tr('settings.saveFailed') };
    await this.refreshEngine();
  }

  private async saveAnalysisSetting(patch: Partial<ReviewSettings>, okText: string): Promise<void> {
    const ok = await this.deps.ctl.updateSettings(patch);
    this.analysisMsg = ok ? { ok: true, text: okText } : { ok: false, text: this.deps.ctl.lastSettingsError ?? tr('settings.saveFailed') };
    this.keys.delete('analysis');
    this.render();
  }

  /* -------------------------------------------------------------------- events */

  private bind(): void {
    const ctl = this.deps.ctl;
    const body = this.host.querySelector<HTMLElement>('.set-body');
    if (body) {
      body.addEventListener('scroll', () => this.scheduleSectionUpdate(), { passive: true });
      this.watchReader(body);
      if (typeof ResizeObserver === 'function') {
        this.resizeObserver = new ResizeObserver(() => this.realign());
        this.resizeObserver.observe(body);
        this.resizeObserver.observe(body.querySelector('.set-main')!);
      }
    }
    this.host.addEventListener('click', (e) => {
      const nav = (e.target as HTMLElement).closest<HTMLElement>('[data-jump]');
      if (nav) {
        e.preventDefault();
        this.jump(nav.dataset['jump'] as string);
        return;
      }
      const el = (e.target as HTMLElement).closest<HTMLElement>('[data-action]');
      if (!el || (el as HTMLButtonElement).disabled) return;
      if (handleSettingsAction(ctl, el, this.host)) return;
      switch (el.dataset['action']) {
        case 'toggleTips':
        case 'restartTips':
          if (el.dataset['action'] === 'toggleTips') this.deps.tips.setEnabled(!this.deps.tips.enabled);
          else {
            this.deps.tips.restart();
            ctl.toast(tr('tips.restarted'));
          }
          this.render();
          this.host.querySelector<HTMLElement>(`[data-action="${el.dataset['action']}"]`)?.focus({ preventScroll: true });
          break;
        case 'startTour':
          this.deps.tips.startTour();
          break;
        case 'fasterAnalysis':
          void this.deps.tips.openSpeed();
          break;
        case 'openShortcuts':
          this.deps.openShortcuts();
          break;
        case 'pickEngine':
          void this.pickEngine();
          break;
        case 'pickCompareEngine':
          void this.pickCompareEngine();
          break;
        case 'pickUpdateBuildDir':
          void this.pickUpdateBuildDir();
          break;
        case 'pickSyzygyFolder':
          void this.pickSyzygyFolder();
          break;
        case 'clearSyzygyPath':
          void this.saveEngine({ engine_syzygy_path: null }, tr('engineOptions.syzygyCleared'));
          break;
        case 'resetEngineUciOptions':
          void this.saveEngine({ engine_uci_options: {} }, tr('engineOptions.resetDone'));
          break;
        case 'useEngine':
          void this.saveEngine({ engine_path: el.dataset['path'] ?? null }, tr('settings.using', { value: baseName(el.dataset['path'] ?? '') }));
          break;
        case 'clearEnginePath':
          void this.saveEngine({ engine_path: null }, tr('settings.engineAutoSearch'));
          break;
        case 'clearCompareEnginePath':
          void this.saveEngine({ engine_compare_path: null }, tr('settings.comparisonEngineCleared'));
          break;
        case 'resetThreads':
          void this.saveEngine({ engine_threads: null }, tr('settings.threadsBackToTheDefault'));
          break;
        case 'resetBoundaryMargin':
          void this.saveEngine({ boundary_margin_pct: DEFAULT_BOUNDARY_MARGIN_PCT }, tr('settings.marginReset', { DEFAULT_BOUNDARY_MARGIN_PCT }));
          break;
        case 'resetDepths':
          void this.saveEngine({ engine_depths: null }, tr('settings.depthsResetTo1218'));
          break;
        case 'resetTimeLimits':
          void this.saveAnalysisSetting({ engine_time_limits: null }, tr('timedAnalysis.timeLimitsReset'));
          break;
        case 'installLinkBrowser':
        case 'uninstallLinkBrowser':
        case 'checkLinkBrowser': {
          const browser = el.dataset['browser'];
          const kind = ({ installLinkBrowser: 'install', uninstallLinkBrowser: 'uninstall', checkLinkBrowser: 'check' } as const)[el.dataset['action']];
          if (isLinkBrowserId(browser)) void this.runLink(browser, kind);
          break;
        }
        case 'toggleLive':
          void this.toggleLive();
          break;
        case 'readWarning':
          void this.showWarning(false);
          break;
        case 'backupArchive':
          void this.backupArchive();
          break;
        case 'restoreArchive':
          void this.restoreArchive();
          break;
        case 'cancelRestore':
          void this.cancelRestore();
          break;
        case 'diagnostics':
          void this.diagnostics.run(el.dataset['diag']);
          break;
        case 'restartApp':
          void this.deps.source.restartApp?.();
          break;
        case 'dismissRestoreResult':
          void this.dismissRestoreResult();
          break;
        case 'deleteUpgradeCopy':
          void this.deleteUpgradeCopy(el.dataset['name'] ?? '');
          break;
        case 'togglePrereleases': {
          const enabled = this.deps.ctl.store.state.settings.update_channel === 'prerelease';
          void this.saveUpdateSetting({ update_channel: enabled ? 'stable' : 'prerelease' }, tr('updateSettings.channelSaved'));
          break;
        }
        case 'setUpdateMode': {
          const mode = el.dataset['value'] === 'releases' ? 'releases' : 'branch';
          void this.saveUpdateMode(mode);
          break;
        }
        case 'listUpdateBranches':
          void this.loadUpdateBranches();
          break;
        case 'checkUpdates':
          void this.checkUpdates();
          break;
        case 'startUpdate':
          void this.startUpdate();
          break;
        case 'cancelUpdate':
          void this.cancelUpdate();
          break;
        case 'installUpdate':
          void this.installUpdate();
          break;
        case 'clearUpdateBuildDir':
          void this.saveUpdateSetting({ update_build_dir: null }, tr('settings.usingOpenPlySDefaultBuild'));
          break;
        case 'findOllama':
          void this.coachAiSetup.find();
          break;
        case 'useOllamaModel': {
          const model = el.dataset['value'] ?? '';
          if (model) void this.saveCoachAi(useOllamaPatch(model), tr('coachAi.using', { model }));
          break;
        }
        case 'testCoachAi': {
          const provider = this.coachAiServer();
          const typed = (id: string) => this.host.querySelector<HTMLInputElement>(id)?.value.trim() ?? '';
          if (provider) void this.coachAiSetup.test(provider, typed('#caUrl'), typed('#caKey'));
          break;
        }
        case 'clearCoachAiKey':
          void this.saveCoachAi({ coach_ai_api_key: '' }, tr('coachAi.keyCleared'));
          break;
        case 'discoverCoachModels':
          void this.discoverCoachModels();
          break;
        case 'pinCoachModel': {
          const provider = this.coachAiServer();
          const input = el as HTMLInputElement;
          if (provider) void this.saveCoachAi(pinPatch(ctl.store.state.settings, provider, input.value, input.checked), tr(input.checked ? 'coachAi.pinned' : 'coachAi.unpinned', { model: input.value }));
          break;
        }
        case 'defaultCoachModel': {
          const provider = this.coachAiServer();
          const input = el as HTMLInputElement;
          if (provider && input.checked) void this.saveCoachAi(defaultPatch(provider, input.value), tr('coachAi.isDefault', { model: input.value }));
          break;
        }
        case 'addCoachModel': {
          const provider = this.coachAiServer();
          const input = this.host.querySelector<HTMLInputElement>('#caAddModel');
          const name = input?.value.trim() ?? '';
          if (provider && name) void this.saveCoachAi(addModelPatch(ctl.store.state.settings, provider, name), tr('coachAi.added', { model: name }));
          break;
        }
        case 'clearUpdateToken':
          void this.saveUpdateSetting({ update_github_token: '' }, tr('settings.githubTokenCleared'));
          break;
        case 'clearLichessSyncToken':
          void this.saveLichessSyncToken('', tr('accounts.lichessToken.removed'));
          break;
      }
    });
    this.host.addEventListener('toggle', (e) => {
      const target = e.target as HTMLElement;
      if (target instanceof HTMLDetailsElement && target.hasAttribute('data-engine-advanced-details')) {
        this.engineAdvancedOpen = target.open;
      } else if (target instanceof HTMLDetailsElement && target.hasAttribute('data-lichess-token-details')) {
        this.lichessToken = { ...this.lichessToken, open: target.open };
      } else if (target instanceof HTMLDetailsElement && target.classList.contains('upd-adv')) {
        this.update = { ...this.update, advancedOpen: target.open };
      }
    }, true);
    this.host.addEventListener('input', (e) => {
      // The slider's readout follows the thumb; nothing is saved until it is let go.
      const t = e.target as HTMLInputElement;
      if (t.id === 'linkExtId') {
        // Kept for the next install; the section is not rebuilt while it has focus.
        this.link = { ...this.link, extensionId: t.value };
        return;
      }
      if (handleVoiceInput(t, this.host) || handleVolumeInput(t)) return;
      if (!t.classList?.contains('thr-range')) return;
      const n = Number(t.value);
      const value = this.host.querySelector<HTMLElement>('[data-thr-value]');
      if (value) value.textContent = String(n);
      t.setAttribute('aria-valuetext', `${n} ${n === 1 ? tr('settings.thread') : tr('settings.threads')}`);
    });
    this.host.addEventListener('change', (e) => {
      const t = e.target as HTMLInputElement | HTMLSelectElement;
      if (t instanceof HTMLInputElement && t.hasAttribute('data-backup-prefs')) {
        this.backup = { ...this.backup, includePreferences: t.checked };
        return;
      }
      if (t instanceof HTMLSelectElement && t.hasAttribute('data-language')) {
        setLanguage(t.value);
        return;
      }
      if (t instanceof HTMLSelectElement && t.hasAttribute('data-update-branch-select')) {
        const picked = t.value.trim();
        if (picked) void this.saveUpdateBranch(picked);
        return;
      }
      if (t instanceof HTMLSelectElement && t.hasAttribute('data-coach-reasoning')) {
        const level = t.selectedOptions[0]?.text ?? '';
        void this.saveCoachAi({ coach_ai_reasoning: t.value as ReviewSettings['coach_ai_reasoning'] }, tr('coachAi.reasoning.saved', { level })).then(() => {
          if (document.activeElement === document.body) this.host.querySelector<HTMLElement>('[data-coach-reasoning]')?.focus({ preventScroll: true });
        });
        return;
      }
      if (t instanceof HTMLSelectElement && t.hasAttribute('data-translate-model')) {
        const model = t.selectedOptions[0]?.text ?? '';
        void this.saveCoachAi({ coach_ai_translate_model: t.value }, tr('openingTranslation.modelSaved', { model })).then(() => {
          // The repaint replaced the select: give the keyboard its place back.
          if (document.activeElement === document.body) this.host.querySelector<HTMLElement>('[data-translate-model]')?.focus({ preventScroll: true });
        });
        return;
      }
      if (t.classList?.contains('thr-range')) {
        const n = Math.round(Number(t.value));
        void this.saveEngine({ engine_threads: n }, tr('settings.usingANewCountApplies', { value: n, value2: n === 1 ? tr('settings.thread') : tr('settings.threads') }));
        return;
      }
      if (handleVoiceChange(ctl, t as HTMLInputElement, this.host) || handleVolumeChange(ctl, t as HTMLInputElement, this.host)) return;
      handleLabelChange(ctl, t as HTMLInputElement, this.host);
    });
    this.host.addEventListener('submit', (e) => {
      e.preventDefault();
      const form = e.target as HTMLFormElement;
      const data = new FormData(form);
      if (form.dataset['form'] === 'enginePath') {
        const path = pastedEnginePath(String(data.get('path') ?? ''));
        // Enter leaves the input focused, which otherwise suppresses the result render.
        form.querySelector<HTMLInputElement>('input')?.blur();
        if (!path) {
          this.engineMsg = { ok: false, text: tr('settings.enginePathRequired') };
          this.keys.delete('engine');
          this.render();
          return;
        }
        void this.saveEngine({ engine_path: path }, tr('settings.using', { value: baseName(path) }));
      } else if (form.dataset['form'] === 'compareEnginePath') {
        const path = pastedEnginePath(String(data.get('comparePath') ?? ''));
        // Enter leaves the input focused, which otherwise suppresses the result render.
        form.querySelector<HTMLInputElement>('input')?.blur();
        if (!path) {
          this.engineMsg = { ok: false, text: tr('settings.comparisonPathRequired') };
          this.keys.delete('engine');
          this.render();
          return;
        }
        void this.saveEngine({ engine_compare_path: path || null }, tr('settings.usingForComparison', { value: baseName(path) }));
      } else if (form.dataset['form'] === 'depths') {
        const check = validateDepths(String(data.get('fast')), String(data.get('deep')), String(data.get('maximum')));
        if (!check.ok) {
          this.engineMsg = { ok: false, text: check.message };
          this.keys.delete('engine');
          this.render();
          return;
        }
        void this.saveEngine({ engine_depths: check.depths }, tr('settings.depthsSaved', { fast: check.depths.fast, deep: check.depths.deep, maximum: check.depths.maximum }));
      } else if (form.dataset['form'] === 'timeLimits') {
        const check = validateTimeLimits(
          String(data.get('fast_s') ?? ''),
          String(data.get('deep_s') ?? ''),
          String(data.get('maximum_s') ?? ''),
          String(data.get('min_depth') ?? ''),
        );
        if (!check.ok) {
          this.analysisMsg = { ok: false, text: check.message };
          this.keys.delete('analysis');
          this.render();
          return;
        }
        void this.saveAnalysisSetting(
          { engine_time_limits: check.limits },
          tr('timedAnalysis.timeLimitsSaved', {
            fast: formatSeconds(check.limits.fast_ms),
            deep: formatSeconds(check.limits.deep_ms),
            maximum: formatSeconds(check.limits.maximum_ms),
            minDepth: check.limits.min_depth,
          }),
        );
      } else if (form.dataset['form'] === 'missDelay') {
        void this.saveMissDelay(String(data.get('days') ?? ''), String(data.get('up_to') ?? ''));
      } else if (form.dataset['form'] === 'boundaryMargin') {
        const check = validateBoundaryMargin(String(data.get('margin')));
        if (!check.ok) {
          this.engineMsg = { ok: false, text: check.message };
          this.keys.delete('engine');
          this.render();
          return;
        }
        void this.saveEngine(
          { boundary_margin_pct: check.pct },
          check.pct === 0 ? tr('settings.marginDisabled') : tr('settings.marginSaved', { pct: check.pct }),
        );
      } else if (form.dataset['form'] === 'syzygyPath') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const check = validateSyzygyFolderInput(String(data.get('syzygy_path') ?? ''));
        if (!check.ok) {
          this.engineMsg = { ok: false, text: check.message };
          this.keys.delete('engine');
          this.render();
          return;
        }
        void this.saveEngine(
          { engine_syzygy_path: check.path },
          check.path ? tr('engineOptions.syzygySaved') : tr('engineOptions.syzygyCleared'),
        );
      } else if (form.dataset['form'] === 'engineUciOptions') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const specs = this.engine?.uci_options ?? [];
        const check = validateEngineUciForm(specs, (name) => {
          const val = data.get(name);
          return typeof val === 'string' ? val : null;
        });
        if (!check.ok) {
          this.engineMsg = { ok: false, text: check.message };
          this.keys.delete('engine');
          this.render();
          return;
        }
        void this.saveEngine({ engine_uci_options: check.options }, tr('engineOptions.saved'));
      } else if (form.dataset['form'] === 'coachAi') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const provider = String(data.get('provider') ?? 'off');
        const check = coachAiPatch({
          provider: provider === 'ollama' || provider === 'openai' ? provider : 'off',
          url: String(data.get('url') ?? ''),
          apiKey: String(data.get('api_key') ?? ''),
        });
        if (!check.ok) {
          this.coachAiMsg = { ok: false, text: check.message };
          this.keys.delete('coachai');
          this.render();
          // The repaint put the saved values back: what was typed stays to be corrected.
          for (const [id, name] of [['#caUrl', 'url'], ['#caKey', 'api_key']] as const) {
            const input = this.host.querySelector<HTMLInputElement>(id);
            if (input) input.value = String(data.get(name) ?? '');
          }
          this.host.querySelector<HTMLInputElement>('#caUrl')?.focus({ preventScroll: true });
          return;
        }
        void this.saveCoachAi(check.patch, tr('coachAi.saved'));
      } else if (form.dataset['form'] === 'translateLanguage') {
        const typed = String(data.get('language') ?? '').trim();
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        void this.saveCoachAi({ coach_ai_translate_language: typed }, tr('openingTranslation.languageSaved')).then(() => {
          // The repaint put the saved value back: a refused one stays to be corrected.
          const input = this.host.querySelector<HTMLInputElement>('#caTranslateInto');
          if (!input) return;
          if (!this.coachAiMsg?.ok) input.value = typed;
          if (document.activeElement === document.body) input.focus({ preventScroll: true });
        });
      } else if (form.dataset['form'] === 'updateBranch') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const check = validateBranchName(String(data.get('branch') ?? ''));
        if (!check.ok) {
          this.update = { ...this.update, error: null, msg: { ok: false, text: check.message } };
          this.keys.delete('updates');
          this.render();
          return;
        }
        void this.saveUpdateBranch(check.branch);
      } else if (form.dataset['form'] === 'updateBuildDir') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const dir = String(data.get('build_dir') ?? '').trim();
        if (!dir) {
          void this.saveUpdateSetting({ update_build_dir: null }, tr('settings.usingOpenPlySDefaultBuild'));
          return;
        }
        void this.saveUpdateSetting({ update_build_dir: dir }, tr('settings.buildFolderSaved', { dir }));
      } else if (form.dataset['form'] === 'updateToken') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const token = String(data.get('token') ?? '').trim();
        if (!token) {
          this.update = { ...this.update, error: null, msg: { ok: false, text: tr('settings.tokenRequired') } };
          this.keys.delete('updates');
          this.render();
          return;
        }
        void this.saveUpdateSetting({ update_github_token: token }, tr('settings.githubTokenSaved'));
      } else if (form.dataset['form'] === 'lichessSyncToken') {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        const check = validateLichessSyncToken(String(data.get('token') ?? ''));
        if (!check.ok) {
          this.lichessToken = { ...this.lichessToken, open: true, msg: { ok: false, text: check.message } };
          this.renderLichessToken();
          return;
        }
        void this.saveLichessSyncToken(check.token, tr('accounts.lichessToken.saved'));
      }
    });
  }

  private async saveLichessSyncToken(token: string, okText: string): Promise<void> {
    this.lichessToken = { ...this.lichessToken, open: true, msg: null };
    const ok = await this.deps.ctl.updateSettings({ lichess_sync_token: token });
    this.lichessToken = {
      ...this.lichessToken,
      open: true,
      msg: ok
        ? { ok: true, text: okText }
        : { ok: false, text: this.deps.ctl.lastSettingsError ?? tr('settings.saveFailed') },
    };
    this.lichessTokenKey = '';
    this.renderLichessToken();
  }

  private scrollUpdateLog(): void {
    const pre = this.host.querySelector<HTMLElement>('#set-updates .upd-log');
    if (pre) pre.scrollTop = pre.scrollHeight;
  }

  private async refreshUpdater(): Promise<void> {
    if (!this.deps.source.updaterStatus) return;
    try {
      const status = await this.deps.source.updaterStatus();
      this.update = { ...this.update, status, error: null };
    } catch (e) {
      this.update = { ...this.update, error: tr('settings.couldNotReadUpdaterState', { value: localizeError(e) }) };
    }
    this.render();
    await this.checkBuildTools();
  }

  /** Only building from a branch needs git and the other tools; everyone else is left alone. */
  private async checkBuildTools(): Promise<void> {
    if (this.prereqsChecked || this.deps.ctl.store.state.settings.update_mode !== 'branch') return;
    if (!this.deps.source.updaterCheckPrerequisites) return;
    this.prereqsChecked = true;
    try {
      const prerequisites = await this.deps.source.updaterCheckPrerequisites();
      if (this.update.status) {
        this.update = { ...this.update, status: { ...this.update.status, prerequisites } };
        this.render();
      }
    } catch {
      // Non-fatal: prerequisites will still be checked before a branch build starts.
    }
  }

  private async saveUpdateMode(mode: UpdateMode): Promise<void> {
    this.update = { ...this.update, error: null, msg: null };
    const ok = await this.deps.ctl.updateSettings({ update_mode: mode });
    if (!ok) {
      this.update = { ...this.update, error: this.deps.ctl.lastSettingsError ?? tr('settings.couldNotSaveUpdateSource') };
    }
    this.render();
    await this.checkBuildTools();
  }

  private async saveUpdateBranch(branch: string): Promise<void> {
    this.update = { ...this.update, error: null, msg: null };
    const ok = await this.deps.ctl.updateSettings({ update_branch: branch });
    this.update = {
      ...this.update,
      msg: ok
        ? { ok: true, text: tr('settings.trackingBranch', { branch }) }
        : { ok: false, text: this.deps.ctl.lastSettingsError ?? tr('settings.couldNotSaveBranch') },
    };
    this.keys.delete('updates');
    this.render();
  }

  private coachAiServer(): 'ollama' | 'openai' | null {
    const provider = this.deps.ctl.store.state.settings.coach_ai_provider;
    return provider === 'ollama' || provider === 'openai' ? provider : null;
  }

  /** Ask the server which models it offers, with the URL and key as typed (saved ones otherwise). */
  private async discoverCoachModels(): Promise<void> {
    const provider = this.coachAiServer();
    const list = this.deps.source.coachListModels?.bind(this.deps.source);
    if (!provider || !list) return;
    const url = this.host.querySelector<HTMLInputElement>('#caUrl')?.value.trim() ?? '';
    const apiKey = this.host.querySelector<HTMLInputElement>('#caKey')?.value.trim() ?? '';
    const ticket = ++this.coachAiModelsTicket;
    const keep = this.coachAiModels?.provider === provider ? this.coachAiModels.models : [];
    this.coachAiModels = { provider, loading: true, error: null, models: keep };
    this.keys.delete('coachai');
    this.render();
    try {
      const result = await list({ provider, url: url || null, apiKey: apiKey || null });
      if (ticket !== this.coachAiModelsTicket) return;
      this.coachAiModels = { provider, loading: false, error: null, models: result.models };
    } catch (e) {
      if (ticket !== this.coachAiModelsTicket) return;
      this.coachAiModels = { provider, loading: false, error: e instanceof Error ? e.message : String(e), models: keep };
    }
    this.keys.delete('coachai');
    this.render();
  }

  private async saveCoachAi(patch: Partial<ReviewSettings>, okText: string): Promise<void> {
    this.coachAiMsg = null;
    this.coachAiSetup.forget();
    const ok = await this.deps.ctl.updateSettings(patch);
    this.coachAiMsg = ok
      ? { ok: true, text: okText }
      : { ok: false, text: this.deps.ctl.lastSettingsError ?? tr('coachAi.saveFailed') };
    this.keys.delete('coachai');
    this.render();
  }

  private async saveUpdateSetting(patch: Partial<ReviewSettings>, okText: string): Promise<void> {
    this.update = { ...this.update, error: null, msg: null };
    const ok = await this.deps.ctl.updateSettings(patch);
    if (ok && 'engine_path' in patch) this.deps.engineChanged();
    this.update = {
      ...this.update,
      msg: ok
        ? { ok: true, text: okText }
        : { ok: false, text: this.deps.ctl.lastSettingsError ?? tr('settings.saveFailed') },
    };
    await this.refreshUpdater();
  }

  private async loadUpdateBranches(): Promise<void> {
    if (!this.deps.source.updaterListBranches) return;
    this.update = { ...this.update, loadingBranches: true, error: null, msg: null };
    this.render();
    try {
      const branches: RemoteBranch[] = await this.deps.source.updaterListBranches();
      this.update = {
        ...this.update,
        branches,
        loadingBranches: false,
        msg: branches.length > 0
          ? { ok: true, text: tr('settings.loadedFromGitHub', { length: branches.length, value: branches.length === 1 ? tr('settings.branch') : tr('settings.branches') }) }
          : { ok: false, text: tr('settings.branchesEmpty') },
      };
    } catch (e) {
      this.update = {
        ...this.update,
        loadingBranches: false,
        error: localizeError(e),
      };
    }
    this.render();
  }

  private async resolveTypedBranch(mode: UpdateMode): Promise<string | null> {
    const st = this.deps.ctl.store.state.settings;
    const saved = st.update_branch?.trim() || 'main';
    if (mode !== 'branch') return saved;
    const input = this.host.querySelector<HTMLInputElement>('#set-updates form[data-form="updateBranch"] input[name="branch"]');
    const raw = input ? input.value : saved;
    const check = validateBranchName(raw);
    if (!check.ok) {
      this.update = { ...this.update, error: null, msg: { ok: false, text: check.message } };
      this.keys.delete('updates');
      this.render();
      return null;
    }
    if (check.branch !== saved) {
      const ok = await this.deps.ctl.updateSettings({ update_branch: check.branch });
      if (!ok) {
        this.update = { ...this.update, error: this.deps.ctl.lastSettingsError ?? tr('settings.couldNotSaveBranch') };
        this.render();
        return null;
      }
    }
    return check.branch;
  }

  private async checkUpdates(): Promise<void> {
    if (!this.deps.source.updaterCheck) return;
    const st = this.deps.ctl.store.state.settings;
    const mode: UpdateMode = st.update_mode === 'branch' ? 'branch' : 'releases';
    const branch = await this.resolveTypedBranch(mode);
    if (!branch) return;
    this.update = { ...this.update, checking: true, error: null, msg: null };
    this.render();
    try {
      const result = await this.deps.source.updaterCheck(mode, branch);
      const status = this.deps.source.updaterStatus ? await this.deps.source.updaterStatus() : this.update.status;
      this.update = {
        ...this.update,
        checking: false,
        status: status ? { ...status, last_check: result } : this.update.status,
      };
    } catch (e) {
      this.update = {
        ...this.update,
        checking: false,
        error: localizeError(e),
      };
    }
    this.render();
  }

  private async startUpdate(): Promise<void> {
    if (!this.deps.source.updaterStart) return;
    const st = this.deps.ctl.store.state.settings;
    const mode: UpdateMode = st.update_mode === 'branch' ? 'branch' : 'releases';
    const branch = await this.resolveTypedBranch(mode);
    if (!branch) return;
    this.update = { ...this.update, error: null, msg: null };
    this.render();
    try {
      const status = await this.deps.source.updaterStart(mode, branch);
      this.update = { ...this.update, status };
    } catch (e) {
      this.update = { ...this.update, error: localizeError(e) };
    }
    this.render();
  }

  private async cancelUpdate(): Promise<void> {
    if (!this.deps.source.updaterCancel) return;
    try {
      await this.deps.source.updaterCancel();
      await this.refreshUpdater();
    } catch (e) {
      this.update = { ...this.update, error: localizeError(e) };
      this.render();
    }
  }

  private async installUpdate(): Promise<void> {
    if (!this.deps.source.updaterInstallAndRestart) return;
    this.update = { ...this.update, error: null, msg: null };
    this.render();
    try {
      await this.deps.source.updaterInstallAndRestart();
    } catch (e) {
      this.update = { ...this.update, error: localizeError(e) };
      this.render();
    }
  }

  dispose(): void {
    this.resizeObserver?.disconnect();
    this.resizeObserver = null;
    if (this.onKeyDown) document.removeEventListener('keydown', this.onKeyDown);
    this.onKeyDown = null;
    this.unlistenUpdater?.();
    this.unlistenUpdater = null;
  }

  private backupAvailable(): boolean {
    const source = this.deps.source;
    return Boolean(source.backupArchive && source.stageArchiveRestore && source.archiveBackupStatus);
  }

  private async refreshBackup(): Promise<void> {
    if (!this.backupAvailable()) return;
    try {
      const status = await this.deps.source.archiveBackupStatus!();
      this.backup = { ...this.backup, status };
    } catch (e) {
      this.backup = { ...this.backup, msg: { ok: false, text: localizeError(e) } };
    }
    this.render();
  }

  private async backupArchive(): Promise<void> {
    this.backup = { ...this.backup, busy: 'backup', msg: null };
    this.render();
    try {
      const saved = await this.deps.source.backupArchive!({
        includePreferences: this.backup.includePreferences,
        webPreferences: collectWebPreferences(),
      });
      const msg = saved ? { ok: true, text: tr('backup.saved', { size: formatBytes(saved.bytes), path: saved.path }) } : null;
      this.backup = { ...this.backup, busy: null, msg };
    } catch (e) {
      this.backup = { ...this.backup, busy: null, msg: { ok: false, text: localizeError(e) } };
    }
    this.render();
  }

  private async restoreArchive(): Promise<void> {
    const confirmed = await openConfirmModal({
      title: tr('backup.confirmTitle'),
      text: tr('backup.confirmText'),
      confirmLabel: tr('backup.confirmButton'),
      danger: true,
    });
    if (!confirmed) return;
    this.backup = { ...this.backup, busy: 'restore', msg: null };
    this.render();
    try {
      const info = await this.deps.source.stageArchiveRestore!();
      if (info?.has_preferences) {
        // Separate question: the backup's preferences are not restored unless asked for.
        const usePreferences = await openConfirmModal({
          title: tr('backup.prefsTitle'),
          text: tr('backup.prefsText'),
          confirmLabel: tr('backup.prefsUse'),
          cancelLabel: tr('backup.prefsKeep'),
        });
        await this.deps.source.setArchiveRestorePreferences?.(usePreferences);
      }
      this.backup = { ...this.backup, busy: null };
    } catch (e) {
      this.backup = { ...this.backup, busy: null, msg: { ok: false, text: localizeError(e) } };
    }
    await this.refreshBackup();
  }

  private async cancelRestore(): Promise<void> {
    try {
      await this.deps.source.cancelArchiveRestore?.();
      this.backup = { ...this.backup, msg: { ok: true, text: tr('backup.cancelled') } };
    } catch (e) {
      this.backup = { ...this.backup, msg: { ok: false, text: localizeError(e) } };
    }
    await this.refreshBackup();
  }

  private async dismissRestoreResult(): Promise<void> {
    try {
      await this.deps.source.dismissRestoreResult?.();
    } catch {
      // Dismissing only hides the notice; it comes back on the next visit.
    }
    await this.refreshBackup();
  }

  private async deleteUpgradeCopy(name: string): Promise<void> {
    const confirmed = await openConfirmModal({
      title: tr('upgrade.deleteTitle'),
      text: tr('upgrade.deleteText', { name }),
      confirmLabel: tr('upgrade.deleteConfirm'),
      danger: true,
    });
    if (!confirmed) return;
    try {
      await this.deps.source.deleteUpgradeCopy?.(name);
      this.backup = { ...this.backup, msg: { ok: true, text: tr('upgrade.deleted') } };
    } catch (e) {
      this.backup = { ...this.backup, msg: { ok: false, text: localizeError(e) } };
    }
    await this.refreshBackup();
  }

  private async refreshLink(): Promise<void> {
    try {
      const report = await this.deps.source.linkHostStatus();
      this.link = { ...this.link, report, busy: null, error: null, extensionId: this.link.extensionId || knownChromiumExtensionId(report) };
    } catch (e) {
      this.link = { ...this.link, error: tr('settings.couldNotReadThePly', { value: localizeError(e) }) };
    }
    this.render();
  }

  /** Install, remove or check one browser's registration. Only ever reached from a click in this section. */
  private async runLink(browser: LinkBrowserId, kind: LinkJob): Promise<void> {
    const status = this.link.report?.browsers.find((b) => b.browser === browser);
    let extensionId: string | undefined;
    if (kind === 'install' && status?.format === 'chromium') {
      const picked = chromiumInstallId(this.link.extensionId, this.link.report?.pinned_chromium_extension_id ?? null);
      if ('error' in picked) {
        this.link = { ...this.link, idError: picked.error, error: null };
        this.render();
        this.host.querySelector<HTMLInputElement>('#linkExtId')?.focus();
        return;
      }
      extensionId = picked.id;
    }
    const { [browser]: _old, ...checks } = this.link.checks;
    void _old;
    this.link = { ...this.link, busy: { browser, kind }, error: null, idError: null, checks };
    this.render();
    try {
      if (kind === 'check') {
        const check = await this.deps.source.checkLinkHost(browser);
        this.link = { ...this.link, busy: null, checks: { ...checks, [browser]: check } };
      } else {
        const report = kind === 'install' ? await this.deps.source.installLinkHost(browser, extensionId) : await this.deps.source.uninstallLinkHost(browser);
        this.link = { ...this.link, report, busy: null };
      }
    } catch (e) {
      this.link = { ...this.link, busy: null, error: `${status?.label ?? browser}: ${localizeError(e)}` };
    }
    this.render();
    // The pressed button was replaced while the job ran; keep the keyboard where it was.
    if (document.activeElement === document.body) this.host.querySelector<HTMLElement>(`.lb-row[data-browser="${browser}"] .chip-btn`)?.focus({ preventScroll: true });
  }

  private async toggleLive(): Promise<void> {
    const ctl = this.deps.ctl;
    const on = ctl.store.state.settings.sealed_live === true;
    this.liveError = null;
    if (on) {
      this.liveBusy = true;
      this.render();
      try {
        await ctl.setSealedLive(false, false);
      } catch (e) {
        this.liveError = localizeError(e);
      }
      this.liveBusy = false;
      this.render();
      return;
    }
    await this.showWarning(true);
  }

  /** The warning dialog. `enable` = this is the way to turn the feature on; otherwise it is only read. */
  private async showWarning(enable: boolean): Promise<void> {
    const ctl = this.deps.ctl;
    let warning: string;
    try {
      warning = (await this.deps.source.sealedLiveWarning()).warning;
    } catch (e) {
      this.liveError = tr('settings.couldNotLoadTheWarning', { value: localizeError(e) });
      this.render();
      return;
    }
    if (!enable) {
      await openWarningModal({ title: tr('settings.duringGameAnalysis'), text: warning, confirmLabel: tr('settings.close'), readOnly: true, onConfirm: async () => undefined });
      return;
    }
    const confirmed = await openWarningModal({
      title: tr('settings.turnOnDuringGameAnalysis'),
      text: warning,
      confirmLabel: tr('settings.turnOn'),
      checkLabel: tr('settings.iHaveReadThisTurning'),
      onConfirm: () => ctl.setSealedLive(true, true),
    });
    this.keys.delete('live');
    this.render();
    if (!confirmed) {
      this.host.querySelector<HTMLElement>('[data-action="toggleLive"], [data-action="readWarning"]')?.focus();
    }
  }
}
