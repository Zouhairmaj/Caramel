import { describe, expect, it } from 'vitest';
import { findBackDelta, isBackTarget, recordLocation } from './backNavigation';

describe('isBackTarget', () => {
  it('never goes from a film page to its own player or to itself', () => {
    expect(isBackTarget('/media/42', '/play/42')).toBe(false);
    expect(isBackTarget('/media/42?season=2', '/media/42')).toBe(false);
    expect(isBackTarget('/media/42', '/play/7')).toBe(true);
    expect(isBackTarget('/media/42', '/movies')).toBe(true);
  });

  it('skips the sign-in pages', () => {
    expect(isBackTarget('/', '/login')).toBe(false);
  });
});

describe('findBackDelta', () => {
  it('film → player → back → back lands on the list, not the player again', () => {
    // list(0) → film(1) → player(2); the player went back to the film (index 1).
    const trail = { 0: '/movies', 1: '/media/42', 2: '/play/42' };
    expect(findBackDelta(trail, 2, '/play/42')).toBe(1);
    expect(findBackDelta(trail, 1, '/media/42')).toBe(1);
  });

  it('skips the player when it sits between the film and the list', () => {
    // Old behaviour pushed the film again after the player.
    const trail = {
      0: '/shows',
      1: '/media/9',
      2: '/play/9?episode=3',
      3: '/media/9',
    };
    expect(findBackDelta(trail, 3, '/media/9')).toBe(3);
  });

  it('returns null when nothing is known before (fresh tab)', () => {
    expect(findBackDelta({ 0: '/media/42' }, 0, '/media/42')).toBeNull();
    expect(findBackDelta({ 3: '/media/42' }, 3, '/media/42')).toBeNull();
  });

  it('goes back to the collection a film was opened from', () => {
    const trail = { 0: '/collections', 1: '/collections/c1', 2: '/media/5' };
    expect(findBackDelta(trail, 2, '/media/5')).toBe(1);
    expect(findBackDelta(trail, 1, '/collections/c1')).toBe(1);
  });
});

describe('recordLocation', () => {
  it('forgets the entries after a push: they are gone from the browser history', () => {
    const trail = { 0: '/movies', 1: '/media/42', 2: '/play/42' };
    expect(recordLocation(trail, 1, '/media/7', true)).toEqual({ 0: '/movies', 1: '/media/7' });
  });

  it('keeps forward entries when moving through history', () => {
    const trail = { 0: '/movies', 1: '/media/42', 2: '/play/42' };
    expect(recordLocation(trail, 1, '/media/42', false)).toEqual(trail);
  });
});
