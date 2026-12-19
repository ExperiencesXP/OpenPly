import { describe, expect, it } from 'vitest';
import { isTextEntry, keyToAction } from './keyboard';

describe('keyToAction', () => {
  it('maps the spec 2.2 keys', () => {
    expect(keyToAction({ key: 'ArrowLeft' })).toBe('prev');
    expect(keyToAction({ key: 'ArrowRight' })).toBe('next');
    expect(keyToAction({ key: 'ArrowUp' })).toBe('prevKey');
    expect(keyToAction({ key: 'ArrowDown' })).toBe('nextKey');
    expect(keyToAction({ key: 'Home' })).toBe('first');
    expect(keyToAction({ key: 'End' })).toBe('last');
    expect(keyToAction({ key: 'f' })).toBe('flip');
    expect(keyToAction({ key: 'F' })).toBe('flip');
    expect(keyToAction({ key: 'b' })).toBe('best');
    expect(keyToAction({ key: 'r' })).toBe('retry');
    expect(keyToAction({ key: ' ' })).toBe('toggleShow');
    expect(keyToAction({ key: 'e' })).toBe('explore');
  });
  it('never captures keys while a text field has focus', () => {
    for (const target of [
      { tagName: 'INPUT', type: 'text' },
      { tagName: 'INPUT' },
      { tagName: 'TEXTAREA' },
      { tagName: 'SELECT' },
      { tagName: 'DIV', isContentEditable: true },
    ]) {
      expect(keyToAction({ key: 'ArrowLeft', target })).toBeNull();
      expect(keyToAction({ key: 'f', target })).toBeNull();
      expect(keyToAction({ key: ' ', target })).toBeNull();
    }
  });
  it('still works when a checkbox or button has focus', () => {
    expect(keyToAction({ key: ' ', target: { tagName: 'INPUT', type: 'checkbox' } })).toBeNull();
    expect(keyToAction({ key: 'ArrowRight', target: { tagName: 'INPUT', type: 'checkbox' } })).toBe(
      'next',
    );
    expect(keyToAction({ key: 'f', target: { tagName: 'BUTTON' } })).toBe('flip');
  });
  it('ignores modified keys so browser shortcuts keep working', () => {
    expect(keyToAction({ key: 'r', ctrlKey: true })).toBeNull();
    expect(keyToAction({ key: 'f', metaKey: true })).toBeNull();
  });
  it('ignores unrelated keys', () => {
    expect(keyToAction({ key: 'x' })).toBeNull();
  });
});

describe('isTextEntry', () => {
  it('is false without a target', () => {
    expect(isTextEntry(null)).toBe(false);
    expect(isTextEntry(undefined)).toBe(false);
  });
});
