import type { LinkBrowserId, LinkBrowserStatus, LinkHostReport } from '../data/appTypes';
import { joinLabels, linkBadge, visibleLinkBrowsers } from '../logic/linkBrowsers';
import { escapeHtml, icons } from './icons';

/** Settings → Ply Link: what the section renders from. */
export interface LinkSectionState {
  report: LinkHostReport | null;
  /** The browser whose install or uninstall is running. */
  busy: { browser: LinkBrowserId; kind: 'install' | 'uninstall' } | null;
  /** The last install/uninstall failure, already prefixed with the browser's name. */
  error: string | null;
  /** The Chromium extension id as typed (or prefilled from an installed manifest). */
  extensionId: string;
  /** Why the typed id was not used. */
  idError: string | null;
}

export function emptyLinkState(): LinkSectionState {
  return { report: null, busy: null, error: null, extensionId: '', idError: null };
}

function summary(report: LinkHostReport | null): string {
  if (!report) {
    return `<p class="set-msg" role="status">${icons.info(15)}<span>Work in progress. Browser extension integration is not available yet, and nothing is installed or changed on your system.</span></p>`;
  }
  const connected = report.browsers.filter((b) => b.installed).map((b) => b.label);
  if (connected.length) {
    return `<p class="set-msg" role="status">${icons.info(15)}<span>Work in progress. Existing registration found for <code>${escapeHtml(report.host)}</code> in ${escapeHtml(joinLabels(connected))}; controls are disabled while Ply Link is under development.</span></p>`;
  }
  return `<p class="set-msg" role="status">${icons.info(15)}<span>Work in progress. The host <code>${escapeHtml(report.host)}</code> is not registered in any browser, and installation is currently disabled.</span></p>`;
}

function detail(b: LinkBrowserStatus): string {
  if (b.problem) {
    return `<span class="lb-detail is-warn">${escapeHtml(b.problem)}. Repair and removal are disabled while Ply Link is under development.</span>`;
  }
  if (b.installed) {
    const rows = [`<div class="kv"><dt>Manifest</dt><dd><code>${escapeHtml(b.manifest_path)}</code></dd></div>`];
    if (b.registry_key) rows.push(`<div class="kv"><dt>Registry key</dt><dd><code>${escapeHtml(b.registry_key)}</code></dd></div>`);
    if (b.extension_id) rows.push(`<div class="kv"><dt>Extension ID</dt><dd><code>${escapeHtml(b.extension_id)}</code></dd></div>`);
    return `<dl class="kvs link-facts">${rows.join('')}</dl>`;
  }
  if (!b.detected) return `<span class="lb-detail">Not found for this user.</span>`;
  return '';
}

function row(b: LinkBrowserStatus, state: LinkSectionState): string {
  const badge = linkBadge(b);
  const mine = state.busy?.browser === b.browser ? state.busy.kind : null;
  const action = b.installed ? 'Uninstall' : b.problem ? 'Repair' : 'Install';
  const control = mine
    ? `<span class="lb-busy" role="status"><i class="an-spin"></i>${mine === 'install' ? 'Installing' : 'Removing'}</span>`
    : `<button class="chip-btn" type="button" aria-label="${action} Ply Link for ${escapeHtml(b.label)} (work in progress)" disabled>${b.installed ? icons.trash(14) : icons.plug(14)}<span>${action}</span></button>`;
  return `<li class="lb-row is-wip" data-browser="${b.browser}">
    <div class="lb-main"><div class="lb-head"><span class="lb-name">${escapeHtml(b.label)}</span><span class="lb-badge is-muted">${badge.label}</span></div>${detail(b)}</div>
    <div class="lb-control">${control}</div>
  </li>`;
}

function extensionIdField(state: LinkSectionState, report: LinkHostReport): string {
  const pinned = report.pinned_chromium_extension_id;
  const hint = pinned
    ? `Configured extension ID <code>${escapeHtml(pinned)}</code>. Editing is disabled while Ply Link is in development.`
    : 'Browser extension setup for Chromium browsers is not available yet.';
  const err = state.idError ? `<p class="set-msg is-warn" id="linkExtIdErr" role="alert">${icons.warn(15)}<span>${escapeHtml(state.idError)}</span></p>` : '';
  return `<div class="set-row is-stack lb-ext">
      <label class="set-text" for="linkExtId"><span class="set-label">Browser extension ID for Chrome, Edge and Brave</span><span class="set-hint" id="linkExtIdHint">${hint}</span></label>
      <span class="field"><input id="linkExtId" type="text" value="${escapeHtml(state.extensionId)}" placeholder="${pinned ? escapeHtml(pinned) : '32 letters from a to p'}" maxlength="64" spellcheck="false" autocomplete="off" autocapitalize="off" aria-describedby="linkExtIdHint${state.idError ? ' linkExtIdErr' : ''}" ${state.idError ? 'aria-invalid="true"' : ''} disabled /></span>
      ${err}
    </div>`;
}

/** The whole Ply Link section (currently WIP and greyed out). */
export function linkSection(state: LinkSectionState): string {
  const report = state.report;
  const browsers = report ? visibleLinkBrowsers(report) : [];
  const err = state.error ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${escapeHtml(state.error)}</span></p>` : '';
  const list = browsers.length ? `<ul class="lb-list" aria-label="Browsers">${browsers.map((b) => row(b, state)).join('')}</ul>` : '';
  const chromium = report && browsers.some((b) => b.format === 'chromium') ? extensionIdField(state, report) : '';
  return `<section class="link-wip" aria-disabled="true">
      <div class="lb-head"><h3>Ply Link</h3><span class="lb-badge is-wip">WIP</span></div>
      <p class="set-hint pad">Ply Link is a work-in-progress native-messaging host for future browser extension integration. This section is currently disabled while development continues.</p>
      ${summary(report)}${err}
      ${chromium}
      ${list}
    </section>`;
}
