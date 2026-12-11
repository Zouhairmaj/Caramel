import { Link } from '@tanstack/react-router';
import { Play } from 'lucide-react';
import { useMemo } from 'react';
import {
  useCollections,
  useHomeDiscover,
  useHomeFeatured,
  useMediaItem,
  useMediaList,
} from '@/api/queries';
import type { HeroItem } from '@/api/types';
import { CategoryRail } from '@/components/CategoryRail';
import { CollectionCard } from '@/components/CollectionCard';
import { HeroCarousel } from '@/components/HeroCarousel';
import { MediaCard } from '@/components/MediaCard';
import { MediaRail } from '@/components/MediaRail';
import { buildCategories } from '@/lib/categories';
import { getProgressRatio } from '@/lib/viewModel';

/** Cards drawn in one row of the home page. "See All" opens the whole list. */
const RAIL_LIMIT = 24;

export function HomePage() {
  const { data: media = [], isLoading } = useMediaList();
  const { data: collections = [] } = useCollections();
  const { data: featured = [], isPending: featuredPending } = useHomeFeatured();
  // Best rated titles of the whole library (not only the first page of `media`).
  const { data: discover = [] } = useHomeDiscover();

  // If the carousel request fails or finds nothing, keep a single slide from the catalog.
  const fallbackHero = useMemo(
    () =>
      featured.length > 0
        ? undefined
        : (media.find((item) => item.featured && !item.watched) ??
          media.find((item) => !item.watched) ??
          media[0]),
    [featured, media],
  );
  // The catalog holds cards only: the slide's synopsis and languages come with the title's
  // full record, so the slide waits for it instead of showing an empty one first.
  const { data: fallbackHeroFull, isError: fallbackHeroFailed } = useMediaItem(
    fallbackHero?.id ?? '',
    Boolean(fallbackHero) && !featuredPending,
  );
  const heroItems: HeroItem[] = useMemo(() => {
    if (featured.length > 0) return featured;
    if (fallbackHeroFull) return [fallbackHeroFull];
    // The full record could not be read: the card is better than no slide.
    return fallbackHero && fallbackHeroFailed ? [fallbackHero] : [];
  }, [featured, fallbackHero, fallbackHeroFull, fallbackHeroFailed]);
  const hero = heroItems[0];
  const heroPending =
    featuredPending ||
    (featured.length === 0 && Boolean(fallbackHero) && !fallbackHeroFull && !fallbackHeroFailed);

  const continueWatching = useMemo(
    () =>
      media
        .filter((item) => {
          const r = getProgressRatio(item);
          return r > 0.02 && r < 0.94;
        })
        .sort((a, b) => (b.progressSeconds ?? 0) - (a.progressSeconds ?? 0)),
    [media],
  );

  const recentlyAdded = useMemo(
    () => [...media].sort((a, b) => b.addedAt.localeCompare(a.addedAt)),
    [media],
  );

  const newMovies = useMemo(
    () => recentlyAdded.filter((item) => item.type === 'movie').slice(0, RAIL_LIMIT),
    [recentlyAdded],
  );

  const newShows = useMemo(
    () => recentlyAdded.filter((item) => item.type === 'show').slice(0, RAIL_LIMIT),
    [recentlyAdded],
  );

  const categories = useMemo(() => buildCategories(media), [media]);

  const mediaById = useMemo(() => new Map(media.map((m) => [m.id, m])), [media]);

  if (isLoading && media.length === 0) {
    return (
      <div className="min-h-screen bg-[#141110]">
        <div className="h-[760px] w-full animate-pulse bg-[#1E1916]" />
      </div>
    );
  }

  if (!hero && !heroPending) {
    return (
      <div className="flex min-h-screen flex-col items-center justify-center bg-[#141110] px-6 text-center">
        <div className="flex h-16 w-16 items-center justify-center rounded-[18px] bg-white/[0.05] text-white/50">
          <Play className="h-7 w-7" />
        </div>
        <h1 className="mt-5 text-[24px] font-bold tracking-[-0.5px] text-white">
          Your library is empty
        </h1>
        <p className="mt-2 max-w-[420px] text-[14px] leading-relaxed text-white/52">
          Add a folder with your movies and series to get started.
        </p>
        <Link
          to="/settings"
          className="mt-6 flex h-10 items-center rounded-full bg-white px-5 text-[14px] font-semibold text-[#141110] transition hover:bg-white/90"
        >
          Add Folder
        </Link>
      </div>
    );
  }

  return (
    <div className="min-h-screen bg-[#141110] pb-24">
      {/* Full-bleed hero carousel (760px — Kite 1.2 Home spec) */}
      {heroPending ? (
        <div className="h-[760px] w-full animate-pulse bg-[#1E1916]" />
      ) : (
        <HeroCarousel items={heroItems} />
      )}

      {/* Main Content Rails — Exact Kite 1.2 Home Order (full-bleed edge-to-edge scroll) */}
      <div className="relative z-10 -mt-[40px] w-full space-y-12 px-4 md:px-12">
        {/* 1. Continue Watching */}
        {continueWatching.length > 0 && (
          <MediaRail title="Continue Watching" seeAllTo="/movies">
            {continueWatching.map((item) => (
              <MediaCard key={item.id} item={item} variant="landscape" />
            ))}
          </MediaRail>
        )}

        {/* 2. Discover: best rated titles not watched yet (movies + series) */}
        {discover.length > 0 && (
          <MediaRail title="Discover" seeAllTo="/movies">
            {discover.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" />
            ))}
          </MediaRail>
        )}

        {/* 3. Categories: genres of the library, movies and series mixed, largest first, one scrolling row */}
        <CategoryRail categories={categories} subtitle="Genres from your library" label="titles" layout="row" />

        {/* 4. New Movies */}
        {newMovies.length > 0 && (
          <MediaRail title="New Movies" seeAllTo="/movies">
            {newMovies.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" />
            ))}
          </MediaRail>
        )}

        {/* 5. New Series */}
        {newShows.length > 0 && (
          <MediaRail title="New Series" seeAllTo="/shows">
            {newShows.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" />
            ))}
          </MediaRail>
        )}

        {/* 6. Collections, last (Kite 1.2 Home).
            Each card is exactly two posters wide (2 × 168px + 16px gap) so its
            edges line up with the poster rails above and below. */}
        {collections.length > 0 && (
          <MediaRail
            title="Collections"
            subtitle="Sagas & directors from your library"
            seeAllTo="/collections"
          >
            {collections.slice(0, RAIL_LIMIT).map((collection) => {
              const colItems = collection.itemIds
                .map((id) => mediaById.get(id))
                .filter((m): m is NonNullable<typeof m> => Boolean(m));
              return (
                <div key={collection.id} className="w-[352px] shrink-0">
                  <CollectionCard collection={collection} items={colItems} />
                </div>
              );
            })}
          </MediaRail>
        )}
      </div>
    </div>
  );
}
