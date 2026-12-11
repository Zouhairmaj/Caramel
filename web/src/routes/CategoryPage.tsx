import { Link, useParams, useSearch } from '@tanstack/react-router';
import { ChevronDown, ServerOff, Shuffle } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { useMediaList } from '@/api/queries';
import type { MediaItem } from '@/api/types';
import { AlertCard } from '@/components/AlertCard';
import { CategoryCard } from '@/components/CategoryCard';
import { PosterGrid } from '@/components/PosterGrid';
import {
  type CategoryTab,
  buildCategories,
  genreColor,
  itemsInCategory,
  relatedCategories,
  topCategoryItems,
} from '@/lib/categories';
import { compareByReleaseDateDesc, getMediaPosterUrl, isItemWatched } from '@/lib/viewModel';

type SortKey = 'recent' | 'title' | 'released' | 'rating' | 'shuffle';

const SORT_LABELS: Record<Exclude<SortKey, 'shuffle'>, string> = {
  recent: 'Recently Added',
  title: 'Title A–Z',
  released: 'Release Date',
  rating: 'Top Rated',
};

/**
 * Tilt and place of the five banner posters, back to front (Kite "1.7 Category"). The two
 * leftmost (`wide`) only show on wide screens, where they stay clear of the title.
 */
const HERO_POSTERS = [
  { right: 760, top: -30, rotate: -10, wide: true },
  { right: 570, top: 20, rotate: 4, wide: true },
  { right: 380, top: -40, rotate: -8 },
  { right: 190, top: 10, rotate: 5 },
  { right: 0, top: -60, rotate: 12 },
];

