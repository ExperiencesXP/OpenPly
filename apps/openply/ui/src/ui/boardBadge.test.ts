import { describe, expect, it } from 'vitest';
import { BadgeLayer } from './boardBadge';

/** Stands in for the layer and counts how often its content is replaced: each time replays the fade-in. */
function layer() {
  let html = '';
  let writes = 0;
  const el = {
    get innerHTML() { return html; },
    set innerHTML(value: string) { html = value; writes++; },
  } as unknown as HTMLElement;
  return { badge: new BadgeLayer(el), html: () => html, writes: () => writes };
}

describe('board badge', () => {
  it('stays untouched while the board renders again and again', () => {
    const l = layer();
    for (let i = 0; i < 50; i++) l.badge.show({ square: 'e4', cls: 'best' }, 'w', 'ply 1');
    expect(l.writes()).toBe(1);
    expect(l.html()).toContain('board-badge');
  });

  it('changes with the class, the square, the side of the board and the move', () => {
    const l = layer();
    l.badge.show({ square: 'e4', cls: 'best' }, 'w', 'ply 1');
    l.badge.show({ square: 'e4', cls: 'great' }, 'w', 'ply 1');
    l.badge.show({ square: 'd4', cls: 'great' }, 'w', 'ply 1');
    l.badge.show({ square: 'd4', cls: 'great' }, 'b', 'ply 1');
    l.badge.show({ square: 'd4', cls: 'great' }, 'b', 'ply 2');
    expect(l.writes()).toBe(5);
    l.badge.show(null, 'b', 'ply 2');
    l.badge.show(null, 'b', 'ply 3');
    expect(l.writes()).toBe(6);
    expect(l.html()).toBe('');
  });
});
