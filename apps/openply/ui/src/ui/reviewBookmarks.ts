import { Chess } from 'chess.js';
import {
  readReviewBookmarks,
  reviewBookmarksReady,
  writeReviewBookmarks,
  type NamedBranch,
  type ReviewBookmark,
  type VariationNode,
} from '../data/reviewBookmarks';
import {
  addMoveToBranch,
  deleteNode,
  findNode,
  renameBranch,
  updateNodeNote,
} from '../logic/variationTree';
import { escapeHtml, icons } from './icons';

export interface PendingBookmarkBranch {
  nameSuggested: string;
  branch: NamedBranch;
}

interface EditingNoteTarget {
  itemIndex: number;
  branchId: string;
  nodeId: string;
}

interface AddingReplyTarget {
  itemIndex: number;
  branchId: string;
  parentNodeId: string | null;
}

function parseMoveToUci(fen: string, input: string): string | null {
  const clean = input.trim();
  if (!clean) return null;
  try {
    const chess = new Chess(fen);
    if (/^[a-h][1-8][a-h][1-8][qrbn]?$/i.test(clean)) {
      const m = chess.move({
        from: clean.slice(0, 2).toLowerCase(),
        to: clean.slice(2, 4).toLowerCase(),
        promotion: clean.length === 5 ? (clean[4]!.toLowerCase() as 'q' | 'r' | 'b' | 'n') : undefined,
      });
      return m ? `${m.from}${m.to}${m.promotion ?? ''}` : null;
    }
    const m = chess.move(clean);
    return m ? `${m.from}${m.to}${m.promotion ?? ''}` : null;
  } catch {
    return null;
  }
}

export class ReviewBookmarks {
  private target: Omit<ReviewBookmark, 'note'> | null = null;
  private pendingBranch: PendingBookmarkBranch | null = null;
  private items: ReviewBookmark[] = [];
  private editingNote: EditingNoteTarget | null = null;
  private addingReply: AddingReplyTarget | null = null;
  private renamingBranch: { itemIndex: number; branchId: string } | null = null;

