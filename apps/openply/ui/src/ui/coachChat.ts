import type { CoachSkill, ReplySegment } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';
import { coachAiConfigured, coachAiModelChoices, coachAiProviderLabel, resolveCoachModel, type CoachChatMessage, type CoachChatState } from '../logic/coachChat';
import { t as tr } from '../i18n';
import { readCoachModel, writeCoachModel } from '../data/coachPrefs';
import { escapeHtml, icons } from './icons';

/**
 * The collapsible "Ask Coach" drawer, shared by Review, the Analysis board and Insights. Hidden unless Coach AI is
 * configured in Settings (then it shows a link there instead of a chat box only when the shell
 * cannot chat at all). The question box is never re-rendered, so typing survives every update.
 */
export interface CoachChatCallbacks {
  toggle(open: boolean): void;
  /** `model` is the box's pick from the default and pinned models. */
  ask(question: string, model: string): void;
  clear(): void;
  /** A verified move chip: replay `line` (UCI) from `fen` on the board. Absent in Insights. */
  playLine?(fen: string, line: string[], label: string): void;
}

const CHECK_TITLE: Record<string, string> = {
  engine: 'Engine-verified: click to replay the engine line on the board',
  legal: 'Legal in this position, but not an engine line',
  illegal: 'Not a legal move in this position: the model got this wrong',
  unverifiable: 'No board to check this move against',
};

/** One reply segment as HTML. Only engine-verified moves become clickable chips. */
export function segmentHtml(seg: ReplySegment, index: number, msgIndex: number, chips: boolean): string {
  if (seg.kind === 'text') return escapeHtml(seg.text).replace(/\n/g, '<br>');
  const label = escapeHtml(seg.san ?? seg.text);
  const title = escapeHtml(CHECK_TITLE[seg.check] ?? '');
  if (seg.check === 'engine' && chips && seg.fen && seg.line.length) {
    const preview = escapeHtml(seg.line_san.join(' '));
    return `<button class="cc-chip is-engine" type="button" data-cc-play="${msgIndex}:${index}" title="${title}: ${preview}">${label}</button>`;
  }
  if (seg.check === 'illegal') {
    return `<span class="cc-move is-illegal" title="${title}"><s>${escapeHtml(seg.text)}</s><span class="sr-only"> (not a legal move)</span></span>`;
  }
  return `<span class="cc-move is-${seg.check}" title="${title}">${label}</span>`;
}

export function messageHtml(m: CoachChatMessage, msgIndex: number, chips: boolean): string {
  if (m.role === 'user') return `<li class="cc-msg is-user"><p>${escapeHtml(m.text)}</p></li>`;
  const body = (m.segments ?? [{ kind: 'text', text: m.text }]).map((seg, i) => segmentHtml(seg, i, msgIndex, chips)).join('');
  const warn = m.illegal && m.illegal.length
    ? `<p class="cc-warn" role="note">${icons.warn(12)} ${m.illegal.length === 1 ? 'One move' : `${m.illegal.length} moves`} in this answer ${m.illegal.length === 1 ? 'is' : 'are'} not legal here and ${m.illegal.length === 1 ? 'is' : 'are'} struck out.</p>`
    : '';
  return `<li class="cc-msg is-coach"><p>${body}</p>${warn}</li>`;
}

export function skillsHtml(skills: CoachSkill[]): string {
  return skills.map((skill) => `<li>${escapeHtml(tr(`coachChat.skill.${skill}`))}</li>`).join('');
}

