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
    return `<p class="set-msg" role="status">${icons.info(15)}<span>OpenPly does not change anything on its own. Install Ply Link for each browser where you use OpenSkak.</span></p>`;
  }
  const connected = report.browsers.filter((b) => b.installed).map((b) => b.label);
  if (connected.length) {
    return `<p class="set-msg is-ok" role="status">${icons.check(15)}<span>Registered as <code>${escapeHtml(report.host)}</code> in ${escapeHtml(joinLabels(connected))}. OpenSkak there can now talk to OpenPly.</span></p>`;
  }
  return `<p class="set-msg" role="status">${icons.info(15)}<span>The host <code>${escapeHtml(report.host)}</code> is not registered in any browser. OpenSkak cannot reach OpenPly until you install it for a browser below.</span></p>`;
}

function detail(b: LinkBrowserStatus): string {
  if (b.problem) {
    return `<span class="lb-detail is-warn">${escapeHtml(b.problem)}. Repair rewrites it, or you can <button class="link" data-action="uninstallLinkBrowser" data-browser="${b.browser}">remove it</button>.</span>`;
  }
  if (b.installed) {
    const rows = [`<div class="kv"><dt>Manifest</dt><dd><code>${escapeHtml(b.manifest_path)}</code></dd></div>`];
    if (b.registry_key) rows.push(`<div class="kv"><dt>Registry key</dt><dd><code>${escapeHtml(b.registry_key)}</code></dd></div>`);
    if (b.extension_id) rows.push(`<div class="kv"><dt>Extension ID</dt><dd><code>${escapeHtml(b.extension_id)}</code></dd></div>`);
    return `<dl class="kvs link-facts">${rows.join('')}</dl>`;
  }
  if (!b.detected) return `<span class="lb-detail">Not found for this user. You can still install it, for example for a portable install.</span>`;
  return '';
}

function row(b: LinkBrowserStatus, state: LinkSectionState): string {
  const badge = linkBadge(b);
  const mine = state.busy?.browser === b.browser ? state.busy.kind : null;
  const action = b.installed ? 'Uninstall' : b.problem ? 'Repair' : 'Install';
  const control = mine
    ? `<span class="lb-busy" role="status"><i class="an-spin"></i>${mine === 'install' ? 'Installing' : 'Removing'}</span>`
    : `<button class="chip-btn" data-action="toggleLinkBrowser" data-browser="${b.browser}" aria-label="${action} Ply Link for ${escapeHtml(b.label)}" ${b.installed ? '' : 'data-primary'} ${state.busy ? 'disabled' : ''}>${b.installed ? icons.trash(14) : icons.plug(14)}<span>${action}</span></button>`;
  return `<li class="lb-row is-${badge.tone}" data-browser="${b.browser}">
    <div class="lb-main"><div class="lb-head"><span class="lb-name">${escapeHtml(b.label)}</span><span class="lb-badge is-${badge.tone}">${badge.label}</span></div>${detail(b)}</div>
    <div class="lb-control">${control}</div>
  </li>`;
}

function extensionIdField(state: LinkSectionState, report: LinkHostReport): string {
  const pinned = report.pinned_chromium_extension_id;
  const hint = pinned
    ? `Uses the published OpenSkak ID <code>${escapeHtml(pinned)}</code>. Enter another only for a development build.`
    : 'OpenSkak has no store build for Chromium browsers yet. Load it unpacked, copy its ID from the extensions page (chrome://extensions, edge://extensions or brave://extensions) and paste it here. Only that one extension may connect.';
  const err = state.idError ? `<p class="set-msg is-warn" id="linkExtIdErr" role="alert">${icons.warn(15)}<span>${escapeHtml(state.idError)}</span></p>` : '';
  return `<div class="set-row is-stack lb-ext">
      <label class="set-text" for="linkExtId"><span class="set-label">OpenSkak extension ID for Chrome, Edge and Brave</span><span class="set-hint" id="linkExtIdHint">${hint}</span></label>
      <span class="field"><input id="linkExtId" type="text" value="${escapeHtml(state.extensionId)}" placeholder="${pinned ? escapeHtml(pinned) : '32 letters from a to p'}" maxlength="64" spellcheck="false" autocomplete="off" autocapitalize="off" aria-describedby="linkExtIdHint${state.idError ? ' linkExtIdErr' : ''}" ${state.idError ? 'aria-invalid="true"' : ''} /></span>
      ${err}
    </div>`;
}

/** The whole Ply Link section. */
export function linkSection(state: LinkSectionState): string {
  const report = state.report;
  const browsers = report ? visibleLinkBrowsers(report) : [];
  const err = state.error ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${escapeHtml(state.error)}</span></p>` : '';
  const list = browsers.length ? `<ul class="lb-list" aria-label="Browsers">${browsers.map((b) => row(b, state)).join('')}</ul>` : '';
  const chromium = report && browsers.some((b) => b.format === 'chromium') ? extensionIdField(state, report) : '';
  return `<section>
      <h3>Ply Link</h3>
      <p class="set-hint pad">Ply Link is the small native-messaging host that lets the OpenSkak browser extension hand games to this app and open reviews here. Each browser you install it for gets one manifest for your user and, on Windows, one registry key. Nothing is installed until you ask.</p>
      ${summary(report)}${err}
      ${chromium}
      ${list}
    </section>`;
}
