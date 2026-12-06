import { describe, expect, it } from 'vitest';
import type { MediaItem } from '@/api/types';
import { getOrderedCast } from './viewModel';

const base = { cast: [] } as unknown as MediaItem;

describe('getOrderedCast', () => {
  it('reads the server credits shape (person_name, character_name) without crashing', () => {
    const item = {
      ...base,
      credits: [
        { id: 'a', person_name: 'Tom Hanks', role: 'actor', character_name: 'Forrest' },
        { id: 'b', person_name: 'Robert Zemeckis', role: 'director', character_name: null },
      ],
    } as unknown as MediaItem;
    const cast = getOrderedCast(item);
    expect(cast.map((c) => c.name)).toEqual(['Robert Zemeckis', 'Tom Hanks']);
    expect(cast[1]).toMatchObject({ initials: 'TH', character: 'Forrest', role: 'Actor' });
    expect(cast[0].role).toBe('Director');
    expect(cast[0].character).toBeUndefined();
  });

  it('prefers the server cast over raw credits', () => {
    const item = {
      ...base,
      cast: [{ id: 'c', name: 'Jane Doe', role: 'Actor', initials: 'JD', tone: '#123' }],
      credits: [{ id: 'a', person_name: 'Tom Hanks', role: 'actor' }],
    } as unknown as MediaItem;
    expect(getOrderedCast(item).map((c) => c.name)).toEqual(['Jane Doe']);
  });

  it('skips credits without a name and falls back to cast', () => {
    const item = {
      ...base,
      cast: [{ id: 'c', name: 'Jane Doe', role: 'actor', initials: 'JD', tone: '#000' }],
      credits: [{ id: 'x', role: 'actor' }],
    } as unknown as MediaItem;
    expect(getOrderedCast(item).map((c) => c.name)).toEqual(['Jane Doe']);
  });
});