  constructor(
    readonly dialog: HTMLDialogElement,
    private readonly revisit: (item: ReviewBookmark) => void,
    private readonly onLoadBranch?: (item: ReviewBookmark, branch: NamedBranch, nodeId?: string) => void,
  ) {
    dialog.addEventListener('click', (event) => {
      const button = (event.target as HTMLElement).closest<HTMLButtonElement>('button');
      if (!button) return;
      if (button.hasAttribute('data-close')) {
        dialog.close();
        return;
      }
      if (button.hasAttribute('data-cancel-inline')) {
        this.editingNote = null;
        this.addingReply = null;
        this.renamingBranch = null;
        this.render();
        return;
      }

      const index = Number(button.dataset['index']);
      const item = this.items[index];
      if (!item) return;

      const branchId = button.dataset['branch'] ?? '';
      const nodeId = button.dataset['node'] ?? '';

      if (button.hasAttribute('data-revisit')) {
        dialog.close();
        this.revisit(item);
      } else if (button.hasAttribute('data-remove')) {
        this.persist(this.items.filter((entry) => entry !== item), 'Position removed');
      } else if (button.hasAttribute('data-load-branch') && branchId) {
        const branch = (item.branches ?? []).find((b) => b.id === branchId);
        if (branch && this.onLoadBranch) {
          dialog.close();
          this.onLoadBranch(item, branch, nodeId || undefined);
        }
      } else if (button.hasAttribute('data-rename-branch') && branchId) {
        this.renamingBranch = { itemIndex: index, branchId };
        this.editingNote = null;
        this.addingReply = null;
        this.render();
      } else if (button.hasAttribute('data-remove-branch') && branchId) {
        const updated = this.items.map((entry, idx) =>
          idx === index
            ? { ...entry, branches: (entry.branches ?? []).filter((b) => b.id !== branchId) }
            : entry,
        );
        this.persist(updated, 'Branch removed');
      } else if (button.hasAttribute('data-edit-node-note') && branchId && nodeId) {
        this.editingNote = { itemIndex: index, branchId, nodeId };
        this.addingReply = null;
        this.renamingBranch = null;
        this.render();
      } else if (button.hasAttribute('data-add-reply') && branchId) {
        this.addingReply = { itemIndex: index, branchId, parentNodeId: nodeId || null };
        this.editingNote = null;
        this.renamingBranch = null;
        this.render();
      } else if (button.hasAttribute('data-remove-node') && branchId && nodeId) {
        const updated = this.items.map((entry, idx) => {
          if (idx !== index) return entry;
          return {
            ...entry,
            branches: (entry.branches ?? [])
              .map((b) => (b.id === branchId ? deleteNode(b, nodeId) : b))
              .filter((b) => b.moves.length > 0),
          };
        });
        this.persist(updated, 'Variation move removed');
      }
    });

    dialog.addEventListener('submit', (event) => {
      event.preventDefault();
      const form = event.target as HTMLFormElement;
      const fd = new FormData(form);
      const kind = form.dataset['form'] ?? 'bookmark';

      if (kind === 'pending-branch' && this.target && this.pendingBranch) {
        const name = String(fd.get('branchName') ?? '').trim() || this.pendingBranch.nameSuggested;
        const savedBranch = renameBranch(this.pendingBranch.branch, name);
        const target = this.target;
        const existing = this.items.find((item) => item.gameId === target.gameId && item.ply === target.ply);
        const nextItem: ReviewBookmark = existing
          ? { ...existing, branches: [...(existing.branches ?? []), savedBranch] }
          : { ...target, note: '', branches: [savedBranch] };
        const rest = this.items.filter((item) => item !== existing);
        this.pendingBranch = null;
        this.persist([nextItem, ...rest], `Saved branch "${savedBranch.name}"`);
        return;
      }

      if (kind === 'node-note' && this.editingNote) {
        const { itemIndex, branchId, nodeId } = this.editingNote;
        const note = String(fd.get('nodeNote') ?? '');
        const updated = this.items.map((entry, idx) =>
          idx === itemIndex
            ? {
                ...entry,
                branches: (entry.branches ?? []).map((b) =>
                  b.id === branchId ? updateNodeNote(b, nodeId, note) : b,
                ),
              }
            : entry,
        );
        this.editingNote = null;
        this.persist(updated, 'Move note saved');
        return;
      }

      if (kind === 'add-reply' && this.addingReply) {
        const { itemIndex, branchId, parentNodeId } = this.addingReply;
        const moveText = String(fd.get('replyMove') ?? '');
        const note = String(fd.get('replyNote') ?? '');
        const entry = this.items[itemIndex];
        const branch = entry?.branches?.find((b) => b.id === branchId);
        if (!branch) return;
        const parentFen = parentNodeId ? findNode(branch.moves, parentNodeId)?.fen : branch.rootFen;
        const uci = parentFen ? parseMoveToUci(parentFen, moveText) : null;
        if (!uci) {
          this.setStatus('Enter a legal move in SAN (e.g. Nf3) or UCI (e.g. g1f3).');
          return;
        }
        const nextBranch = addMoveToBranch(branch, parentNodeId, uci, note);
        if (!nextBranch) {
          this.setStatus('Could not add that move to the branch.');
          return;
        }
        const updated = this.items.map((item, idx) =>
          idx === itemIndex
            ? { ...item, branches: (item.branches ?? []).map((b) => (b.id === branchId ? nextBranch : b)) }
            : item,
        );
        this.addingReply = null;
        this.persist(updated, 'Added move to branch');
        return;
      }

      if (kind === 'rename-branch' && this.renamingBranch) {
        const { itemIndex, branchId } = this.renamingBranch;
        const nextName = String(fd.get('branchName') ?? '');
        const updated = this.items.map((entry, idx) =>
          idx === itemIndex
            ? {
                ...entry,
                branches: (entry.branches ?? []).map((b) => (b.id === branchId ? renameBranch(b, nextName) : b)),
              }
            : entry,
        );
        this.renamingBranch = null;
        this.persist(updated, 'Branch renamed');
        return;
      }

      const target = this.target;
      if (!target) return;
      const note = String(fd.get('note') ?? '').trim().slice(0, 500);
      const existing = this.items.find((item) => item.gameId === target.gameId && item.ply === target.ply);
      const rest = this.items.filter((item) => item.gameId !== target.gameId || item.ply !== target.ply);
      const next: ReviewBookmark = existing
        ? { ...target, note, branches: existing.branches }
        : { ...target, note };
      this.persist([next, ...rest], 'Position saved');
    });
  }