export function settingsLinkHtml(): string {
  return '<a class="cc-settings-link" href="#/settings?section=coachai">Settings → Coach AI</a>';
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
  private lastStatus = '';
  private lastProgress = '';
  private lastDraftRestore = '';
  private messages: CoachChatMessage[] = [];
  private modelSelect: HTMLSelectElement;
  private lastModels = '';
  private model = '';

  constructor(
    private readonly host: HTMLElement,
    private readonly callbacks: CoachChatCallbacks,
    private readonly opts: { scope: 'position' | 'archive'; placeholder: string; /** Remembers this box's model pick. */ box: string },
  ) {
    host.innerHTML = `
      <section class="coach-chat" aria-label="Ask Coach" hidden>
        <header class="cc-head">
          <button class="cc-toggle" type="button" aria-expanded="false" aria-controls="ccBody-${opts.box}">${icons.bulb(14)}<span>Ask Coach</span><span class="cc-provider"></span>${icons.chevronDown(14)}</button>
          <label class="sr-only" for="ccModel-${opts.box}">Model for this chat</label>
          <select id="ccModel-${opts.box}" class="cc-model" title="Model for this chat (pin more in Settings → Coach AI)" hidden></select>
          <button class="icon-btn cc-expand" type="button" aria-pressed="false"></button>
        </header>
        <div class="cc-body" id="ccBody-${opts.box}" hidden>
          <p class="cc-privacy">${opts.scope === 'archive' ? 'Your AI model answers from the selected archive report.' : 'Your AI model explains the position using chess theory and OpenPly’s analysis. Plans are suggestions. Click engine moves to replay them. Illegal moves are struck out.'} ${settingsLinkHtml()}</p>
          <ol class="cc-log" aria-live="polite"></ol>
          <div class="cc-progress" hidden>
            <ul class="cc-skills"></ul>
            <div class="cc-thinking" role="group"><p></p></div>
          </div>
          <p class="cc-status" role="status"></p>
          <form class="cc-form">
            <label class="sr-only" for="ccInput-${opts.scope}">Question for the coach</label>
            <textarea id="ccInput-${opts.scope}" class="cc-input" rows="2" maxlength="2000" placeholder="${escapeHtml(opts.placeholder)}"></textarea>
            <div class="cc-actions">
              <button class="chip-btn" type="button" data-cc-clear>Clear</button>
              <button class="chip-btn" type="submit" data-primary>Ask</button>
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
      const chip = (e.target as HTMLElement).closest<HTMLElement>('[data-cc-play]');
      if (!chip || !callbacks.playLine) return;
      const [mi, si] = (chip.dataset['ccPlay'] ?? '').split(':').map(Number);
      const seg = this.messages[mi ?? -1]?.segments?.[si ?? -1];
      if (seg?.kind === 'move' && seg.fen && seg.line.length) {
        callbacks.playLine(seg.fen, seg.line, `Coach: ${seg.line_san[0] ?? seg.text}`);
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
      : this.settings.coach_ai_provider === 'ollama' ? 'Local' : '';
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
      case 'reading': return tr(this.opts.scope === 'archive' ? 'coachChat.readingArchive' : 'coachChat.readingPosition');
      case 'thinking': return tr('coachChat.thinking');
      case 'writing': return tr('coachChat.writing');
    }
  }

  /** The default and pinned models; the select shows only when there is a choice. */
  private paintModels(settings: ReviewSettings): void {
    const choices = coachAiModelChoices(settings);
    this.model = resolveCoachModel(settings, this.model || readCoachModel(this.opts.box));
    const key = JSON.stringify([choices, this.model]);
    if (key !== this.lastModels) {
      this.lastModels = key;
      this.modelSelect.innerHTML = choices
        .map((m, i) => `<option value="${escapeHtml(m)}"${m === this.model ? ' selected' : ''}>${escapeHtml(m)}${i === 0 ? ' (default)' : ''}</option>`)
        .join('');
      this.modelSelect.hidden = choices.length < 2;
    }
  }

  /** Show or hide the drawer and refresh the conversation. */
  update(state: CoachChatState, settings: ReviewSettings, available: boolean): void {
    const visible = available && coachAiConfigured(settings);
    this.root.hidden = !visible;
    if (!visible) return;
    this.toggleBtn.setAttribute('aria-expanded', String(state.open));
    this.body.hidden = !state.open;
    this.paintExpanded(state.open);
    let grew = this.paintProgress(state);
    this.settings = settings;
    this.paintModels(settings);
    this.paintProvider();
    this.messages = state.messages;
    const chips = this.opts.scope === 'position' && !!this.callbacks.playLine;
    const html = state.messages.map((m, i) => messageHtml(m, i, chips)).join('');
    if (html !== this.lastLog) {
      this.lastLog = html;
      this.log.innerHTML = html;
      // Focusable, so a long answer scrolls with the keyboard too.
      if (html) this.log.tabIndex = 0;
      else this.log.removeAttribute('tabindex');
      this.log.setAttribute('aria-label', tr('coachChat.conversation'));
      grew = true;
      // Show a long answer from its first line, not its last.
      const last = this.log.lastElementChild as HTMLElement | null;
      if (last) this.log.scrollTop = last.offsetTop - this.log.offsetTop;
    }
    const status = state.busy
      ? escapeHtml(this.statusText(state))
      : state.error
        ? `<span class="is-wrong">${escapeHtml(state.error)}</span>`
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
