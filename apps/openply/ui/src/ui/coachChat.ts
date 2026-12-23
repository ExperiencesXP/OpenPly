import type { CoachSkill, ReplySegment } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';
import { coachAiConfigured, coachAiModelChoices, coachAiProviderLabel, coachErrorText, latestAnswer, resolveCoachModel, type CoachAbout, type CoachAction, type CoachChatMessage, type CoachChatState, type CoachChatView } from '../logic/coachChat';
import { documentLanguage, t as tr, tn } from '../i18n';
import { readCoachModel, writeCoachModel } from '../data/coachPrefs';
import { escapeHtml, icons } from './icons';

/**
 * The collapsible "Ask Coach" drawer, shared by Review, its summary, the Analysis board, Train and
 * Insights. Hidden unless Coach AI is configured in Settings. The question box is never
 * re-rendered, so typing survives every update.
 */
export interface CoachChatCallbacks {
  toggle(open: boolean): void;
  /** `model` is the box's pick from the default and pinned models. */
  ask(question: string, model: string): void;
  clear(): void;
  /** A verified move chip: replay `line` (UCI) from `fen` on the board. Absent in Insights. */
  playLine?(fen: string, line: string[], label: string): void;
  /** Show what an answer was about again. */
  goTo?(about: CoachAbout): void;
  /** One of the offers under an answer was clicked. Lines go to `playLine`. */
  act?(action: CoachAction): void;
}

/** One reply segment as HTML. Only engine-verified moves become clickable chips. */
export function segmentHtml(seg: ReplySegment, index: number, msgIndex: number, chips: boolean): string {
  if (seg.kind === 'text') return escapeHtml(seg.text).replace(/\n/g, '<br>');
  const label = escapeHtml(seg.san ?? seg.text);
  const title = escapeHtml(tr(`coachChat.check.${seg.check}`));
  if (seg.check === 'engine' && chips && seg.fen && seg.line.length) {
    const preview = escapeHtml(seg.line_san.join(' '));
    return `<button class="cc-chip is-engine" type="button" data-cc-play="${msgIndex}:${index}" title="${title}: ${preview}">${label}</button>`;
  }
  if (seg.check === 'illegal') {
    return `<span class="cc-move is-illegal" title="${title}"><s>${escapeHtml(seg.text)}</s><span class="sr-only"> ${escapeHtml(tr('coachChat.illegalMove'))}</span></span>`;
  }
  return `<span class="cc-move is-${seg.check}" title="${title}">${label}</span>`;
}

/** Which position an answer is about; a button back to it once the board has moved on. */
function aboutHtml(about: CoachAbout, msgIndex: number, now: CoachAbout | null): string {
  const text = escapeHtml(tr('coachChat.about', { what: about.label }));
  const reachable = (about.ply != null || about.key === 'game') && now && about.key !== now.key;
  if (!reachable) return `<span class="cc-about">${text}</span>`;
  const go = escapeHtml(tr('coachChat.aboutGo', { what: about.label }));
  return `<button class="cc-about link" type="button" data-cc-about="${msgIndex}" title="${go}">${text}</button>`;
}

export function messageHtml(m: CoachChatMessage, msgIndex: number, chips: boolean, now: CoachAbout | null = null): string {
  if (m.role === 'user') return `<li class="cc-msg is-user"><p><b>${escapeHtml(tr('coachChat.you'))}</b> ${escapeHtml(m.text)}</p></li>`;
  const body = (m.segments ?? [{ kind: 'text', text: m.text }]).map((seg, i) => segmentHtml(seg, i, msgIndex, chips)).join('');
  const warn = m.illegal?.length
    ? `<p class="cc-warn" role="note">${icons.warn(12)} ${escapeHtml(tn('coachChat.illegalCount', m.illegal.length))}</p>`
    : '';
  return `<li class="cc-msg is-coach">${m.about ? aboutHtml(m.about, msgIndex, now) : ''}<p>${body}</p>${warn}</li>`;
}

const ACTION_ICON: Record<CoachAction['kind'], (size?: number) => string> = {
  line: icons.eye,
  retry: icons.retry,
  train: icons.plus,
  again: icons.retry,
  game: icons.next,
};