  open(
    target: Omit<ReviewBookmark, 'note'> | null,
    pendingBranch: PendingBookmarkBranch | null = null,
  ): void {
    this.target = target;
    this.pendingBranch = pendingBranch;
    this.editingNote = null;
    this.addingReply = null;
    this.renamingBranch = null;
    // The archive copy is normally loaded long before this; wait for it if the app just started.
    void reviewBookmarksReady().then(() => {
      try {
        this.items = readReviewBookmarks();
        this.render();
      } catch {
        this.dialog.innerHTML = '<header><h2 id="bookmarkTitle">Saved positions & branches</h2><button class="chip-btn" data-close>Close</button></header><p role="alert">Could not read saved positions.</p>';
      }
      if (!this.dialog.open) this.dialog.showModal();
    });
  }

  private setStatus(message: string): void {
    const status = this.dialog.querySelector('.bookmark-status');
    if (status) status.textContent = message;
  }

  private render(message = ''): void {
    const target = this.target;
    const existing = this.items.find((item) => item.gameId === target?.gameId && item.ply === target.ply);
    const pendingHtml = target && this.pendingBranch ? `
      <form class="bm-pending" data-form="pending-branch">
        <label for="pendingBranchName">Save active line as named branch (${escapeHtml(target.position)})</label>
        <div class="bm-inline-row">
          <input id="pendingBranchName" name="branchName" maxlength="80" value="${escapeHtml(this.pendingBranch.nameSuggested)}" placeholder="Branch name">
          <button class="chip-btn" type="submit">Save branch</button>
        </div>
      </form>` : '';

    this.dialog.innerHTML = `<header><h2 id="bookmarkTitle">Saved positions &amp; variation trees</h2><button class="chip-btn" data-close>Close</button></header>
      ${pendingHtml}
      ${target ? `<form data-form="bookmark">
        <label for="bookmarkNote">${escapeHtml(target.position)} · Position note</label>
        <textarea id="bookmarkNote" name="note" maxlength="500" placeholder="What would you like to revisit?">${escapeHtml(existing?.note ?? '')}</textarea>
        <button class="chip-btn" type="submit">${existing ? 'Update note' : 'Save position'}</button>
      </form>` : ''}
      <p class="bookmark-status" role="status">${escapeHtml(message)}</p>
      ${this.items.length ? `<ul class="bm-list">${this.items.map((item, index) => this.renderItem(item, index)).join('')}</ul>` : '<p>No saved positions yet.</p>'}`;
  }

  private renderItem(item: ReviewBookmark, index: number): string {
    const branches = item.branches ?? [];
    const branchesHtml = branches.length
      ? `<div class="bm-branches">${branches.map((b) => this.renderBranch(item, index, b)).join('')}</div>`
      : '';
    return `<li class="bm-item">
      <div class="bm-item-head">
        <button class="chip-btn" data-revisit data-index="${index}">${escapeHtml(item.game)} · ${escapeHtml(item.position)}${item.note ? ` · ${escapeHtml(item.note)}` : ''}</button>
        <button class="chip-btn" data-remove data-index="${index}" aria-label="Remove saved position">${icons.close(14)}</button>
      </div>
      ${branchesHtml}
    </li>`;
  }

