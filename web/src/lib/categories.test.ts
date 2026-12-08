import { describe, expect, it } from 'vitest';
import { MOCK_MEDIA } from '@/api/mockData';
import type { MediaItem } from '@/api/types';
import {
  buildCategories,
  categoryCountLabel,
  categoryTitlesLabel,
  genreColor,
  genreSlug,
  itemsInCategory,
  parseCategoryTab,
  relatedCategories,
  topCategoryItems,
} from './categories';

const base = MOCK_MEDIA.find((m) => m.type === 'movie')!;
const title = (id: string, genres: string[], extra: Partial<MediaItem> = {}): MediaItem => ({
  ...base,
  id,
  title: id,
  genres,
  score: 7,
  addedAt: '2026-01-01',
  watched: false,
  ...extra,
});

describe('buildCategories', () => {
  const items = [
    title('m1', ['Drama', 'Science Fiction']),
    title('m2', ['Drama']),
    title('s1', ['Drama', 'Crime'], { type: 'show' }),
    title('s2', ['Crime'], { type: 'show' }),
    title('m3', ['Action']),
    title('none', []),
  ];

  it('sorts by number of titles, largest first, ties by name', () => {
    expect(buildCategories(items).map((c) => [c.name, c.total])).toEqual([
      ['Drama', 3],
      ['Crime', 2],
      ['Action', 1],
      ['Science Fiction', 1],
    ]);
  });

  it('counts movies and series apart, and only the titles it is given', () => {
    const drama = buildCategories(items).find((c) => c.slug === 'drama')!;
    expect([drama.movieCount, drama.showCount]).toEqual([2, 1]);
    expect(categoryCountLabel(drama)).toBe('2 movies · 1 series');
    expect(categoryTitlesLabel(drama)).toBe('3 titles');

    // A Movies page passes only movies: series are not counted, series-only genres vanish.
    const movies = buildCategories(items.filter((i) => i.type === 'movie'));
    expect(movies.map((c) => c.name)).toEqual(['Drama', 'Action', 'Science Fiction']);
    expect(categoryCountLabel(movies[0])).toBe('2 movies');
  });

  it('hides genres without titles and counts a repeated genre once', () => {
    const cats = buildCategories([title('a', ['Drama', 'drama', ' Drama ', ''])]);
    expect(cats.map((c) => [c.name, c.total])).toEqual([['Drama', 1]]);
    expect(buildCategories([])).toEqual([]);
  });

  it('uses the best rated title as the card poster, most recently added on a tie', () => {
    const cats = buildCategories([
      title('low', ['War'], { score: 6.1, addedAt: '2026-06-01' }),
      title('old-best', ['War'], { score: 8.4, addedAt: '2025-01-01' }),
      title('new-best', ['War'], { score: 8.4, addedAt: '2026-03-01' }),
    ]);
    expect(cats[0].top.id).toBe('new-best');
  });

  it('gives each card a different poster, in display order', () => {
    const poster = { posterUrl: '/p.jpg' };
    const cats = buildCategories([
      title('harakiri', ['Drama', 'Action', 'Samurai'], { score: 9.3, ...poster }),
      title('drama-2', ['Drama'], { score: 8, ...poster }),
      title('action-2', ['Action'], { score: 7.5, ...poster }),
      title('action-3', ['Action'], { score: 7, ...poster }),
      title('drama-3', ['Drama'], { score: 6, ...poster }),
    ]);
    expect(cats.map((c) => [c.name, c.top.id])).toEqual([
      ['Action', 'harakiri'],
      ['Drama', 'drama-2'],
      // Samurai has nothing left: it falls back to its best title.
      ['Samurai', 'harakiri'],
    ]);
  });

  it('skips titles without a poster', () => {
    const cats = buildCategories([
      title('no-art', ['War'], { score: 9, posterUrl: undefined }),
      title('art', ['War'], { score: 6, posterUrl: '/p.jpg' }),
    ]);
    expect(cats[0].top.id).toBe('art');
    // No poster at all: still the best rated.
    expect(buildCategories([title('x', ['War'], { posterUrl: undefined })])[0].top.id).toBe('x');
  });
});

describe('category helpers', () => {
  it('gives each TMDB genre its colour and any other genre a stable one', () => {
    expect(genreColor('Drama')).toBe('#8E2440');
    expect(genreColor('science fiction')).toBe('#17697A');
    expect(genreColor('Anime')).toBe(genreColor(' anime '));
    expect(genreColor('Anime')).toMatch(/^#[0-9A-F]{6}$/);
    expect(genreColor('Samurai')).toBe('#9A2B2B');
  });

  it('builds URL slugs', () => {
    expect(genreSlug('Science Fiction')).toBe('science-fiction');
    expect(genreSlug('TV Movie')).toBe('tv-movie');
    expect(genreSlug(' Comédie ')).toBe('comedie');
    expect(genreSlug('Sci-Fi & Fantasy')).toBe('sci-fi-fantasy');
    expect(genreSlug('Драма')).toBe('драма');
    expect(genreSlug('ドラマ')).toBe('ドラマ');
  });

  it('finds the titles of a category and its three best posters', () => {
    const items = [
      title('a', ['Drama'], { score: 5 }),
      title('b', ['drama'], { score: 9 }),
      title('c', ['Action'], { score: 9.5 }),
      title('d', ['Drama'], { score: 7 }),
      title('e', ['Drama'], { score: 8 }),
    ];
    const drama = itemsInCategory(items, 'drama');
    expect(drama.map((i) => i.id)).toEqual(['a', 'b', 'd', 'e']);
    expect(topCategoryItems(drama).map((i) => i.id)).toEqual(['b', 'e', 'd']);
  });

  it('relates categories that share a title, largest first', () => {
    const items = [
      title('1', ['Drama', 'War']),
      title('2', ['Drama', 'Crime']),
      title('3', ['Crime']),
      title('4', ['Comedy']),
      title('5', ['Comedy']),
      title('6', ['Comedy']),
    ];
    const related = relatedCategories(buildCategories(items), items, 'drama');
    expect(related.map((c) => c.name)).toEqual(['Crime', 'War']);
  });

  it('accepts only known tabs', () => {
    expect(parseCategoryTab('movies')).toBe('movies');
    expect(parseCategoryTab('unwatched')).toBe('unwatched');
    expect(parseCategoryTab('all')).toBeUndefined();
    expect(parseCategoryTab(3)).toBeUndefined();
  });
});
