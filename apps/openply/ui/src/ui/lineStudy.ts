import type { Color } from '../data/types';
import { t as tr } from '../i18n';
import { sideName, type StudyLine } from '../logic/lineStudy';
import { captureDialogOpener, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { escapeHtml } from './icons';
import { renderMiniBoard } from './miniBoard';

interface StudyOptions {
  fen: string;
  orientation: Color;
  lines: StudyLine[];
  insert?: (prefix: string[]) => void;
}

/** Keep a snapshot so a deeper pass cannot change the line under the cursor. */
export function openLineStudy({ fen, orientation, lines, insert }: StudyOptions): void {
  if (!lines.length || lines.some(line => !line.steps.length)) return;
  const opener = captureDialogOpener();
  const dialog = document.createElement('dialog');
  dialog.className = 'line-study';
  dialog.setAttribute('aria-labelledby', 'lineStudyTitle');
  dialog.innerHTML = `
    <header><h2 id="lineStudyTitle">${escapeHtml(tr('lineStudy.title'))}</h2>
      <button class="chip-btn" data-do="close" autofocus>${escapeHtml(tr('lineStudy.close'))}</button></header>
    <div class="ls-choices" role="group" aria-label="${escapeHtml(tr('lineStudy.continuations'))}">
      ${lines.map((line, i) => `<button class="chip-btn" data-line="${i}">${escapeHtml(line.name)} · ${escapeHtml(line.steps[0].label)}</button>`).join('')}
    </div>
    <div class="ls-grid">
      <div class="ls-board" aria-hidden="true"></div>
      <div class="ls-text">
        <p class="muted">${escapeHtml(insert ? tr('lineStudy.hintInsert') : tr('lineStudy.hintReview'))}</p>
        <div class="ls-moves" role="group" aria-label="${escapeHtml(tr('lineStudy.jumpToMove'))}"></div>
        <div aria-live="polite" aria-atomic="true">
          <h3></h3><p class="ls-detail"></p><p class="ls-material muted"></p>
        </div>
        <div class="ls-controls">
          <button class="chip-btn" data-do="back" aria-keyshortcuts="ArrowLeft">${escapeHtml(tr('lineStudy.previous'))}</button>
          <button class="chip-btn" data-do="next" aria-keyshortcuts="ArrowRight">${escapeHtml(tr('lineStudy.next'))}</button>
          <button class="chip-btn" data-do="flip">${escapeHtml(tr('lineStudy.flipBoard'))}</button>
        </div>
        ${insert ? '<button class="btn-primary" data-do="insert"></button>' : ''}
      </div>
    </div>`;
  const find = (selector: string) => dialog.querySelector<HTMLElement>(selector)!;
  let index = 0;
  let cursor = 1;
  let built = -1;
  function show(at: number): void {
    const { steps, name } = lines[index];
    cursor = Math.max(0, Math.min(at, steps.length));
    const step = steps[cursor - 1];
    if (built !== index) {
      find('.ls-moves').innerHTML = [tr('lineStudy.start'), ...steps.map(s => s.label)]
        .map((label, i) => `<button data-step="${i}">${escapeHtml(label)}</button>`).join('');
      built = index;
    }
    dialog.querySelectorAll<HTMLElement>('[data-line]').forEach((el, i) =>
      el.setAttribute('aria-pressed', String(i === index)));
    dialog.querySelectorAll<HTMLElement>('[data-step]').forEach((el, i) =>
      el.setAttribute('aria-current', i === cursor ? 'step' : 'false'));
    renderMiniBoard(find('.ls-board'), {
      fen: step?.fen ?? fen, lastMove: step?.uci, coordinates: true,
      orientation: orientation === 'w' ? 'white' : 'black',
    });
    find('h3').textContent = `${name} · ${step?.label ?? tr('lineStudy.start')} · ${cursor}/${steps.length}`;
    find('.ls-detail').textContent = step?.detail ?? tr('lineStudy.toMove', { side: sideName(fen.split(' ')[1] === 'w' ? 'w' : 'b') });
    const balance = step?.balance ?? 0;
    const ahead = sideName((fen.split(' ')[1] === 'w') === (balance > 0) ? 'w' : 'b');
    find('.ls-material').textContent = balance
      ? tr('lineStudy.materialChange', { amount: Math.abs(balance), side: ahead })
      : tr('lineStudy.noMaterialChange');
    find('[data-do="back"]').setAttribute('aria-disabled', String(!cursor));
    find('[data-do="next"]').setAttribute('aria-disabled', String(cursor === steps.length));
    if (insert) {
      const button = find('[data-do="insert"]') as HTMLButtonElement;
      button.disabled = !cursor;
      button.textContent = cursor ? tr('lineStudy.addThrough', { label: step.label }) : tr('lineStudy.selectMoveToAdd');
    }
  }
  dialog.addEventListener('click', event => {
    const button = (event.target as Element).closest('button');
    if (!button) return;
    const data = button.dataset;
    if (data.line != null) {
      index = Number(data.line);
      show(cursor);
    }
    if (data.step != null) show(Number(data.step));
    switch (data.do) {
      case 'close': dialog.close(); break;
      case 'back': show(cursor - 1); break;
      case 'next': show(cursor + 1); break;
      case 'flip':
        orientation = orientation === 'w' ? 'b' : 'w';
        show(cursor);
        break;
      case 'insert':
        dialog.close();
        insert?.(lines[index].steps.slice(0, cursor).map(s => s.uci));
        break;
    }
  });
  dialog.addEventListener('keydown', event => {
    event.stopPropagation();
    if (trapDialogTab(dialog, event)) return;
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    switch (event.key) {
      case 'ArrowLeft': show(cursor - 1); break;
      case 'ArrowRight': show(cursor + 1); break;
      case 'Home': show(0); break;
      case 'End': show(lines[index].steps.length); break;
      default: return;
    }
    event.preventDefault();
  });
  const dismiss = () => dialog.close();
  window.addEventListener('hashchange', dismiss);
  dialog.addEventListener('close', () => {
    window.removeEventListener('hashchange', dismiss);
    dialog.remove();
    restoreDialogOpener(opener);
  }, { once: true });
  document.body.appendChild(dialog);
  show(1);
  dialog.showModal();
}
