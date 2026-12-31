import type { CoachSkill, ReplySegment } from '../data/appTypes';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import { builtInOffers, builtInQuestion, coachAiConfigured, coachAiModelChoices, coachAiProviderLabel, coachErrorText, coachTogether, latestAnswer, resolveCoachModel, type BuiltInReply, type CoachAbout, type CoachAction, type CoachChatMessage, type CoachChatState, type CoachChatView } from '../logic/coachChat';
import { documentLanguage, t as tr, tn } from '../i18n';
import { readCoachModel, readModelHintSeen, writeCoachModel, writeModelHintSeen } from '../data/coachPrefs';
import { spansToHtml, spansToPlain } from './format';
import { escapeHtml, icons } from './icons';

/**
 * The conversation with the coach, shared by Review, its summary, the Analysis board, Train and
 * Insights. Offered questions are answered from the stored analysis; the question box needs a
 * model. It shows only where the coach has something to answer with. The question box is never
 * re-rendered, so typing survives every update.
 */
export interface CoachChatCallbacks {
  toggle(open: boolean): void;
  /** `model` is the box's pick from the default and pinned models. */
  ask(question: string, model: string): void;
  /** An offered question was picked: show its stored answer. */
  tell?(reply: BuiltInReply): void;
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

/** Who said it: the built-in coach, or the model by name. */
function whoHtml(m: CoachChatMessage): string {
  const text = m.builtIn ? tr('oneCoach.builtIn') : m.model ? tr('oneCoach.model', { model: m.model }) : '';
  return text ? `<span class="cc-who">${escapeHtml(text)}</span>` : '';
}

/** `settings` words a stored answer; `inline` leaves out what the card around it already says. */
export function messageHtml(m: CoachChatMessage, msgIndex: number, chips: boolean, now: CoachAbout | null = null, settings: ReviewSettings = DEFAULT_SETTINGS, inline = false): string {
  if (m.role === 'user') return `<li class="cc-msg is-user"><p><b>${escapeHtml(tr('coachChat.you'))}</b> ${escapeHtml(m.text)}</p></li>`;
  const body = m.builtIn
    // Moves light up on the board only where the card is beside it.
    ? inline || m.builtIn.reply.answer.every((span) => span.kind === 'text') ? spansToHtml(m.builtIn.reply.answer, m.builtIn.cls, settings) : escapeHtml(spansToPlain(m.builtIn.reply.answer, m.builtIn.cls, settings))
    : (m.segments ?? [{ kind: 'text', text: m.text }]).map((seg, i) => segmentHtml(seg, i, msgIndex, chips)).join('');
  const about = m.about && !(inline && m.about.key === now?.key) ? aboutHtml(m.about, msgIndex, now) : '';
  const meta = [whoHtml(m), about].filter(Boolean).join(' ');
  const warn = m.illegal?.length
    ? `<p class="cc-warn" role="note">${icons.warn(12)} ${escapeHtml(tn('coachChat.illegalCount', m.illegal.length))}</p>`
    : m.stale ? `<p class="cc-warn" role="note">${icons.info(12)} ${escapeHtml(m.stale)}</p>` : '';
  return `<li class="cc-msg is-coach">${meta ? `<div class="cc-meta">${meta}</div>` : ''}<p>${body}</p>${warn}</li>`;
}

const ACTION_ICON: Record<CoachAction['kind'], (size?: number) => string> = {
  line: icons.eye,
  retry: icons.retry,
  train: icons.plus,
  again: icons.retry,
  game: icons.next,
  goto: icons.next,
  'train-claim': icons.next,
};

function actionText(a: CoachAction): string {
  switch (a.kind) {
    case 'line': return tr('coachChat.act.line', { move: a.san });
    case 'retry': return tr('coachChat.act.retry', { move: a.label });
    case 'train': return tr('coachChat.act.train', { move: a.label });
    case 'again': return tr('coachChat.act.again');
    case 'goto': return tr('coachChat.aboutGo', { what: a.label });
    case 'train-claim': return tr('insights.trainThis');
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

export function offersHtml(offers: BuiltInReply[]): string {
  return offers.map((r, i) => `<button class="chip-btn" type="button" data-cc-built="${i}"><span>${escapeHtml(builtInQuestion(r) ?? '')}</span></button>`).join('');
}

export function skillsHtml(skills: CoachSkill[]): string {
  return skills.map((skill) => `<li>${escapeHtml(tr(`coachChat.skill.${skill}`))}</li>`).join('');
}

export function settingsLinkHtml(): string {
  return `<a class="cc-settings-link" href="#/settings?section=coachai">${escapeHtml(tr('coachChat.settingsLink'))}</a>`;
}

export interface CoachAskItem {
  kind: 'built' | 'ask' | 'own' | 'earlier';
  index?: number;
  label: string;
}

export class CoachChatDrawer {
  /** The conversation itself. The coach's card takes it in; elsewhere it stays on its host. */
  readonly root: HTMLElement;
  private log: HTMLOListElement;
  private input: HTMLTextAreaElement;
  private status: HTMLElement;
  private readonly progress: HTMLElement;
  private toggleBtn: HTMLButtonElement;
  private expandBtn: HTMLButtonElement;
  /** Whether the open chat takes the room of the panels around it. */
  private expanded = false;
  private body: HTMLElement;
  private lastRows: string[] = [];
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
  private readonly head: HTMLElement;
  private readonly form: HTMLElement;
  private readonly setUp: HTMLElement;
  private readonly earlierBtn: HTMLButtonElement;
  private readonly privacy: HTMLElement;
  private offers: BuiltInReply[] = [];
  private askList: CoachAskItem[] = [];
  private last: Parameters<CoachChatDrawer['update']> | null = null;
  /** Folded turns that stay in view for now: a question on its way, or its answer just in. */
  private readonly kept = new Set<CoachChatMessage>();
  private topic = '';
  private earlier = false;
  /** The question box is out although nothing has been asked here yet. */
  private composing = false;
  private hint = false;
  /** The first new turn, to be brought into view once the conversation is in its place. */
  private added: HTMLElement | null = null;
  private wants: 'next' | 'input' | null = null;
  /** A question just failed: the reason and the box with the question in it must be in view. */
  private failed = false;

  constructor(
    private readonly host: HTMLElement,
    private readonly callbacks: CoachChatCallbacks,
    private readonly opts: { scope: 'position' | 'archive'; /** Function form follows the interface language. */ placeholder: string | (() => string); /** Remembers this box's model pick. */ box: string; /** Once shown, stays, so that nothing around it moves. */ steady?: boolean },
  ) {
    const id = opts.box;
    host.innerHTML = `
      <section class="coach-chat" hidden>
        <header class="cc-head">
          <button class="cc-toggle" type="button" aria-expanded="false" aria-controls="ccBody-${id}">${icons.bulb(14)}<span data-cc-text="title"></span><span class="cc-provider"></span>${icons.chevronDown(14)}</button>
          <select class="cc-model" hidden></select>
          <button class="icon-btn cc-expand" type="button" aria-pressed="false"></button>
        </header>
        <div class="cc-body" id="ccBody-${id}" hidden>
          <p class="cc-title" data-cc-text="title" aria-hidden="true"></p>
          <p class="cc-privacy"></p>
          <button class="cc-earlier link" type="button" hidden></button>
          <ol class="cc-log" aria-live="polite"></ol>
          <div class="cc-next" role="group" hidden></div>
          <div class="cc-starters" role="group" hidden></div>
          <div class="cc-progress" hidden>
            <ul class="cc-skills"></ul>
            <div class="cc-thinking" role="group"><p></p></div>
          </div>
          <p class="cc-status" role="status"></p>
          <p class="cc-setup" hidden></p>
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
    this.head = host.querySelector('.cc-head') as HTMLElement;
    this.form = host.querySelector('.cc-form') as HTMLElement;
    this.setUp = host.querySelector('.cc-setup') as HTMLElement;
    this.earlierBtn = host.querySelector('.cc-earlier') as HTMLButtonElement;
    this.privacy = host.querySelector('.cc-privacy') as HTMLElement;
    this.starters.addEventListener('click', (e) => this.pick(e.target as HTMLElement));
    this.earlierBtn.addEventListener('click', () => {
      this.earlier = !this.earlier;
      this.repaint();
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

  /** A question chip was clicked, here or in the footer of the coach's card. */
  pick(target: HTMLElement): void {
    const chip = target.closest<HTMLElement>('[data-cc-built], [data-cc-ask], [data-cc-own], [data-cc-earlier]');
    if (!chip) return;
    if (chip.matches('[data-cc-earlier]')) {
      this.earlier = true;
      this.wants = 'next';
      this.callbacks.toggle(true);
      return;
    }
    const { ccBuilt, ccAsk } = chip.dataset;
    if (ccBuilt != null) {
      const reply = this.offers[Number(ccBuilt)];
      if (!reply) return;
      this.wants = 'next';
      this.callbacks.tell?.(reply);
    } else if (ccAsk != null) {
      const question = this.view?.starters[Number(ccAsk)];
      if (!question) return;
      // The box stays out: a question that fails comes back to it.
      this.composing = true;
      this.callbacks.ask(question, this.model);
    } else {
      this.composing = true;
      this.wants = 'input';
      this.callbacks.toggle(true);
    }
  }

  /** Back from the coach's card to its own place. */
  home(): void {
    if (this.root.parentElement !== this.host) this.host.append(this.root);
  }

  /** Structured questions for the card's Ask menu until the conversation starts; [] once talking. */
  askItems(): CoachAskItem[] {
    if (this.root.hidden || this.root.classList.contains('is-talking')) return [];
    const items = [...this.askList];
    const earlier = this.earlierBtn.hidden ? '' : (this.earlierBtn.textContent ?? '').trim();
    if (earlier) items.push({ kind: 'earlier', label: earlier });
    return items;
  }

  private repaint(): void {
    if (!this.last) return;
    this.update(...this.last);
    this.settle();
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
    if (!coachAiConfigured(this.settings)) {
      provider.textContent = '';
      return;
    }
    // With a picker the model is shown there; the label then only names a local model's host.
    provider.textContent = this.modelSelect.hidden
      ? coachAiProviderLabel(this.settings, this.model)
      : this.settings.coach_ai_provider === 'ollama' ? tr('coachChat.local') : '';
  }

  /** Open the chat from elsewhere on the screen and put the cursor in its box. */
  focus(): void {
    if (!this.composing && this.view?.topics) {
      this.composing = true;
      this.repaint();
    }
    this.reveal();
    this.input.focus({ preventScroll: true });
  }

  /** Bring the whole chat into view where the panels around it scroll. */
  private reveal(): void {
    if (!this.card()) this.root.scrollIntoView({ block: 'nearest' });
  }

  /** Bring the end of the conversation, the question box, into view. */
  private revealForm(): void {
    const card = this.card();
    if (!card) this.form.scrollIntoView({ block: 'nearest' });
    else card.scrollTop += Math.max(0, this.form.getBoundingClientRect().bottom - card.getBoundingClientRect().bottom + 8);
  }

  /** The scrolling part of the coach's card, while the conversation is in it. */
  private card(): HTMLElement | null {
    return this.root.closest<HTMLElement>('.coach-body');
  }

  /**
   * Bring what is new into view and keep keyboard focus in the conversation. Called once the
   * conversation is where it belongs: the card is painted after it.
   */
  settle(): void {
    const added = this.added;
    this.added = null;
    const card = this.card();
    if (added && card) card.scrollTop += added.getBoundingClientRect().top - card.getBoundingClientRect().top - 4;
    const wants = this.wants;
    if (wants === 'input' && !this.form.hidden) {
      this.wants = null;
      this.input.focus({ preventScroll: true });
      this.revealForm();
    } else if (wants === 'next' && (added || this.earlier)) {
      this.wants = null;
      const next = this.starters.querySelector<HTMLElement>('button') ?? (this.log.lastElementChild as HTMLElement | null);
      if (next && !next.matches('button')) next.tabIndex = -1;
      next?.focus({ preventScroll: true });
    }
    if (this.failed && !this.form.hidden && !this.body.hasAttribute('hidden')) this.revealForm();
    this.failed = false;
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
    const together = !!this.settings && coachTogether(this.settings);
    const key = `${documentLanguage()}|${scope}|${together}|${!!this.view?.topics}`;
    if (key === this.lastWords) return;
    this.lastWords = key;
    const words = { title: tr(together ? 'oneCoach.title' : 'coachChat.title'), question: tr('coachChat.question'), clear: tr('coachChat.clear'), send: tr('coachChat.send') };
    for (const el of this.root.querySelectorAll<HTMLElement>('[data-cc-text]')) el.textContent = words[el.dataset['ccText'] as keyof typeof words];
    this.root.setAttribute('aria-label', words.title);
    this.modelSelect.setAttribute('aria-label', tr('coachChat.model'));
    this.modelSelect.title = tr('coachChat.modelHint');
    this.next.setAttribute('aria-label', tr('coachChat.actions'));
    this.starters.setAttribute('aria-label', tr('coachChat.starters'));
    this.log.setAttribute('aria-label', tr('coachChat.conversation'));
    const privacy = tr(scope === 'archive' ? 'coachChat.privacyArchive' : scope === 'game' ? 'coachChat.privacyGame' : 'coachChat.privacyPosition');
    this.privacy.innerHTML = `${escapeHtml(privacy)} ${settingsLinkHtml()}`;
    this.setUp.innerHTML = `${escapeHtml(tr('oneCoach.setUp'))} ${settingsLinkHtml()}`;
    const { placeholder } = this.opts;
    this.input.placeholder = this.view?.topics ? tr('oneCoach.placeholder') : scope === 'game' ? tr('coachChat.placeholderGame') : typeof placeholder === 'string' ? placeholder : placeholder();
    this.expandBtn.title = '';
  }

  /** Swap a part's markup without dropping keyboard focus to the page when a button in it goes. */
  private swap(host: HTMLElement, html: string): void {
    const held = host.contains(document.activeElement);
    host.innerHTML = html;
    if (held) this.input.focus({ preventScroll: true });
  }

  /** Offers under the latest answer, and questions to ask next. */
  private paintOffers(state: CoachChatState, model: boolean): void {
    const answer = latestAnswer(state);
    const view = this.view;
    const actions = answer ? actionsHtml(view?.actions ?? []) : '';
    const last = state.messages[state.messages.length - 1];
    const about = view?.about;
    this.offers = view?.builtIn && about ? builtInOffers(state.messages, view.builtIn.replies, about.key) : [];
    const fresh = model && !state.busy && (!last || (!!about && last.about?.key !== about.key));
    const starterList = !this.offers.length && fresh ? (view?.starters ?? []) : [];
    const questions = this.offers.length ? offersHtml(this.offers) : starterList.length ? startersHtml(starterList) : '';
    const canOwn = model && this.form.hidden;
    const own = canOwn ? `<button class="chip-btn" type="button" data-cc-own>${icons.edit(13)}<span>${escapeHtml(tr('oneCoach.own'))}</span></button>` : '';
    const starters = questions + own;
    this.askList = [
      ...(this.offers.length
        ? this.offers.map((r, index): CoachAskItem => ({ kind: 'built', index, label: builtInQuestion(r) ?? '' })).filter((x) => x.label)
        : starterList.map((label, index): CoachAskItem => ({ kind: 'ask', index, label }))),
      ...(canOwn ? [{ kind: 'own' as const, label: tr('oneCoach.own') }] : []),
    ];
    if (actions !== this.lastNext) this.swap(this.next, actions);
    if (starters !== this.lastStarters) this.swap(this.starters, starters);
    this.lastNext = actions;
    this.lastStarters = starters;
    this.next.hidden = !actions;
    this.starters.hidden = !starters;
    // Only worth saying once the conversation has been about something else.
    const now = about && last && last.about && last.about.key !== about.key ? tr('coachChat.nextAbout', { what: about.label }) : '';
    if (this.now.textContent !== now) this.now.textContent = now;
    this.now.hidden = !now;
  }

  /** The turns in view: about what is on the screen, unless the reader opened the earlier ones. */
  private visible(state: CoachChatState, topics: string[] | undefined): Set<CoachChatMessage> {
    if (!topics) return new Set(state.messages);
    const topic = topics.join('|');
    if (topic !== this.topic) {
      this.topic = topic;
      this.kept.clear();
      this.earlier = false;
      if (!this.input.value.trim()) this.composing = false;
    }
    const pending = state.busy ? state.messages.at(-1) : undefined;
    const prevSet = new Set(this.messages);
    const curSet = new Set(state.messages);
    const topicSet = new Set(topics);
    for (const m of state.messages) if (m === pending || !prevSet.has(m)) this.kept.add(m);
    for (const m of this.kept) if (!curSet.has(m)) this.kept.delete(m);
    const ownSet = new Set<CoachChatMessage>();
    for (const m of state.messages) {
      if (this.kept.has(m) || (!!m.about && topicSet.has(m.about.key))) ownSet.add(m);
    }
    let folded = 0;
    for (const m of state.messages) {
      if (m.role === 'assistant' && !ownSet.has(m)) folded++;
    }
    this.earlierBtn.hidden = !folded;
    const text = folded ? this.earlier ? tr('oneCoach.earlierHide') : tn('oneCoach.earlier', folded) : '';
    if (this.earlierBtn.textContent !== text) this.earlierBtn.textContent = text;
    this.earlierBtn.setAttribute('aria-expanded', String(this.earlier));
    return this.earlier ? curSet : ownSet;
  }

  /** Said once: what the built-in coach cannot do, and where to change that. */
  private paintSetUp(told: boolean, possible: boolean): void {
    if (!told || !possible) this.hint = false;
    else if (!this.hint && !readModelHintSeen()) {
      this.hint = true;
      writeModelHintSeen();
    }
    this.setUp.hidden = !this.hint;
  }

  /**
   * Show or hide the conversation and refresh it. `available`: a model may be asked here, once one
   * is configured. The caller settles it when `view.topics` puts it in the coach's card.
   */
  update(state: CoachChatState, settings: ReviewSettings, available: boolean, view: CoachChatView | null = null): void {
    this.last = [state, settings, available, view];
    const model = available && coachAiConfigured(settings);
    const topics = view?.topics;
    const inline = !!topics;
    const visible = model || !!view?.builtIn;
    const shown = this.visible(state, topics);
    // Without a model there must be something to ask or to read.
    const offers = view?.builtIn && view.about ? builtInOffers(state.messages, view.builtIn.replies, view.about.key).length : 0;
    const nothing = !model && !offers && !state.messages.length;
    this.root.hidden = !visible || (nothing && !(this.opts.steady && !this.root.hidden));
    if (this.root.hidden) return;
    this.view = view;
    this.settings = settings;
    this.root.classList.toggle('is-inline', inline);
    this.head.hidden = inline;
    this.paintWords();
    const open = inline || state.open;
    if (inline) this.toggleBtn.removeAttribute('aria-expanded');
    else this.toggleBtn.setAttribute('aria-expanded', String(state.open));
    this.body.hidden = !open;
    const talking = shown.size > 0 || (model && this.composing);
    this.root.classList.toggle('is-talking', talking);
    this.form.hidden = !model || (inline && !talking);
    this.privacy.hidden = this.form.hidden || (inline && state.messages.some((m) => m.role === 'assistant' && !m.builtIn));
    this.paintExpanded(open && !inline);
    let grew = this.paintProgress(state);
    this.paintModels(settings);
    // In the card the choice of model sits beside the question it is for.
    const place = inline ? this.form.querySelector('.cc-actions')! : this.head;
    if (this.modelSelect.parentElement !== place) place.insertBefore(this.modelSelect, inline ? place.firstChild : this.expandBtn);
    this.paintProvider();
    const knownSet = new Set(this.messages);
    this.messages = state.messages;
    const chips = this.opts.scope === 'position' && !!this.callbacks.playLine;
    const now = this.callbacks.goTo ? view?.about ?? null : null;
    const rows = state.messages.map((m, i) => [m, i] as const).filter(([m]) => shown.has(m));
    const rowHtmls = rows.map(([m, i]) => messageHtml(m, i, chips, now, settings, inline));
    let changed = rowHtmls.length !== this.lastRows.length;
    if (!changed) {
      for (let k = 0; k < rowHtmls.length; k++) {
        if (rowHtmls[k] !== this.lastRows[k]) {
          changed = true;
          break;
        }
      }
    }
    if (changed) {
      const added = state.messages.length !== this.lastCount;
      const scroll = this.log.scrollTop;
      const held = this.log.contains(document.activeElement);
      const prevRows = this.lastRows;
      this.lastRows = rowHtmls;
      this.lastCount = state.messages.length;
      if (rowHtmls.length === 0) {
        this.log.innerHTML = '';
      } else if (prevRows.length === 0 || this.log.children.length !== prevRows.length) {
        this.log.innerHTML = rowHtmls.join('');
      } else {
        while (this.log.children.length > rowHtmls.length) {
          this.log.lastElementChild?.remove();
        }
        const scratch = document.createElement('ol');
        for (let k = 0; k < rowHtmls.length; k++) {
          if (k < prevRows.length && rowHtmls[k] === prevRows[k]) continue;
          scratch.innerHTML = rowHtmls[k]!;
          const li = scratch.firstElementChild;
          if (!li) continue;
          const existing = this.log.children[k];
          if (existing) this.log.replaceChild(li, existing);
          else this.log.appendChild(li);
        }
      }
      // Focusable, so a long answer scrolls with the keyboard too.
      if (rowHtmls.length) this.log.tabIndex = 0;
      else this.log.removeAttribute('tabindex');
      if (held && !this.log.contains(document.activeElement)) (rowHtmls.length ? this.log : this.input).focus({ preventScroll: true });
      // Show a long answer from its first line, not its last. A move to another position only
      // turns labels into links, so the place being read stays.
      const at = rows.findIndex(([m]) => !knownSet.has(m));
      const first = (this.log.children[at] ?? this.log.lastElementChild) as HTMLElement | null;
      if (first) this.log.scrollTop = added ? first.offsetTop - this.log.offsetTop : scroll;
      if (added && at >= 0) this.added = first;
      grew ||= added;
    }
    // Offers that follow the board while stepping through moves must not scroll the page.
    this.paintOffers(state, model);
    this.paintSetUp(!model && state.messages.some((m) => !!m.builtIn && m.role === 'user'), !!view?.canSetUp);
    const status = state.busy
      ? escapeHtml(this.statusText(state))
      : state.error
        ? `<span class="is-wrong">${escapeHtml(coachErrorText(state.error))}</span>`
        : '';
    // Reasoning updates arrive several times a second: announce the status only when it changes.
    if (status !== this.lastStatus) {
      this.lastStatus = status;
      this.status.innerHTML = status;
      this.failed = !!state.error && !state.busy;
    }
    this.status.classList.toggle('is-error', !!state.error && !state.busy);
    // A failed question comes back to the box once, so it can be sent again.
    if (state.draft && state.draft !== this.lastDraftRestore && !this.input.value) {
      this.input.value = state.draft;
    }
    this.lastDraftRestore = state.draft;
    if (grew && open && state.messages.length) this.reveal();
    const submit = this.root.querySelector<HTMLButtonElement>('.cc-form [type="submit"]');
    if (submit) submit.disabled = state.busy;
    if (!inline) this.settle();
  }
}
