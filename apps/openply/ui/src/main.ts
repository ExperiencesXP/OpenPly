import '@lichess-org/chessground/assets/chessground.base.css';
import './styles/tokens.css';
import './styles/base.css';
import './styles/pieces.css';
import './styles/board.css';
import './styles/layout.css';
import './styles/components.css';
import './styles/review-tools.css';
import './styles/summary.css';
import './styles/shell.css';
import './styles/library.css';
import './styles/screens.css';
import './styles/insights.css';
import './styles/insights-findings.css';
import './styles/insights-progress.css';
import './styles/insights-openings.css';
import './styles/insights-tactics.css';
import './styles/insights-time.css';
import './styles/insights-skills.css';
import './styles/insights-responsive.css';
import './styles/openings.css';
import './styles/principles.css';
import './styles/train.css';
import './styles/analysis.css';
import './styles/lineStudy.css';
import './styles/depthStability.css';
import './styles/engineCompare.css';
import './styles/boardEditor.css';
import './styles/puzzles.css';
import './styles/batch.css';
import './styles/guide.css';
import type { AppSource } from './data/appTypes';
import { TauriSource, isTauri } from './data/tauriSource';
import { documentLanguage, loadLanguage } from './i18n';
import { applyWebPreferences } from './data/webPrefs';
import { exposeDebugGlobals } from './ui/debugGlobals';
import { installIconTooltips } from './ui/iconTooltips';
import { Shell } from './ui/shell';
import { passStartGate } from './ui/startGate';

// The interface language, for screen readers and hyphenation; dates and numbers follow the system locale.
document.documentElement.lang = documentLanguage();

installIconTooltips();

const host = document.getElementById('app');
if (!host) throw new Error('#app missing');

/** Browser build only: `?games=2400` sizes the preview archive (`?games=0` for an empty archive). */
function previewSize(): number {
  const raw = new URLSearchParams(location.search).get('games');
  if (raw === null || raw === '') return 240;
  const n = Number(raw);
  return Number.isFinite(n) && n >= 0 && n <= 20000 ? Math.floor(n) : 240;
}

/** The preview archive and its fixtures are for the browser build only: the desktop app never loads them. */
async function createSource(): Promise<AppSource> {
  if (isTauri()) return new TauriSource();
  const { PreviewSource } = await import('./data/previewSource');
  return new PreviewSource(previewSize());
}

void Promise.all([createSource(), loadLanguage()]).then(async ([source]) => {
  await passStartGate(host, source);
  const restored = await source.takeRestoredWebPreferences?.().catch(() => null);
  if (restored) {
    applyWebPreferences(restored);
    await loadLanguage();
  }
  // The browser preview shows first-time tips only on request (`?tips`).
  const shell = new Shell(host, source, isTauri() || new URLSearchParams(location.search).has('tips'));
  void shell.start();
  // Handy for the browser console while reviewing the design; the preview also feeds deep links here.
  // Development and the browser preview only: the desktop app does not publish it.
  if (exposeDebugGlobals()) (window as unknown as { openply: Shell }).openply = shell;
});
