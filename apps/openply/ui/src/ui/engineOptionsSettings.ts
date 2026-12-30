import type { EngineStatus, SyzygyFolderStatus, UciOptionSpec } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';
import { t as tr, type MessageKey } from '../i18n';
import { pastedEnginePath } from '../logic/engine';
import { escapeHtml as esc, icons } from './icons';

const DESC_KEYS: Readonly<Record<string, MessageKey>> = {
  SyzygyProbeDepth: 'engineOptions.desc.SyzygyProbeDepth',
  SyzygyProbeLimit: 'engineOptions.desc.SyzygyProbeLimit',
  Syzygy50MoveRule: 'engineOptions.desc.Syzygy50MoveRule',
  Contempt: 'engineOptions.desc.Contempt',
  'Analysis Contempt': 'engineOptions.desc.Analysis Contempt',
  'Move Overhead': 'engineOptions.desc.Move Overhead',
  'Slow Mover': 'engineOptions.desc.Slow Mover',
};

function optionId(name: string): string {
  return `uciOpt-${name.toLowerCase().replace(/[^a-z0-9]+/g, '-')}`;
}

function isAbsoluteFolderPath(path: string): boolean {
  return /^([A-Za-z]:[\\/]|\\\\|\/)/.test(path);
}

export function validateSyzygyFolderInput(raw: string): { ok: true; path: string | null } | { ok: false; message: string } {
  const path = pastedEnginePath(raw);
  if (!path) return { ok: true, path: null };
  if (!isAbsoluteFolderPath(path)) return { ok: false, message: tr('engineOptions.syzygyRelative') };
  return { ok: true, path };
}

/**
 * Validate extra UCI option form inputs against the limits the active engine reported.
 * Values equal to the engine's default are omitted so the stored map stays minimal.
 */
export function validateEngineUciForm(
  specs: readonly UciOptionSpec[],
  read: (name: string) => string | boolean | null,
): { ok: true; options: Record<string, string> } | { ok: false; message: string } {
  const options: Record<string, string> = {};
  for (const spec of specs) {
    const raw = read(spec.name);
    if (spec.kind === 'spin') {
      const text = typeof raw === 'string' ? raw.trim() : '';
      if (!/^-?\d+$/.test(text)) {
        return { ok: false, message: tr('engineOptions.invalidSpin', { name: spec.name, min: spec.min, max: spec.max }) };
      }
      const value = Number(text);
      if (!Number.isSafeInteger(value) || value < spec.min || value > spec.max) {
        return { ok: false, message: tr('engineOptions.invalidSpin', { name: spec.name, min: spec.min, max: spec.max }) };
      }
      if (value !== spec.default) options[spec.name] = String(value);
    } else if (spec.kind === 'check') {
      const checked = raw === true || raw === 'true';
      if (checked !== spec.default) options[spec.name] = checked ? 'true' : 'false';
    } else {
      const text = typeof raw === 'string' ? raw.trim() : '';
      const matched = spec.vars.find((choice) => choice.toLowerCase() === text.toLowerCase());
      if (!matched) {
        return { ok: false, message: tr('engineOptions.invalidCombo', { name: spec.name }) };
      }
      if (matched !== spec.default) options[spec.name] = matched;
    }
  }
  return { ok: true, options };
}

function syzygyStatusHtml(status: SyzygyFolderStatus | undefined, supported: boolean | undefined, hasEngine: boolean, configured: string): string {
  const notes: string[] = [];
  if (hasEngine && supported === false) {
    notes.push(`<p class="set-msg" role="status">${icons.info(15)}<span>${esc(tr('engineOptions.syzygyUnsupported'))}</span></p>`);
  }
  if (!configured) return notes.join('');
  if (status?.state === 'ready') {
    notes.push(`<p class="set-msg is-ok" role="status">${icons.check(15)}<span>${esc(tr('engineOptions.syzygyStatusReady', { wdl: status.wdl_files, dtz: status.dtz_files }))}</span></p>`);
  } else if (status?.state === 'empty') {
    notes.push(`<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(tr('engineOptions.syzygyStatusEmpty'))}</span></p>`);
  } else if (status?.state === 'missing') {
    notes.push(`<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${esc(tr('engineOptions.syzygyStatusMissing'))}</span></p>`);
  }
  return notes.join('');
}

