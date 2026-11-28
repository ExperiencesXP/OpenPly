import { readReviewBookmarks, writeReviewBookmarks, type ReviewBookmark } from '../data/reviewBookmarks';
import { escapeHtml, icons } from './icons';

export class ReviewBookmarks {
  private target: Omit<ReviewBookmark, 'note'> | null = null;
  private items: ReviewBookmark[] = [];

  constructor(readonly dialog: HTMLDialogElement, private readonly revisit: (item: ReviewBookmark) => void) {
    dialog.addEventListener('click', (event) => {
      const button = (event.target as HTMLElement).closest<HTMLButtonElement>('button');
      if (!button) return;
      if (button.hasAttribute('data-close')) dialog.close();
      const index = Number(button.dataset['index']);
      const item = this.items[index];
      if (!item) return;
      if (button.hasAttribute('data-revisit')) {
        dialog.close();
        this.revisit(item);
      } else if (button.hasAttribute('data-remove')) {
        this.persist(this.items.filter((entry) => entry !== item), 'Position removed');
      }
    });
    dialog.addEventListener('submit', (event) => {
      event.preventDefault();
      const target = this.target;
      if (!target) return;
      const note = String(new FormData(event.target as HTMLFormElement).get('note') ?? '').trim().slice(0, 500);
      const rest = this.items.filter((item) => item.gameId !== target.gameId || item.ply !== target.ply);
      this.persist([{ ...target, note }, ...rest], 'Position saved');
    });
  }

  open(target: Omit<ReviewBookmark, 'note'> | null): void {
    this.target = target;
    try {
      this.items = readReviewBookmarks();
      this.render();
    } catch {
      this.dialog.innerHTML = '<header><h2 id="bookmarkTitle">Saved positions</h2><button class="chip-btn" data-close>Close</button></header><p role="alert">Could not read saved positions.</p>';
    }
    this.dialog.showModal();
  }

  private render(message = ''): void {
    const target = this.target;
    const existing = this.items.find((item) => item.gameId === target?.gameId && item.ply === target.ply);
    this.dialog.innerHTML = `<header><h2 id="bookmarkTitle">Saved positions</h2><button class="chip-btn" data-close>Close</button></header>
      ${target ? `<form>
        <label for="bookmarkNote">${escapeHtml(target.position)} · Note</label>
        <textarea id="bookmarkNote" name="note" maxlength="500" placeholder="What would you like to revisit?">${escapeHtml(existing?.note ?? '')}</textarea>
        <button class="chip-btn" type="submit">${existing ? 'Update note' : 'Save position'}</button>
      </form>` : ''}
      <p class="bookmark-status" role="status">${escapeHtml(message)}</p>
      ${this.items.length ? `<ul>${this.items.map((item, index) => `<li>
        <button class="chip-btn" data-revisit data-index="${index}">${escapeHtml(item.game)} · ${escapeHtml(item.position)}${item.note ? ` · ${escapeHtml(item.note)}` : ''}</button>
        <button class="chip-btn" data-remove data-index="${index}" aria-label="Remove saved position">${icons.close(14)}</button>
      </li>`).join('')}</ul>` : '<p>No saved positions yet.</p>'}`;
  }

  private persist(items: ReviewBookmark[], message: string): void {
    try {
      writeReviewBookmarks(items);
    } catch {
      const status = this.dialog.querySelector('.bookmark-status');
      if (status) status.textContent = 'Could not update saved positions.';
      return;
    }
    this.items = items;
    this.render(message);
    this.dialog.querySelector<HTMLButtonElement>('[data-close]')?.focus();
  }
}
