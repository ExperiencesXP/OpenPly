import '@lichess-org/chessground/assets/chessground.base.css';
import './styles/tokens.css';
import './styles/base.css';
import './styles/board.css';
import './styles/layout.css';
import './styles/components.css';
import './styles/summary.css';
import { FixtureSource } from './data/fixtureSource';
import { TauriSource, isTauri } from './data/tauriSource';
import { App } from './ui/app';

const host = document.getElementById('app');
if (!host) throw new Error('#app missing');
const app = new App(host, isTauri() ? new TauriSource() : new FixtureSource());
void app.start();
// Handy for the browser console while reviewing the design.
(window as unknown as { openply: App }).openply = app;