function optionControlHtml(spec: UciOptionSpec, stored: Record<string, string>): string {
  const id = optionId(spec.name);
  const descKey = DESC_KEYS[spec.name];
  const desc = descKey ? tr(descKey) : '';
  const current = stored[spec.name];
  if (spec.kind === 'spin') {
    const val = current ?? String(spec.default);
    const meta = tr('engineOptions.defaultSpin', { default: spec.default, min: spec.min, max: spec.max });
    return `<div class="set-row">
      <div class="set-text"><label class="set-label" for="${id}">${esc(spec.name)}</label>${desc ? `<span class="set-hint">${esc(desc)}</span>` : ''}<span class="set-hint" id="${id}-hint">${esc(meta)}</span></div>
      <label class="field num"><span class="sr-only">${esc(spec.name)}</span><input id="${id}" name="${esc(spec.name)}" type="number" inputmode="numeric" min="${spec.min}" max="${spec.max}" step="1" value="${esc(val)}" aria-describedby="${id}-hint" /></label>
    </div>`;
  }
  if (spec.kind === 'check') {
    const checked = current != null ? current.toLowerCase() === 'true' : spec.default;
    const meta = tr('engineOptions.defaultBool', { default: tr(spec.default ? 'engineOptions.boolOn' : 'engineOptions.boolOff') });
    return `<div class="set-row">
      <div class="set-text"><label class="set-label" for="${id}">${esc(spec.name)}</label>${desc ? `<span class="set-hint">${esc(desc)}</span>` : ''}<span class="set-hint" id="${id}-hint">${esc(meta)}</span></div>
      <label class="sel"><select id="${id}" name="${esc(spec.name)}" aria-describedby="${id}-hint"><option value="true"${checked ? ' selected' : ''}>${esc(tr('engineOptions.boolOn'))}</option><option value="false"${!checked ? ' selected' : ''}>${esc(tr('engineOptions.boolOff'))}</option></select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
    </div>`;
  }
  const selected = current ?? spec.default;
  const meta = tr('engineOptions.defaultCombo', { default: spec.default });
  return `<div class="set-row">
    <div class="set-text"><label class="set-label" for="${id}">${esc(spec.name)}</label>${desc ? `<span class="set-hint">${esc(desc)}</span>` : ''}<span class="set-hint" id="${id}-hint">${esc(meta)}</span></div>
    <label class="sel"><select id="${id}" name="${esc(spec.name)}" aria-describedby="${id}-hint">${spec.vars.map((choice) => `<option value="${esc(choice)}"${choice === selected ? ' selected' : ''}>${esc(choice)}</option>`).join('')}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
  </div>`;
}

/**
 * Tucked-away local Syzygy folder and safe allow-listed extra UCI options under Settings → Engine.
 */
export function engineAdvancedSection(
  settings: Pick<ReviewSettings, 'engine_syzygy_path' | 'engine_uci_options'>,
  engine: EngineStatus | null,
  open: boolean,
  canBrowseSyzygy: boolean,
): string {
  const syzygyPath = settings.engine_syzygy_path?.trim() ?? '';
  const storedOpts = settings.engine_uci_options ?? {};
  const specs = engine?.uci_options ?? [];
  const hasCustomOpts = Object.keys(storedOpts).length > 0;
  const hasAnyCustom = Boolean(syzygyPath) || hasCustomOpts;
  const hasEngine = Boolean(engine?.path);

  const extraHtml = specs.length > 0
    ? `<form class="set-form" data-form="engineUciOptions" autocomplete="off">
        ${specs.map((spec) => optionControlHtml(spec, storedOpts)).join('')}
        <div class="inline-form">
          <button class="chip-btn" type="submit" data-primary>${esc(tr('engineOptions.save'))}</button>
          <button class="chip-btn" type="button" data-action="resetEngineUciOptions" ${hasCustomOpts ? '' : 'disabled'}>${esc(tr('engineOptions.reset'))}</button>
        </div>
      </form>`
    : `<p class="set-hint">${esc(tr('engineOptions.extraNone'))}</p>`;

  return `<details class="upd-adv" data-engine-advanced-details ${open ? 'open' : ''}>
    <summary><span>${esc(tr('engineOptions.summary'))}</span>${hasAnyCustom ? ` <span class="set-badge">${esc(tr('engineOptions.customBadge'))}</span>` : ''}</summary>
    <div class="set-row is-stack">
      <div class="set-text">
        <span class="set-label">${esc(tr('engineOptions.syzygyLabel'))}</span>
        <span class="set-hint">${esc(tr('engineOptions.syzygyHelp'))}</span>
      </div>
      <form class="inline-form" data-form="syzygyPath" autocomplete="off">
        <label class="field"><span class="sr-only">${esc(tr('engineOptions.syzygyInputLabel'))}</span><input name="syzygy_path" type="text" value="${esc(syzygyPath)}" placeholder="${esc(tr('engineOptions.syzygyPlaceholder'))}" spellcheck="false" autocomplete="off" aria-label="${esc(tr('engineOptions.syzygyInputLabel'))}" /></label>
        ${canBrowseSyzygy ? `<button class="chip-btn" type="button" data-action="pickSyzygyFolder">${esc(tr('engineInstall.browse'))}</button>` : ''}
        <button class="chip-btn" type="submit" data-primary>${esc(tr('updateSettings.useThisFolder'))}</button>
        <button class="chip-btn" type="button" data-action="clearSyzygyPath" ${syzygyPath ? '' : 'disabled'}>${esc(tr('settings.clear'))}</button>
      </form>
      ${syzygyStatusHtml(engine?.syzygy_status, engine?.syzygy_supported, hasEngine, syzygyPath)}
    </div>
    <div class="set-row is-stack">
      <div class="set-text">
        <span class="set-label">${esc(tr('engineOptions.extraLabel'))}</span>
        <span class="set-hint">${esc(tr('engineOptions.extraHelp'))}</span>
      </div>
      ${extraHtml}
    </div>
  </details>`;
}
