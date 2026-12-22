import { bindLabels, label } from '../i18n/labels';
import { t as tr, tn } from '../i18n';
import { PLATFORM_LABEL, type Account, type AccountPlatform } from '../data/appTypes';
import { autoSyncLabel, autoSyncMinutes, autoSyncOptions } from '../logic/autoSync';
import { formatAgo, formatCount, formatPlayed } from '../logic/library';
import { accountKey, type AccountsModel, type AccountsState } from '../state/accounts';
import { escapeHtml, icons } from './icons';

/**
 * Link chess.com / Lichess accounts and sync them. Shared by the Import and Settings screens: both
 * mount one, both read the same `AccountsModel`, so a sync started in one shows in the other.
 * Each account has an auto-sync menu: off, or fetch its new games when the app starts and then
 * every interval (the model runs the schedule).
 */
export class AccountsPanel {
  private platform: AccountPlatform = 'chesscom';
  private confirmRemove: string | null = null;
  private lastHtml = '';
  private tick: number | null = null;
  private form!: HTMLFormElement;
  private input!: HTMLInputElement;
  private list!: HTMLElement;
  private error!: HTMLElement;
  private unsubscribe: (() => void) | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly model: AccountsModel,
    private readonly deps: { goLibrary(): void },
  ) {
    host.classList.add('acct');
    host.innerHTML = `
      <form class="acct-form" novalidate>
        <div class="seg" role="group" ${label('insights.platform', 'aria-label')}>
          <button type="button" data-plat="chesscom" aria-pressed="true">chess.com</button>
          <button type="button" data-plat="lichess" aria-pressed="false">Lichess</button>
        </div>
        <label class="field"><span class="sr-only" ${label('accounts.username')}></span><input name="user" type="text" ${label('accounts.username', 'placeholder')} autocomplete="off" autocapitalize="off" spellcheck="false" maxlength="40" ${label('accounts.username', 'aria-label')} /></label>
        <button class="btn-primary" type="submit">${icons.link(15)}<span ${label('accounts.linkAndSync')}></span></button>
      </form>
      <p class="acct-err" role="alert" hidden></p>
      <ul class="acct-list" ${label('accounts.linkedAccounts', 'aria-label')}></ul>`;
    this.form = host.querySelector('form') as HTMLFormElement;
    this.input = host.querySelector('input[name="user"]') as HTMLInputElement;
    this.list = host.querySelector('.acct-list') as HTMLElement;
    this.error = host.querySelector('.acct-err') as HTMLElement;
    this.bind();
    const unsubscribe = model.subscribe((s) => this.render(s));
    const unbind = bindLabels(host, () => this.render(model.state));
    this.unsubscribe = () => {
      unsubscribe();
      unbind();
    };
    this.render(model.state);
  }

  destroy(): void {
    this.unsubscribe?.();
    if (this.tick != null) window.clearInterval(this.tick);
  }

  /** From a deep link: choose the platform and put the name in the field. Nothing is started. */
  prefill(platform: AccountPlatform | undefined, user: string | undefined): void {
    if (platform) this.setPlatform(platform);
    if (user) this.input.value = user;
    this.input.focus({ preventScroll: true });
  }

  private setPlatform(p: AccountPlatform): void {
    this.platform = p;
    this.host.querySelectorAll<HTMLElement>('[data-plat]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset['plat'] === p)));
  }

  private bind(): void {
    this.host.addEventListener('click', (e) => {
      const el = (e.target as HTMLElement).closest<HTMLElement>('[data-plat],[data-act]');
      if (!el) return;
      if (el.dataset['plat']) {
        this.setPlatform(el.dataset['plat'] as AccountPlatform);
        return;
      }
      const platform = el.dataset['platform'] as string;
      const user = el.dataset['user'] as string;
      const key = accountKey(platform, user);
      switch (el.dataset['act']) {
        case 'owner': {
          const isOwner = this.model.state.accounts.find((a) => accountKey(a.platform, a.username) === key)?.is_owner ?? false;
          void this.model.setOwner(platform as AccountPlatform, user, !isOwner).catch((err) => {
            this.showError(err instanceof Error ? err.message : String(err));
            this.render(this.model.state);
          });
          break;
        }
        case 'sync':
          void this.model.sync(platform as AccountPlatform, user);
          break;
        case 'remove':
          this.confirmRemove = key;
          this.render(this.model.state);
          this.list.querySelector<HTMLElement>('[data-act="confirmRemove"]')?.focus();
          break;
        case 'cancelRemove':
          this.confirmRemove = null;
          this.render(this.model.state);
          break;
        case 'confirmRemove':
          this.confirmRemove = null;
          void this.model.remove(platform, user);
          break;
        case 'library':
          this.deps.goLibrary();
          break;
      }
    });
    this.form.addEventListener('submit', (e) => {
      e.preventDefault();
      const name = this.input.value.trim();
      if (!name) {
        this.showError(tr('accounts.enterTheUsernameYouPlay'));
        this.input.focus();
        return;
      }
      if (!/^[A-Za-z0-9_-]{2,40}$/.test(name)) {
        this.showError(tr('accounts.usernamesUseLettersDigitsDashes'));
        this.input.focus();
        return;
      }
      this.showError('');
      this.input.value = '';
      this.model.link(this.platform, name).catch((err) => this.showError(err instanceof Error ? err.message : String(err)));
    });
    this.input.addEventListener('input', () => this.showError(''));
    this.host.addEventListener('change', (e) => {
      const sel = (e.target as HTMLElement).closest<HTMLSelectElement>('select[data-auto-sync]');
      if (!sel) return;
      const minutes = sel.value === 'off' ? null : Number(sel.value);
      const platform = sel.dataset['platform'] as AccountPlatform;
      const user = sel.dataset['user'] as string;
      sel.disabled = true;
      this.model
        .setAutoSync(platform, user, minutes)
        .then(() => this.showError(''))
        .catch((err) => {
          this.showError(err instanceof Error ? err.message : String(err));
          this.lastHtml = '';
          this.render(this.model.state);
        });
    });
  }

  private showError(msg: string): void {
    this.error.hidden = !msg;
    this.error.textContent = msg;
  }

  private render(s: AccountsState): void {
    const html = this.listHtml(s);
    if (html !== this.lastHtml) {
      this.lastHtml = html;
      this.list.innerHTML = html;
    }
    const busy = s.syncing.length > 0;
    if (busy && this.tick == null) {
      this.tick = window.setInterval(() => {
        this.host.querySelectorAll<HTMLElement>('[data-since]').forEach((el) => {
          el.textContent = `${Math.max(0, Math.round((Date.now() - Number(el.dataset['since'])) / 1000))} s`;
        });
      }, 1000);
    } else if (!busy && this.tick != null) {
      window.clearInterval(this.tick);
      this.tick = null;
    }
  }

  private listHtml(s: AccountsState): string {
    if (!s.loaded) return `<li class="acct-empty muted" role="status">${tr('accounts.loadingAccounts')}</li>`;
    if (s.error) return `<li class="acct-empty is-warn" role="alert">${icons.warn(16)}<span>${escapeHtml(s.error)}</span></li>`;
    if (s.accounts.length === 0) {
      return `<li class="acct-empty muted">${tr('accounts.noAccountLinkedYetLink')}</li>`;
    }
    return s.accounts.map((a) => this.itemHtml(a, s)).join('');
  }

  private itemHtml(a: Account, s: AccountsState): string {
    const key = accountKey(a.platform, a.username);
    const sync = s.syncing.find((x) => x.platform === a.platform && x.username === a.username);
    const result = s.results[key];
    const label = PLATFORM_LABEL[a.platform] ?? a.platform;
    const data = `data-platform="${escapeHtml(a.platform)}" data-user="${escapeHtml(a.username)}"`;
    const last = a.last_sync_at
      ? tr('accounts.synced', { value: formatAgo(a.last_sync_at), value2: a.synced_until ? tr('accounts.gamesUpTo', { value: formatPlayed(a.synced_until) }) : '' })
      : tr('accounts.notSyncedYet');
    const minutes = autoSyncMinutes(a);
    const auto = minutes != null ? tr('accounts.syncSuffix', { value: autoSyncLabel(minutes).toLowerCase() }) : '';
    let detail = `<span class="muted">${escapeHtml(last + auto)}</span>`;
    if (sync) {
      const counts = tr('accounts.fetchedNew', { value: formatCount(sync.fetched), value2: formatCount(sync.inserted) });
      detail = `<span class="acct-prog" role="status"><span class="pn-bar is-indeterminate"><i></i></span><span>${tr('accounts.fetchingGamesFrom', { label: escapeHtml(label) })} <b data-sync-count>${escapeHtml(counts)}</b> · <b data-since="${sync.startedAt}">${Math.max(0, Math.round((Date.now() - sync.startedAt) / 1000))} s</b></span></span>`;
    } else if (result && 'error' in result) {
      detail = `<span class="acct-res is-warn" role="alert">${icons.warn(14)}<span>${escapeHtml(result.error)}</span></span>`;
    } else if (result && 'outcome' in result) {
      const o = result.outcome;
      const parts = [tr('accounts.new', { value: formatCount(o.inserted) }), o.updated ? tr('accounts.updated', { value: formatCount(o.updated) }) : '', o.duplicates ? tr('accounts.alreadyInTheArchive', { value: formatCount(o.duplicates) }) : ''].filter(Boolean);
      detail = `<span class="acct-res is-ok" role="status">${icons.check(14)}<span><b>${o.inserted > 0 ? tn('accounts.imported', o.inserted) : tr('updateSettings.upToDate')}</b> · ${escapeHtml(parts.join(' \u00b7 '))}</span>${o.inserted > 0 ? `<button class="link" data-act="library">${tr('accounts.viewInLibrary')}</button>` : ''}</span>`;
    }
    const confirming = this.confirmRemove === key;
    const actions = confirming
      ? `<span class="acct-confirm">${tr('accounts.removeThisAccountYourGames')}</span><button class="chip-btn" data-act="cancelRemove" ${data}>${tr('accounts.keep')}</button><button class="chip-btn is-danger" data-act="confirmRemove" ${data}>${icons.trash(14)}<span>${tr('accounts.confirmRemoval')}</span></button>`
      : `<button class="tgl acct-owner" data-act="owner" ${data} aria-pressed="${a.is_owner}" title="${tr('accounts.countGamesFromThisAccount')}"><span>${tr('summary.thisIsMe')}</span></button>${this.autoSyncHtml(a, data)}<button class="chip-btn" data-act="sync" ${data} ${sync ? 'disabled' : ''}>${sync ? '<i class="an-spin"></i>' : icons.retry(14)}<span>${sync ? tr('accounts.syncing') : tr('accounts.syncNow')}</span></button>`;
    const remove = confirming ? '' : `<button class="icon-btn acct-remove" data-act="remove" ${data} aria-label="${tr('accounts.remove', { username: escapeHtml(a.username) })}" title="${tr('accounts.removeAccount')}">${icons.trash(16)}</button>`;
    return `<li class="acct-item${minutes != null ? ' is-auto' : ''}">
      <span class="acct-plat plat-${escapeHtml(a.platform)}" aria-hidden="true">${escapeHtml(label.slice(0, 1).toUpperCase())}</span>
      <div class="acct-main"><div class="acct-name"><b>${escapeHtml(a.username)}</b><span class="tag">${escapeHtml(label)}</span></div><div class="acct-detail">${detail}</div></div>
      <div class="acct-actions">${actions}</div>${remove}
    </li>`;
  }

  /** The per-account auto-sync menu ("Auto-sync off", "Auto-sync hourly", ...). */
  private autoSyncHtml(a: Account, data: string): string {
    const current = autoSyncMinutes(a);
    const options = autoSyncOptions(current)
      .map((c) => {
        const value = c.minutes == null ? 'off' : String(c.minutes);
        const label = c.minutes == null ? tr('accounts.autoSyncOff') : tr('accounts.syncInterval', { value: c.label.toLowerCase() });
        return `<option value="${value}"${c.minutes === current ? ' selected' : ''}>${escapeHtml(label)}</option>`;
      })
      .join('');
    const title = tr('accounts.syncScheduleHelp', { username: a.username });
    return `<label class="sel acct-auto${current != null ? ' is-on' : ''}" title="${escapeHtml(title)}"><span class="sr-only">${tr('accounts.autoSync', { username: escapeHtml(a.username) })}</span><select data-auto-sync ${data} aria-label="${tr('accounts.autoSync', { username: escapeHtml(a.username) })}">${options}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>`;
  }
}
