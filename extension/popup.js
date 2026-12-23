import { archiveEntry, gameFromUrl, readGame } from './games.js';
import { Link, LinkError } from './link.js';

const api = globalThis.browser ?? globalThis.chrome;
const t = (key, ...values) => api.i18n.getMessage(key, values);
const el = (id) => document.getElementById(id);

/** Shows one state: a title, a sentence, and at most one button. */
function show(title, text = '', action = null) {
  el('title').textContent = title;
  el('text').textContent = text;
  const button = el('action');
  button.hidden = !action;
  button.disabled = false;
  button.textContent = action?.label ?? '';
  button.onclick = action
    ? () => {
        button.disabled = true;
        action.run().catch(showError);
      }
    : null;
}

function showError(error) {
  const code = error instanceof LinkError ? error.code : 'unexpected';
  const detail = error instanceof LinkError ? error.detail : String(error?.message ?? error);
  show(t(`error_${code}_title`), t(`error_${code}_text`, detail), { label: t('retry'), run });
}

/** Runs `readGame` in the page. Allowed only because the reader opened this popup (activeTab). */
async function read(tab, game, withMoves) {
  const [injected] = await api.scripting.executeScript({ target: { tabId: tab.id }, func: readGame, args: [game, withMoves] });
  return injected?.result ?? { state: 'unreadable' };
}

function showStored(link, gameId, state) {
  show(t(`state_${state}_title`), t(`state_${state}_text`), {
    label: t('open'),
    run: async () => {
      await link.open(gameId);
      window.close();
    },
  });
}

async function run() {
  show(t('checking'));
  el('host').textContent = '';
  const [tab] = await api.tabs.query({ active: true, currentWindow: true });
  const game = gameFromUrl(tab?.url ?? '');

  const link = new Link(api.runtime);
  await link.hello(api.runtime.getManifest().version);
  el('host').textContent = t('connected');
  if (!game) return show(t('no_game_title'), t('no_game_text'));

  const page = await read(tab, game, false);
  if (page.state !== 'finished') return show(t(`page_${page.state}_title`), t(`page_${page.state}_text`, page.detail ?? ''));

  const state = await link.status(game.gameId);
  if (state !== 'not_archived') return showStored(link, game.gameId, state);
  show(t('state_not_archived_title'), t('state_not_archived_text'), {
    label: t('send'),
    run: async () => {
      const full = await read(tab, game, true);
      if (full.state !== 'finished') return show(t(`page_${full.state}_title`), t(`page_${full.state}_text`, full.detail ?? ''));
      const gameId = await link.add(archiveEntry(game, full));
      showStored(link, gameId, await link.status(gameId));
      el('action').focus();
    },
  });
}

document.documentElement.lang = api.i18n.getUILanguage();
run().catch(showError);
