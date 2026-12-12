import { describe, expect, it } from 'vitest';
import { activeNavTarget } from './navigation';

describe('activeNavTarget', () => {
  it('lights Home for Home and the categories', () => {
    expect(activeNavTarget('/')).toBe('/');
    expect(activeNavTarget('/categories')).toBe('/');
    expect(activeNavTarget('/categories/drama')).toBe('/');
  });

  it('lights the section of a list and of its pages', () => {
    expect(activeNavTarget('/movies')).toBe('/movies');
    expect(activeNavTarget('/shows')).toBe('/shows');
    expect(activeNavTarget('/collections/dune-saga')).toBe('/collections');
  });

  it('lights a title page only when its type is known', () => {
    expect(activeNavTarget('/media/dune')).toBeNull();
    expect(activeNavTarget('/media/dune', 'movie')).toBe('/movies');
    expect(activeNavTarget('/media/severance', 'show')).toBe('/shows');
  });

  it('lights nothing elsewhere', () => {
    expect(activeNavTarget('/settings')).toBeNull();
    expect(activeNavTarget('/moviesque')).toBeNull();
  });
});
