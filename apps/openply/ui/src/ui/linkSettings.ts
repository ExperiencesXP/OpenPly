import type { LinkBrowserId, LinkBrowserStatus, LinkCheckReport, LinkHostReport } from '../data/appTypes';
import { t } from '../i18n';
import { checkFacts, joinLabels, linkBadge, visibleLinkBrowsers } from '../logic/linkBrowsers';
import { escapeHtml, icons } from './icons';

export type LinkJob = 'install' | 'uninstall' | 'check';

/** Settings → Ply Link: what the section renders from. */
export interface LinkSectionState {
  report: LinkHostReport | null;
  /** The browser whose install, removal or connection check is running. */
  busy: { browser: LinkBrowserId; kind: LinkJob } | null;
  /** The last failure, already prefixed with the browser's name. */
  error: string | null;
  /** The last connection check of each browser, until its registration changes. */
  checks: Partial<Record<LinkBrowserId, LinkCheckReport>>;
  /** A second Chromium extension to allow, as typed (or prefilled from an existing manifest). */
  extensionId: string;
  /** Why the typed id was not used. */
  idError: string | null;
}

export function emptyLinkState(): LinkSectionState {
  return { report: null, busy: null, error: null, checks: {}, extensionId: '', idError: null };
}

function summary(report: LinkHostReport): string {
  const installed = report.browsers.filter((b) => b.installed).map((b) => b.label);
  return installed.length
    ? `<p class="set-msg is-ok" role="status">${icons.check(15)}<span>${escapeHtml(t('link.installedIn', { browsers: joinLabels(installed) }))}</span></p>`
    : `<p class="set-msg" role="status">${icons.info(15)}<span>${t('link.installedNowhere')}</span></p>`;
}

function detail(b: LinkBrowserStatus): string {
  if (b.problem) {
    const { cause, fix } = checkFacts(b.problem);
    return `<span class="lb-detail is-warn">${escapeHtml(cause)} ${escapeHtml(fix)}</span>`;
  }
  if (b.installed) {
    const fact = (name: string, value: string) => `<div class="kv"><dt>${name}</dt><dd><code>${escapeHtml(value)}</code></dd></div>`;
    const rows = [fact(t('link.manifest'), b.manifest_path)];
    if (b.registry_key) rows.push(fact(t('link.registryKey'), b.registry_key));
    if (b.extension_id) rows.push(fact(t('link.extensionId'), b.extension_id));
    return `<dl class="kvs link-facts">${rows.join('')}</dl>`;
  }
  return b.detected ? '' : `<span class="lb-detail">${t('link.notDetectedHint')}</span>`;
}

function checkResult(check: LinkCheckReport | undefined): string {
  if (!check) return '';
  if (check.ok) return `<p class="set-msg is-ok" role="status">${icons.check(15)}<span>${t('link.checkOk')}</span></p>`;
  const { cause, fix } = checkFacts(check.code);
  const system = check.detail ? ` (${check.detail})` : '';
  return `<p class="set-msg is-warn" role="status">${icons.warn(15)}<span>${escapeHtml(`${cause}${system} ${fix}`)}</span></p>`;
}

function row(b: LinkBrowserStatus, state: LinkSectionState): string {
  const badge = linkBadge(b);
  const mine = state.busy?.browser === b.browser ? state.busy.kind : null;
  const button = (action: string, label: string, icon: string, primary = false) =>
    `<button class="chip-btn" type="button" data-action="${action}" data-browser="${b.browser}" aria-label="${escapeHtml(t('link.actionFor', { action: label, browser: b.label }))}" ${primary ? 'data-primary' : ''} ${state.busy ? 'disabled' : ''}>${icon}<span>${label}</span></button>`;
  const busyText = { install: 'link.installing', uninstall: 'link.removing', check: 'link.checking' } as const;
  const control = mine
    ? `<span class="lb-busy" role="status"><i class="an-spin"></i>${t(busyText[mine])}</span>`
    : [
        b.installed
          ? button('checkLinkBrowser', t('link.check'), icons.plug(14))
          : button('installLinkBrowser', t(b.problem ? 'link.repair' : 'link.install'), icons.plug(14), true),
        b.installed || b.problem ? button('uninstallLinkBrowser', t('link.remove'), icons.trash(14)) : '',
      ].join('');
  const more = detail(b) + checkResult(state.checks[b.browser]);
  return `<li class="lb-row is-${badge.tone}" data-browser="${b.browser}">
    <div class="lb-head"><span class="lb-name">${escapeHtml(b.label)}</span><span class="lb-badge is-${badge.tone}">${t(badge.label)}</span></div>
    <div class="lb-control">${control}</div>
    ${more ? `<div class="lb-more">${more}</div>` : ''}
  </li>`;
}

function extensionIdField(state: LinkSectionState): string {
  const err = state.idError ? `<p class="set-msg is-warn" id="linkExtIdErr" role="alert">${icons.warn(15)}<span>${escapeHtml(state.idError)}</span></p>` : '';
  return `<div class="set-row is-stack lb-ext">
      <label class="set-text" for="linkExtId"><span class="set-label">${t('link.otherExtension')}</span><span class="set-hint" id="linkExtIdHint">${t('link.otherExtensionHint')}</span></label>
      <span class="field"><input id="linkExtId" type="text" value="${escapeHtml(state.extensionId)}" placeholder="${t('link.idPlaceholder')}" maxlength="64" spellcheck="false" autocomplete="off" autocapitalize="off" aria-describedby="linkExtIdHint${state.idError ? ' linkExtIdErr' : ''}" ${state.idError ? 'aria-invalid="true"' : ''} /></span>
      ${err}
    </div>`;
}

/** The whole Ply Link section. */
export function linkSection(state: LinkSectionState): string {
  const report = state.report;
  const browsers = report ? visibleLinkBrowsers(report) : [];
  const err = state.error ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${escapeHtml(state.error)}</span></p>` : '';
  const list = browsers.length ? `<ul class="lb-list" aria-label="${t('link.browsers')}">${browsers.map((b) => row(b, state)).join('')}</ul>` : '';
  return `<section>
      <h3>Ply Link</h3>
      <p class="set-hint pad">${t('link.intro')}</p>
      <p class="set-hint pad">${t('link.getExtension')}</p>
      ${report ? summary(report) : ''}${err}
      ${list}
      ${browsers.some((b) => b.format === 'chromium') ? extensionIdField(state) : ''}
    </section>`;
}