/** Fisher–Yates with a small seeded generator, so a shuffle stays put until the next one. */
function shuffled<T>(list: T[], seed: number): T[] {
  const out = [...list];
  let state = seed >>> 0 || 1;
  for (let i = out.length - 1; i > 0; i--) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    const j = state % (i + 1);
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** One category (Kite "1.7 Category — Drama"): colour banner, tabs, sort, grid, related. */
export function CategoryPage() {
  const { slug } = useParams({ strict: false }) as { slug: string };
  const { tab } = useSearch({ strict: false }) as { tab?: CategoryTab };
  const { data: media = [], isPending, isError } = useMediaList();
  const [sortBy, setSortBy] = useState<SortKey>('recent');
  const [seed, setSeed] = useState(1);

  // Another category starts from the default order.
  useEffect(() => setSortBy('recent'), [slug]);

  const categories = useMemo(() => buildCategories(media), [media]);
  const category = categories.find((c) => c.slug === slug);
  const items = useMemo(() => itemsInCategory(media, slug), [media, slug]);
  const related = useMemo(
    () => relatedCategories(categories, media, slug),
    [categories, media, slug],
  );
  // The three best rated keep the always visible places; the 4th and 5th go to the wide-only ones.
  const heroPosters = useMemo(() => {
    const top = topCategoryItems(
      items.filter((item) => getMediaPosterUrl(item)),
      HERO_POSTERS.length,
    );
    return [...top.slice(3), ...top.slice(0, 3)];
  }, [items]);

  const movies = useMemo(() => items.filter((i) => i.type === 'movie'), [items]);
  const shows = useMemo(() => items.filter((i) => i.type === 'show'), [items]);
  const unwatched = useMemo(() => items.filter((i) => !isItemWatched(i)), [items]);

  const shown = useMemo(() => {
    const base: MediaItem[] =
      tab === 'movies' ? movies : tab === 'shows' ? shows : tab === 'unwatched' ? unwatched : items;
    if (sortBy === 'shuffle') return shuffled(base, seed);
    return [...base].sort((a, b) => {
      if (sortBy === 'title') return a.title.localeCompare(b.title);
      if (sortBy === 'released') return compareByReleaseDateDesc(a, b);
      if (sortBy === 'rating') return b.score - a.score;
      return b.addedAt.localeCompare(a.addedAt);
    });
  }, [tab, movies, shows, unwatched, items, sortBy, seed]);

  if (!category) {
    return (
      <div className="flex min-h-screen flex-col items-center justify-center gap-4 bg-[#141110] px-6 text-center">
        {!isPending && (
          <>
            {isError ? (
              <AlertCard icon={ServerOff} title="Can’t reach Caramel" className="w-full max-w-[360px]">
                The server isn’t answering. Check that it’s running, then reload the page.
              </AlertCard>
            ) : (
              <p className="text-[18px] font-semibold text-white">Category not found</p>
            )}
            <Link
              to="/categories"
              className="h-10 rounded-full border border-white/12 px-5 text-[13px] leading-10 font-medium text-white/80 hover:bg-white/10"
            >
              All Categories
            </Link>
          </>
        )}
      </div>
    );
  }

  const color = genreColor(category.name);
  const scope =
    category.movieCount > 0 && category.showCount > 0
      ? 'Movies & Series'
      : category.movieCount > 0
        ? 'Movies'
        : 'Series';
  const summary = [
    plural(items.length, 'title', 'titles'),
    movies.length > 0 ? plural(movies.length, 'movie', 'movies') : null,
    shows.length > 0 ? plural(shows.length, 'series', 'series') : null,
    `${unwatched.length} unwatched`,
  ]
    .filter(Boolean)
    .join(' · ');

  const tabs: { key: CategoryTab | undefined; label: string; count: number }[] = [
    { key: undefined, label: 'All', count: items.length },
    { key: 'movies', label: 'Movies', count: movies.length },
    { key: 'shows', label: 'Series', count: shows.length },
    { key: 'unwatched', label: 'Unwatched', count: unwatched.length },
  ];

  return (
    <div className="min-h-screen bg-[#141110] pb-[72px]">
      {/* Colour banner: the genre colour and its five best rated posters, tinted. */}
      <section
        className="relative flex h-[400px] w-full flex-col justify-end overflow-hidden px-4 pb-10 md:px-12"
        style={{ backgroundColor: color }}
      >
        <div className="pointer-events-none absolute inset-0 hidden md:block" aria-hidden="true">
          {heroPosters.map((item, i) => {
            const place = HERO_POSTERS[HERO_POSTERS.length - heroPosters.length + i];
            return (
              <div
                key={item.id}
                className={`absolute h-[360px] w-[240px] drop-shadow-[0_20px_50px_rgba(0,0,0,0.55)] ${
                  'wide' in place ? 'hidden 2xl:block' : ''
                }`}
                style={{
                  right: place.right,
                  top: place.top,
                  transform: `rotate(${place.rotate}deg)`,
                }}
              >
                {/* Opaque frame in the genre colour: a poster never shows through another. */}
                <div
                  className="squircle squircle-landscape relative isolate h-full w-full overflow-hidden"
                  style={{ backgroundColor: color }}
                >
                  <img
                    src={getMediaPosterUrl(item)}
                    alt=""
                    decoding="async"
                    onError={(e) => {
                      e.currentTarget.style.display = 'none';
                    }}
                    className="absolute inset-0 h-full w-full object-cover opacity-50 mix-blend-luminosity"
                  />
                </div>
              </div>
            );
          })}
        </div>
        <div
          className="pointer-events-none absolute inset-0"
          style={{
            backgroundImage: `linear-gradient(90deg, ${color}F2 30%, ${color}00 75%)`,
          }}
        />
        <div className="pointer-events-none absolute inset-x-0 bottom-0 h-[200px] bg-[linear-gradient(180deg,rgba(20,17,16,0)_0%,#141110_100%)]" />

        <div className="relative flex flex-col gap-2.5">
          <p className="text-[13px] font-semibold text-white/65">
            <Link to="/categories" className="transition hover:text-white">
              Categories
            </Link>{' '}
            / {scope}
          </p>
          <h1 className="text-[44px] leading-none font-extrabold tracking-[-0.03em] text-white md:text-[64px]">
            {category.name}
          </h1>
          <p className="text-[15px] text-white/75">{summary}</p>
        </div>
      </section>

      <div className="w-full px-4 pt-2 md:px-12">
        <div className="mb-6 flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap gap-2">
            {tabs.map(({ key, label, count }) => {
              const active = tab === key;
              return (
                <Link
                  key={label}
                  to="/categories/$slug"
                  params={{ slug }}
                  search={key ? { tab: key } : {}}
                  replace
                  resetScroll={false}
                  className={`flex h-9 items-center gap-2 rounded-[18px] border px-4 text-[14px] font-semibold whitespace-nowrap transition ${
                    active
                      ? 'border-white bg-white text-[#141110]'
                      : 'border-white/10 bg-white/[0.06] text-white hover:bg-white/[0.1]'
                  }`}
                >
                  {label}
                  <span className={`font-medium ${active ? 'text-[#141110]/55' : 'text-white/45'}`}>
                    {count}
                  </span>
                </Link>
              );
            })}
          </div>

          <div className="flex items-center gap-3">
            <label className="relative flex h-9 items-center rounded-[18px] border border-white/10 bg-white/[0.06] pr-9 pl-4 text-[14px] font-semibold whitespace-nowrap text-white transition focus-within:shadow-[0_0_0_2px_rgba(226,91,19,0.7)] hover:bg-white/[0.1]">
              <span>
                Sort: {sortBy === 'shuffle' ? 'Shuffled' : SORT_LABELS[sortBy]}
              </span>
              <select
                value={sortBy === 'shuffle' ? '' : sortBy}
                onChange={(e) => setSortBy(e.target.value as SortKey)}
                aria-label="Sort order"
                className="absolute inset-0 cursor-pointer appearance-none opacity-0"
              >
                {sortBy === 'shuffle' && (
                  <option value="" disabled>
                    Shuffled
                  </option>
                )}
                {(Object.keys(SORT_LABELS) as (keyof typeof SORT_LABELS)[]).map((key) => (
                  <option key={key} value={key} className="bg-[#1E1916] text-white">
                    {SORT_LABELS[key]}
                  </option>
                ))}
              </select>
              <ChevronDown className="pointer-events-none absolute right-3.5 h-4 w-4 text-white/60" />
            </label>
            <button
              type="button"
              onClick={() => {
                setSeed(Math.floor(Math.random() * 0xffffffff) + 1);
                setSortBy('shuffle');
              }}
              className="flex h-9 items-center gap-2 rounded-[18px] border border-white/10 bg-white/[0.06] px-3 text-[14px] font-semibold whitespace-nowrap text-white transition hover:bg-white/[0.1]"
            >
              <Shuffle className="h-4 w-4" />
              Shuffle
            </button>
          </div>
        </div>

        {shown.length === 0 ? (
          <div className="py-16 text-center">
            <p className="text-[16px] font-semibold text-white">Nothing here</p>
            <p className="mt-1 text-[13px] text-white/48">
              No {category.name} title matches this tab.
            </p>
          </div>
        ) : (
          <PosterGrid items={shown} />
        )}

        {related.length > 0 && (
          <section className="mt-12">
            <h2 className="mb-4 text-[18px] font-semibold text-white">Related Categories</h2>
            <div className="grid grid-cols-3 gap-x-3 gap-y-5 sm:gap-4 md:grid-cols-5 lg:grid-cols-7">
              {related.map((other) => (
                <CategoryCard key={other.slug} category={other} fluid />
              ))}
            </div>
          </section>
        )}
      </div>
    </div>
  );
}
