import type { AppSource } from '../data/appTypes';
import { t as tr } from '../i18n';
import { escapeHtml as esc, icons } from './icons';

export interface DiagnosticsState {
  busy: boolean;
  /** Exactly what "Copy this text" copies; null until the reader asks for it. */
  text: string | null;
  msg: { ok: boolean; text: string } | null;
}

type DiagnosticsSource = Pick<AppSource, 'diagnosticsText' | 'openLogFolder'>;

/** Settings → Diagnostics: the log folder, and a text for a bug report that is shown before it is copied. */
export class DiagnosticsPanel {
  state: DiagnosticsState = { busy: false, text: null, msg: null };

  constructor(
    private readonly source: DiagnosticsSource,
    /** Draws the section again. `focus` is a selector to move the keyboard to. */
    private readonly changed: (focus?: string) => void,
    private readonly copyText: (text: string) => Promise<void> = (text) => navigator.clipboard.writeText(text),
  ) {}

  html(): string {
    return diagnosticsSection(this.state, Boolean(this.source.diagnosticsText && this.source.openLogFolder));
  }

  /** Runs a button of this section. */
  async run(action: string | undefined): Promise<void> {
    if (this.state.busy) return;
    if (action === 'folder') await this.openFolder();
    else if (action === 'show') await this.show();
    else if (action === 'copy') await this.copy();
    else if (action === 'hide') this.set({ text: null, msg: null }, '[data-diag="show"]');
  }

  private set(next: Partial<DiagnosticsState>, focus?: string): void {
    this.state = { ...this.state, ...next };
    this.changed(focus);
  }

  private async openFolder(): Promise<void> {
    try {
      await this.source.openLogFolder?.();
      this.set({ msg: null });
    } catch (e) {
      this.set({ msg: { ok: false, text: tr('diagnostics.folderFailed', { error: message(e) }) } });
    }
  }

  private async show(): Promise<void> {
    this.set({ busy: true, msg: null });
    try {
      const text = (await this.source.diagnosticsText?.()) ?? '';
      this.set({ busy: false, text }, '[data-diag="copy"]');
    } catch (e) {
      this.set({ busy: false, msg: { ok: false, text: tr('diagnostics.failed', { error: message(e) }) } }, '[data-diag="show"]');
    }
  }

  private async copy(): Promise<void> {
    if (this.state.text === null) return;
    try {
      await this.copyText(this.state.text);
      this.set({ msg: { ok: true, text: tr('diagnostics.copied') } }, '[data-diag="copy"]');
    } catch {
      this.set({ msg: { ok: false, text: tr('diagnostics.copyFailed') } }, '[data-diag="copy"]');
    }
  }
}

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function diagnosticsSection(state: DiagnosticsState, available: boolean): string {
  const head = `<h3>${esc(tr('diagnostics.title'))}</h3><p class="set-hint pad">${esc(tr('diagnostics.intro'))}</p>`;
  if (!available) return `<section>${head}<p class="set-hint pad">${esc(tr('diagnostics.desktopOnly'))}</p></section>`;
  const button = (action: string, icon: string, label: string) =>
    `<button class="chip-btn" type="button" data-action="diagnostics" data-diag="${action}"${state.busy ? ' disabled' : ''}>${icon}<span>${esc(label)}</span></button>`;
  const shown = state.text === null
    ? ''
    : `<div class="upd-fail"><p class="set-msg">${icons.info(15)}<span>${esc(tr('diagnostics.review'))}</span></p>
    <pre class="upd-log" tabindex="0" role="region" aria-label="${esc(tr('diagnostics.textLabel'))}">${esc(state.text)}</pre></div>
    <div class="btn-row">${button('copy', icons.check(14), tr('diagnostics.copyText'))}${button('hide', '', tr('diagnostics.hide'))}</div>`;
  const msg = state.msg
    ? `<p class="set-msg ${state.msg.ok ? 'is-ok' : 'is-warn'}" role="${state.msg.ok ? 'status' : 'alert'}">${state.msg.ok ? icons.check(15) : icons.warn(15)}<span>${esc(state.msg.text)}</span></p>`
    : '';
  return `<section>${head}
    <div class="btn-row">${button('folder', '', tr('diagnostics.openFolder'))}${button('show', state.busy ? '<i class="an-spin"></i>' : '', tr('diagnostics.copy'))}</div>
    ${shown}
    ${msg}
  </section>`;
}