function actionText(a: CoachAction): string {
  switch (a.kind) {
    case 'line': return tr('coachChat.act.line', { move: a.san });
    case 'retry': return tr('coachChat.act.retry', { move: a.label });
    case 'train': return tr('coachChat.act.train', { move: a.label });
    case 'again': return tr('coachChat.act.again');
    case 'game': return a.label ? tr('coachChat.act.gameNamed', { game: a.label }) : tr('coachChat.act.game');
  }
}

export function actionsHtml(actions: CoachAction[]): string {
  return actions
    .map((a, i) => `<button class="chip-btn" type="button" data-cc-act="${i}">${ACTION_ICON[a.kind](13)}<span>${escapeHtml(actionText(a))}</span></button>`)
    .join('');
}

export function startersHtml(questions: string[]): string {
  return questions.map((q, i) => `<button class="chip-btn" type="button" data-cc-ask="${i}"><span>${escapeHtml(q)}</span></button>`).join('');
}

export function skillsHtml(skills: CoachSkill[]): string {
  return skills.map((skill) => `<li>${escapeHtml(tr(`coachChat.skill.${skill}`))}</li>`).join('');
}

export function settingsLinkHtml(): string {
  return `<a class="cc-settings-link" href="#/settings?section=coachai">${escapeHtml(tr('coachChat.settingsLink'))}</a>`;
}

export class CoachChatDrawer {
  private root: HTMLElement;
  private log: HTMLOListElement;
  private input: HTMLTextAreaElement;
  private status: HTMLElement;
  private readonly progress: HTMLElement;
  private toggleBtn: HTMLButtonElement;
  private expandBtn: HTMLButtonElement;
  /** Whether the open chat takes the room of the panels around it. */
  private expanded = false;
  private body: HTMLElement;
  private lastLog = '';
  private lastCount = 0;
  private lastStatus = '';
  private lastProgress = '';
  private lastDraftRestore = '';
  private messages: CoachChatMessage[] = [];
  private view: CoachChatView | null = null;
  private readonly next: HTMLElement;
  private readonly starters: HTMLElement;
  private readonly now: HTMLElement;
  private lastNext = '';
  private lastStarters = '';
  private lastWords = '';
  private modelSelect: HTMLSelectElement;
  private lastModels = '';
  private model = '';

