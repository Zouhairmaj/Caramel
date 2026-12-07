import { describe, expect, it } from 'vitest';
import { MOCK_MEDIA } from '@/api/mockData';
import type { MediaItem } from '@/api/types';
import { pickDiscoverItems } from './discover';

const base = MOCK_MEDIA.find((m) => m.type === 'movie')!;
const title = (id: string, extra: Partial<MediaItem>): MediaItem => ({
  ...base,
  id,
  title: id,
  releaseDate: undefined,
  addedAt: '2026-01-01',
  watched: false,
  ...extra,
});

describe('pickDiscoverItems', () => {
  it('puts the best rated first, movies and series mixed', () => {
    const items = [
      title('ok', { score: 6.4 }),
      title('show', { type: 'show', score: 8.7 }),
      title('ran', { score: 8.2 }),
      title('unrated', { score: 0 }),
    ];
    expect(pickDiscoverItems(items).map((i) => i.id)).toEqual(['show', 'ran', 'ok', 'unrated']);
  });

  it('breaks ties with the newest release', () => {
    const items = [
      title('old', { score: 7, year: 1985, releaseDate: '1985-06-01' }),
      title('new', { score: 7, year: 2026, releaseDate: '2026-03-10' }),
    ];
    expect(pickDiscoverItems(items).map((i) => i.id)).toEqual(['new', 'old']);
  });

  it('leaves out titles already watched', () => {
    const items = [title('seen', { score: 9, watched: true }), title('new', { score: 5 })];
    expect(pickDiscoverItems(items).map((i) => i.id)).toEqual(['new']);
  });
});