  private renderBranch(_item: ReviewBookmark, itemIndex: number, branch: NamedBranch): string {
    const isRenaming = this.renamingBranch?.itemIndex === itemIndex && this.renamingBranch.branchId === branch.id;
    const renameForm = isRenaming
      ? `<form class="bm-inline-form" data-form="rename-branch">
          <input name="branchName" maxlength="80" value="${escapeHtml(branch.name)}" aria-label="Branch name">
          <button class="chip-btn" type="submit">Save</button>
          <button class="chip-btn" type="button" data-cancel-inline>Cancel</button>
        </form>`
      : `<div class="bm-branch-head">
          <span class="bm-branch-name">${icons.gitBranch(13)} ${escapeHtml(branch.name)}</span>
          <div class="bm-branch-acts">
            <button class="chip-btn" data-load-branch data-index="${itemIndex}" data-branch="${escapeHtml(branch.id)}">Load</button>
            <button class="chip-btn" data-add-reply data-index="${itemIndex}" data-branch="${escapeHtml(branch.id)}">+ Move</button>
            <button class="chip-btn" data-rename-branch data-index="${itemIndex}" data-branch="${escapeHtml(branch.id)}">Rename</button>
            <button class="chip-btn" data-remove-branch data-index="${itemIndex}" data-branch="${escapeHtml(branch.id)}" aria-label="Remove branch">${icons.close(12)}</button>
          </div>
        </div>`;

    const rootReplyForm = this.addingReply?.itemIndex === itemIndex
      && this.addingReply.branchId === branch.id
      && this.addingReply.parentNodeId === null
      ? this.renderAddReplyForm()
      : '';

    return `<div class="bm-branch">
      ${renameForm}
      ${rootReplyForm}
      <ul class="bm-tree">${this.renderNodes(itemIndex, branch.id, branch.moves)}</ul>
    </div>`;
  }

  private renderNodes(itemIndex: number, branchId: string, nodes: readonly VariationNode[]): string {
    return nodes.map((node) => {
      const editingThis = this.editingNote?.itemIndex === itemIndex
        && this.editingNote.branchId === branchId
        && this.editingNote.nodeId === node.id;
      const addingUnder = this.addingReply?.itemIndex === itemIndex
        && this.addingReply.branchId === branchId
        && this.addingReply.parentNodeId === node.id;

      const noteForm = editingThis
        ? `<form class="bm-inline-form" data-form="node-note">
            <input name="nodeNote" maxlength="500" value="${escapeHtml(node.note)}" placeholder="Move note" aria-label="Move note">
            <button class="chip-btn" type="submit">Save note</button>
            <button class="chip-btn" type="button" data-cancel-inline>Cancel</button>
          </form>`
        : (node.note ? `<span class="bm-node-note">${escapeHtml(node.note)}</span>` : '');

      const replyForm = addingUnder ? this.renderAddReplyForm() : '';
      const childrenHtml = node.children.length
        ? `<ul class="bm-tree bm-subtree">${this.renderNodes(itemIndex, branchId, node.children)}</ul>`
        : '';

      return `<li class="bm-node">
        <div class="bm-node-row">
          <button class="chip-btn bm-move-btn" data-load-branch data-index="${itemIndex}" data-branch="${escapeHtml(branchId)}" data-node="${escapeHtml(node.id)}">${escapeHtml(node.san)}</button>
          ${noteForm}
          <div class="bm-node-acts">
            <button class="chip-btn" data-edit-node-note data-index="${itemIndex}" data-branch="${escapeHtml(branchId)}" data-node="${escapeHtml(node.id)}">${node.note ? 'Edit note' : 'Add note'}</button>
            <button class="chip-btn" data-add-reply data-index="${itemIndex}" data-branch="${escapeHtml(branchId)}" data-node="${escapeHtml(node.id)}">+ Branch</button>
            <button class="chip-btn" data-remove-node data-index="${itemIndex}" data-branch="${escapeHtml(branchId)}" data-node="${escapeHtml(node.id)}" aria-label="Delete move">${icons.close(12)}</button>
          </div>
        </div>
        ${replyForm}
        ${childrenHtml}
      </li>`;
    }).join('');
  }

  private renderAddReplyForm(): string {
    return `<form class="bm-inline-form" data-form="add-reply">
      <input name="replyMove" maxlength="12" placeholder="SAN/UCI (e.g. Nf3)" aria-label="Move">
      <input name="replyNote" maxlength="500" placeholder="Optional note" aria-label="Optional move note">
      <button class="chip-btn" type="submit">Add move</button>
      <button class="chip-btn" type="button" data-cancel-inline>Cancel</button>
    </form>`;
  }

  private persist(items: ReviewBookmark[], message: string): void {
    try {
      writeReviewBookmarks(items);
    } catch {
      this.setStatus('Could not update saved positions.');
      return;
    }
    this.items = items;
    this.render(message);
    this.dialog.querySelector<HTMLButtonElement>('[data-close]')?.focus();
  }
}