  constructor(
    private readonly host: HTMLElement,
    private readonly callbacks: CoachChatCallbacks,
    private readonly opts: { scope: 'position' | 'archive'; /** Function form follows the interface language. */ placeholder: string | (() => string); /** Remembers this box's model pick. */ box: string },
  ) {
    const id = opts.box;
    host.innerHTML = `
      <section class="coach-chat" hidden>
        <header class="cc-head">
          <button class="cc-toggle" type="button" aria-expanded="false" aria-controls="ccBody-${id}">${icons.bulb(14)}<span data-cc-text="title"></span><span class="cc-provider"></span>${icons.chevronDown(14)}</button>
          <label class="sr-only" for="ccModel-${id}" data-cc-text="model"></label>
          <select id="ccModel-${id}" class="cc-model" hidden></select>
          <button class="icon-btn cc-expand" type="button" aria-pressed="false"></button>
        </header>
        <div class="cc-body" id="ccBody-${id}" hidden>
          <p class="cc-privacy"></p>
          <ol class="cc-log" aria-live="polite"></ol>
          <div class="cc-next" role="group" hidden></div>
          <div class="cc-starters" role="group" hidden></div>
          <div class="cc-progress" hidden>
            <ul class="cc-skills"></ul>
            <div class="cc-thinking" role="group"><p></p></div>
          </div>
          <p class="cc-status" role="status"></p>
          <form class="cc-form">
            <p class="cc-now" id="ccNow-${id}" hidden></p>
            <label class="sr-only" for="ccInput-${id}" data-cc-text="question"></label>
            <textarea id="ccInput-${id}" class="cc-input" rows="2" maxlength="2000" aria-describedby="ccNow-${id}"></textarea>
            <div class="cc-actions">
              <button class="chip-btn" type="button" data-cc-clear data-cc-text="clear"></button>
              <button class="chip-btn" type="submit" data-primary data-cc-text="send"></button>
            </div>
          </form>
        </div>
      </section>`;
    this.root = host.querySelector('.coach-chat') as HTMLElement;
    this.log = host.querySelector('.cc-log') as HTMLOListElement;
    this.input = host.querySelector('.cc-input') as HTMLTextAreaElement;
    this.status = host.querySelector('.cc-status') as HTMLElement;
    this.toggleBtn = host.querySelector('.cc-toggle') as HTMLButtonElement;
    this.progress = host.querySelector('.cc-progress') as HTMLElement;
    this.expandBtn = host.querySelector('.cc-expand') as HTMLButtonElement;
    this.body = host.querySelector('.cc-body') as HTMLElement;
    this.modelSelect = host.querySelector('.cc-model') as HTMLSelectElement;
    this.next = host.querySelector('.cc-next') as HTMLElement;
    this.starters = host.querySelector('.cc-starters') as HTMLElement;
    this.now = host.querySelector('.cc-now') as HTMLElement;
    this.starters.addEventListener('click', (e) => {
      const at = (e.target as HTMLElement).closest<HTMLElement>('[data-cc-ask]')?.dataset['ccAsk'];
      const question = at == null ? undefined : this.view?.starters[Number(at)];
      if (question) callbacks.ask(question, this.model);
    });
    this.next.addEventListener('click', (e) => {
      const at = (e.target as HTMLElement).closest<HTMLElement>('[data-cc-act]')?.dataset['ccAct'];
      const action = at == null ? undefined : this.view?.actions[Number(at)];
      if (!action) return;
      if (action.kind === 'line') callbacks.playLine?.(action.fen, action.line, tr('coachChat.lineLabel', { move: action.san }));
      else callbacks.act?.(action);
    });
    this.modelSelect.addEventListener('change', () => {
      this.model = this.modelSelect.value;
      writeCoachModel(opts.box, this.model);
      this.paintProvider();
    });
    this.modelSelect.addEventListener('keydown', (e) => e.stopPropagation());
    this.toggleBtn.addEventListener('click', () => {
      const open = this.body.hasAttribute('hidden');
      callbacks.toggle(open);
      if (open) this.reveal();
    });
    this.expandBtn.addEventListener('click', () => {
      const open = !this.body.hasAttribute('hidden');
      this.expanded = !(open && this.expanded);
      this.paintExpanded(open);
      // Expanding a closed chat opens it.
      if (!open) callbacks.toggle(true);
      this.reveal();
    });
    host.querySelector('.cc-form')?.addEventListener('submit', (e) => {
      e.preventDefault();
      this.submit();
    });
    this.input.addEventListener('keydown', (e) => {
      // Keep Review's keyboard shortcuts away from typing.
      e.stopPropagation();
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        this.submit();
      }
    });
    host.querySelector('[data-cc-clear]')?.addEventListener('click', () => callbacks.clear());
    this.log.addEventListener('keydown', (e) => {
      // These scroll a long answer here; Review would step through the moves.
      if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End'].includes(e.key)) e.stopPropagation();
    });
    this.log.addEventListener('click', (e) => {
      const topic = (e.target as HTMLElement).closest<HTMLElement>('[data-cc-about]');
      const about = topic ? this.messages[Number(topic.dataset['ccAbout'])]?.about : null;
      if (about) callbacks.goTo?.(about);
      const chip = (e.target as HTMLElement).closest<HTMLElement>('[data-cc-play]');
      if (!chip || !callbacks.playLine) return;
      const [mi, si] = (chip.dataset['ccPlay'] ?? '').split(':').map(Number);
      const seg = this.messages[mi ?? -1]?.segments?.[si ?? -1];
      if (seg?.kind === 'move' && seg.fen && seg.line.length) {
        callbacks.playLine(seg.fen, seg.line, tr('coachChat.lineLabel', { move: seg.line_san[0] ?? seg.text }));
      }
    });
  }

  private submit(): void {
    const question = this.input.value.trim();
    if (!question) return;
    this.input.value = '';
    this.callbacks.ask(question, this.model);
  }

  private settings: ReviewSettings | null = null;

  private paintProvider(): void {
    if (!this.settings) return;
    const provider = this.toggleBtn.querySelector('.cc-provider') as HTMLElement;
    // With a picker the model is shown there; the label then only names a local model's host.
    provider.textContent = this.modelSelect.hidden
      ? coachAiProviderLabel(this.settings, this.model)
      : this.settings.coach_ai_provider === 'ollama' ? tr('coachChat.local') : '';
  }

  /** Open the chat from elsewhere on the screen and put the cursor in its box. */
  focus(): void {
    this.reveal();
    this.input.focus({ preventScroll: true });
  }

  /** Bring the whole chat into view where the panels around it scroll. */
  private reveal(): void {
    this.root.scrollIntoView({ block: 'nearest' });
  }

  /** The stylesheets give an expanded chat the room of its neighbours. */
  private paintExpanded(open: boolean): void {
    const on = open && this.expanded;
    if (on === this.root.classList.contains('is-expanded') && this.expandBtn.title) return;
    this.root.classList.toggle('is-expanded', on);
    this.expandBtn.setAttribute('aria-pressed', String(on));
    this.expandBtn.setAttribute('aria-label', tr('coachChat.expand'));
    this.expandBtn.title = tr(on ? 'coachChat.shrink' : 'coachChat.expand');
    this.expandBtn.innerHTML = on ? icons.shrink(16) : icons.expand(16);
  }

  /**
   * The skills in use and a glimpse of the model's reasoning, only while an answer is pending.
   * Returns whether a part appeared or went away (new words in the glimpse do not count).
   */
  private paintProgress(state: CoachChatState): boolean {
    const { skills, thinking } = state.progress;
    this.progress.hidden = !state.busy || (!skills.length && !thinking);
    const list = this.progress.querySelector('.cc-skills') as HTMLElement;
    list.setAttribute('aria-label', tr('coachChat.skillsLoaded'));
    const glimpse = this.progress.querySelector('.cc-thinking') as HTMLElement;
    const shape = `${this.progress.hidden}|${skills.join()}|${!thinking}`;
    const changed = shape !== this.lastProgress;
    if (changed) list.innerHTML = skillsHtml(skills);
    this.lastProgress = shape;
    glimpse.hidden = !thinking;
    glimpse.setAttribute('aria-label', tr('coachChat.thinkingLabel'));
    (glimpse.firstElementChild as HTMLElement).textContent = thinking;
    return changed;
  }

  private statusText(state: CoachChatState): string {
    switch (state.progress.stage) {
      case 'reading': return tr(this.scope() === 'archive' ? 'coachChat.readingArchive' : this.scope() === 'game' ? 'coachChat.readingGame' : 'coachChat.readingPosition');
      case 'thinking': return tr('coachChat.thinking');
      case 'writing': return tr('coachChat.writing');
    }
  }

  /** The default and pinned models; the select shows only when there is a choice. */
  private paintModels(settings: ReviewSettings): void {
    const choices = coachAiModelChoices(settings);
    this.model = resolveCoachModel(settings, this.model || readCoachModel(this.opts.box));
    const key = JSON.stringify([choices, this.model, documentLanguage()]);
    if (key !== this.lastModels) {
      this.lastModels = key;
      this.modelSelect.innerHTML = choices
        .map((m, i) => `<option value="${escapeHtml(m)}"${m === this.model ? ' selected' : ''}>${escapeHtml(i === 0 ? tr('coachChat.modelDefault', { model: m }) : m)}</option>`)
        .join('');
      this.modelSelect.hidden = choices.length < 2;
    }
  }

  private scope(): 'position' | 'game' | 'archive' {
    return this.view?.scope ?? this.opts.scope;
  }

  /** The words around the chat: they follow the interface language and the screen's scope. */
  private paintWords(): void {
    const scope = this.scope();
    const key = `${documentLanguage()}|${scope}`;
    if (key === this.lastWords) return;
    this.lastWords = key;
    const words = { title: tr('coachChat.title'), model: tr('coachChat.model'), question: tr('coachChat.question'), clear: tr('coachChat.clear'), send: tr('coachChat.send') };
    for (const el of this.root.querySelectorAll<HTMLElement>('[data-cc-text]')) el.textContent = words[el.dataset['ccText'] as keyof typeof words];
    this.root.setAttribute('aria-label', words.title);
    this.modelSelect.title = tr('coachChat.modelHint');
    this.next.setAttribute('aria-label', tr('coachChat.actions'));
    this.starters.setAttribute('aria-label', tr('coachChat.starters'));
    this.log.setAttribute('aria-label', tr('coachChat.conversation'));
    const privacy = tr(scope === 'archive' ? 'coachChat.privacyArchive' : scope === 'game' ? 'coachChat.privacyGame' : 'coachChat.privacyPosition');
    (this.root.querySelector('.cc-privacy') as HTMLElement).innerHTML = `${escapeHtml(privacy)} ${settingsLinkHtml()}`;
    const { placeholder } = this.opts;
    this.input.placeholder = scope === 'game' ? tr('coachChat.placeholderGame') : typeof placeholder === 'string' ? placeholder : placeholder();
    this.expandBtn.title = '';
  }

  /** Swap a part's markup without dropping keyboard focus to the page when a button in it goes. */
  private swap(host: HTMLElement, html: string): void {
    const held = host.contains(document.activeElement);
    host.innerHTML = html;
    if (held) this.input.focus({ preventScroll: true });
  }

  /** Offers under the latest answer, and questions to start with for something not yet asked about. */
  private paintOffers(state: CoachChatState): void {
    const answer = latestAnswer(state);
    const actions = answer ? actionsHtml(this.view?.actions ?? []) : '';
    const last = state.messages[state.messages.length - 1];
    const fresh = !state.busy && (!last || (!!this.view?.about && last.about?.key !== this.view.about.key));
    const starters = fresh ? startersHtml(this.view?.starters ?? []) : '';
    if (actions !== this.lastNext) this.swap(this.next, actions);
    if (starters !== this.lastStarters) this.swap(this.starters, starters);
    this.lastNext = actions;
    this.lastStarters = starters;
    this.next.hidden = !actions;
    this.starters.hidden = !starters;
    // Only worth saying once the conversation has been about something else.
    const about = this.view?.about;
    const now = about && last && last.about && last.about.key !== about.key ? tr('coachChat.nextAbout', { what: about.label }) : '';
    if (this.now.textContent !== now) this.now.textContent = now;
    this.now.hidden = !now;
  }

  /** Show or hide the drawer and refresh the conversation. */
  update(state: CoachChatState, settings: ReviewSettings, available: boolean, view: CoachChatView | null = null): void {
    const visible = available && coachAiConfigured(settings);
    this.root.hidden = !visible;
    if (!visible) return;
    this.view = view;
    this.paintWords();
    this.toggleBtn.setAttribute('aria-expanded', String(state.open));
    this.body.hidden = !state.open;
    this.paintExpanded(state.open);
    let grew = this.paintProgress(state);
    this.settings = settings;
    this.paintModels(settings);
    this.paintProvider();
    this.messages = state.messages;
    const chips = this.opts.scope === 'position' && !!this.callbacks.playLine;
    const now = this.callbacks.goTo ? view?.about ?? null : null;
    const html = state.messages.map((m, i) => messageHtml(m, i, chips, now)).join('');
    if (html !== this.lastLog) {
      const added = state.messages.length !== this.lastCount;
      const scroll = this.log.scrollTop;
      const held = this.log.contains(document.activeElement);
      this.lastLog = html;
      this.lastCount = state.messages.length;
      this.log.innerHTML = html;
      // Focusable, so a long answer scrolls with the keyboard too.
      if (html) this.log.tabIndex = 0;
      else this.log.removeAttribute('tabindex');
      if (held) (html ? this.log : this.input).focus({ preventScroll: true });
      // Show a long answer from its first line, not its last. A move to another position only
      // turns labels into links, so the place being read stays.
      const last = this.log.lastElementChild as HTMLElement | null;
      if (last) this.log.scrollTop = added ? last.offsetTop - this.log.offsetTop : scroll;
      grew ||= added;
    }
    // Offers that follow the board while stepping through moves must not scroll the page.
    this.paintOffers(state);
    const status = state.busy
      ? escapeHtml(this.statusText(state))
      : state.error
        ? `<span class="is-wrong">${escapeHtml(coachErrorText(state.error))}</span>`
        : '';
    // Reasoning updates arrive several times a second: announce the status only when it changes.
    if (status !== this.lastStatus) {
      this.lastStatus = status;
      this.status.innerHTML = status;
    }
    this.status.classList.toggle('is-error', !!state.error && !state.busy);
    // A failed question comes back to the box once, so it can be sent again.
    if (state.draft && state.draft !== this.lastDraftRestore && !this.input.value) {
      this.input.value = state.draft;
    }
    this.lastDraftRestore = state.draft;
    if (grew && state.open && state.messages.length) this.reveal();
    const submit = this.host.querySelector<HTMLButtonElement>('.cc-form [type="submit"]');
    if (submit) submit.disabled = state.busy;
  }
}
