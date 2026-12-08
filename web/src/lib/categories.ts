import type { MediaItem, MediaType } from '@/api/types';

/**
 * Categories = genres, shared by movies and series (the server already merges the TMDB
 * series genres into the movie ones), mixed with the themes the server reads from the TMDB
 * keywords (Samurai, Superheroes…). Rules from the Kite frame "Categories — Rules":
 * sorted by number of titles (largest first, ties by name), empty genres hidden, and the
 * poster of a card is the best rated title of the genre (ties: most recently added).
 * One poster per card: in display order, each card takes its best rated title that has a
 * poster and is not already on an earlier card, so the same film doesn't show up three times.
 */

/** One colour per genre (Kite "1.6 Categories — All"). */
const GENRE_COLORS: Record<string, string> = {
  action: '#B4471A',
  adventure: '#2F6B3A',
  animation: '#B04A86',
  comedy: '#B7862A',
  crime: '#3F4651',
  documentary: '#5E6B34',
  drama: '#8E2440',
  family: '#C0632E',
  fantasy: '#6A3E9A',
  history: '#7A5A2B',
  horror: '#5C1A1A',
  kids: '#23866A',
  music: '#A83A64',
  mystery: '#2E4A6B',
  news: '#2E5E8E',
  reality: '#9E4878',
  romance: '#C2416B',
  'science fiction': '#17697A',
  soap: '#8F4456',
  talk: '#6A6534',
  thriller: '#3B3A8F',
  'tv movie': '#4A4F7A',
  war: '#4E5A34',
  western: '#8F5526',
  // Themes read from the TMDB keywords (server `genres::THEMES`); not in Kite, picked apart
  // from the genre colours.
  samurai: '#9A2B2B',
  superheroes: '#2B4FA0',
  'true story': '#6B5B45',
  space: '#1E2F6B',
  dystopia: '#55504A',
  anime: '#7E4BB8',
};

/** Colours for a genre outside the TMDB list (a local .nfo can name anything). */
const FALLBACK_COLORS = ['#3F4651', '#2E4A6B', '#4A4F7A', '#5E6B34', '#7A5A2B', '#8F4456'];

export function genreColor(name: string): string {
  const key = name.trim().toLowerCase();
  const known = GENRE_COLORS[key];
  if (known) return known;
  let hash = 0;
  for (const ch of key) hash = (hash * 31 + ch.codePointAt(0)!) >>> 0;
  return FALLBACK_COLORS[hash % FALLBACK_COLORS.length];
}

/** URL form of a genre name: "Science Fiction" → "science-fiction". */
export function genreSlug(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .normalize('NFC')
    .replace(/[^\p{L}\p{M}\p{N}]+/gu, '-')
    .replace(/^-+|-+$/g, '');
}

export interface Category {
  name: string;
  slug: string;
  color: string;
  movieCount: number;
  showCount: number;
  /** Movies + series. */
  total: number;
  /**
   * Card poster: best rated title of the genre (ties: most recently added) that has a poster
   * and is not already used by an earlier card of the same list.
   */
  top: MediaItem;
}

/** Better card poster first: higher rating, then most recently added. */
function compareForPoster(a: MediaItem, b: MediaItem): number {
  return b.score - a.score || b.addedAt.localeCompare(a.addedAt) || a.id.localeCompare(b.id);
}

/** Titles of one genre (compared by slug, so letter case and accents don't matter). */
export function itemsInCategory(items: MediaItem[], slug: string): MediaItem[] {
  return items.filter((item) => item.genres.some((genre) => genreSlug(genre) === slug));
}

/**
 * The categories of `items`, largest first (ties by name). Pass only movies or only series
 * to count one page's titles. Genres with no title never appear.
 */
export function buildCategories(items: MediaItem[]): Category[] {
  const bySlug = new Map<string, { name: string; titles: MediaItem[] }>();
  for (const item of items) {
    const seen = new Set<string>();
    for (const genre of item.genres) {
      const slug = genreSlug(genre);
      if (!slug || seen.has(slug)) continue;
      seen.add(slug);
      const entry = bySlug.get(slug);
      if (entry) entry.titles.push(item);
      else bySlug.set(slug, { name: genre.trim(), titles: [item] });
    }
  }

  const categories: (Category & { ranked: MediaItem[] })[] = [];
  for (const [slug, { name, titles }] of bySlug) {
    const movieCount = titles.filter((t) => t.type === 'movie').length;
    const ranked = [...titles].sort(compareForPoster);
    categories.push({
      name,
      slug,
      color: genreColor(name),
      movieCount,
      showCount: titles.length - movieCount,
      total: titles.length,
      top: ranked[0],
      ranked,
    });
  }
  categories.sort((a, b) => b.total - a.total || a.name.localeCompare(b.name));

  // In display order, each card takes a poster no earlier card took. Titles without a poster
  // are skipped; when every title is taken, the card falls back to its best one.
  const used = new Set<string>();
  return categories.map(({ ranked, ...category }) => {
    const withPoster = ranked.filter((t) => !!t.posterUrl);
    const top = withPoster.find((t) => !used.has(t.id)) ?? withPoster[0] ?? ranked[0];
    used.add(top.id);
    return { ...category, top };
  });
}

/** The best rated titles of a genre, for the three posters of its page banner. */
export function topCategoryItems(items: MediaItem[], limit = 3): MediaItem[] {
  return [...items].sort(compareForPoster).slice(0, limit);
}

/**
 * Categories that share at least one title with `slug`, largest first like everywhere else.
 * `categories` is the full list (whole library counts).
 */
export function relatedCategories(
  categories: Category[],
  items: MediaItem[],
  slug: string,
  limit = 7,
): Category[] {
  const shared = new Set<string>();
  for (const item of itemsInCategory(items, slug)) {
    for (const genre of item.genres) shared.add(genreSlug(genre));
  }
  shared.delete(slug);
  return categories.filter((category) => shared.has(category.slug)).slice(0, limit);
}

const plural = (count: number, one: string, many: string) =>
  `${count} ${count === 1 ? one : many}`;

/** "31 movies · 14 shows", "6 movies", "1 show". */
export function categoryCountLabel(category: Category): string {
  const parts: string[] = [];
  if (category.movieCount > 0) parts.push(plural(category.movieCount, 'movie', 'movies'));
  if (category.showCount > 0) parts.push(plural(category.showCount, 'series', 'series'));
  return parts.join(' · ');
}

/** "87 titles" (Collections, where movies and series are mixed). */
export function categoryTitlesLabel(category: Category): string {
  return plural(category.total, 'title', 'titles');
}

export type CategoryTab = 'movies' | 'shows' | 'unwatched';

export function parseCategoryTab(raw: unknown): CategoryTab | undefined {
  return raw === 'movies' || raw === 'shows' || raw === 'unwatched' ? raw : undefined;
}

/** The tab that shows one page's titles: Movies → "movies", TV Shows → "shows". */
export function tabForType(type: MediaType | undefined): CategoryTab | undefined {
  if (type === 'movie') return 'movies';
  if (type === 'show') return 'shows';
  return undefined;
}
