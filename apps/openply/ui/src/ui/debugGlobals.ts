import { isTauri } from '../data/tauriSource';

/**
 * Whether console handles (`window.openply`, `window.openplyPractice`) may be published. They are
 * for development and the browser preview build (design review, screenshots); the desktop app's
 * webview never gets them, so nothing in the page can reach the app's object graph through them.
 */
export function exposeDebugGlobals(dev: boolean = import.meta.env.DEV, desktop: boolean = isTauri()): boolean {
  return dev || !desktop;
}
