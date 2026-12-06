import { Link } from '@tanstack/react-router';
import { Play } from 'lucide-react';
import { useMemo } from 'react';
import { useCollections, useHomeDiscover, useHomeFeatured, useMediaList } from '@/api/queries';
import type { HeroItem } from '@/api/types';
import { CollectionCard } from '@/components/CollectionCard';
import { HeroCarousel } from '@/components/HeroCarousel';
import { MediaCard } from '@/components/MediaCard';
import { MediaRail } from '@/components/MediaRail';
import { getProgressRatio } from '@/lib/viewModel';

export function HomePage() {
  const { data: media = [], isLoading } = useMediaList();
  const { data: collections = [] } = useCollections();
  const { data: featured = [], isPending: featuredPending } = useHomeFeatured();
  // Best rated titles of the whole library (not only the first page of `media`).
  const { data: discover = [] } = useHomeDiscover();

  // If the carousel request fails or finds nothing, keep a single slide from the catalog.
  const heroItems: HeroItem[] = useMemo(() => {
    if (featured.length > 0) return featured;
    const first =
      media.find((item) => item.featured && !item.watched) ??
      media.find((item) => !item.watched) ??
      media[0];
    return first ? [first] : [];
  }, [featured, media]);
  const hero = heroItems[0];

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
    () => recentlyAdded.filter((item) => item.type === 'movie'),
    [recentlyAdded],
  );

  const newShows = useMemo(
    () => recentlyAdded.filter((item) => item.type === 'show'),
    [recentlyAdded],
  );

  const mediaById = useMemo(() => new Map(media.map((m) => [m.id, m])), [media]);

  if (isLoading && media.length === 0) {
    return (
      <div className="min-h-screen bg-[#0A0A0B]">
        <div className="h-[760px] w-full animate-pulse bg-[#141416]" />
      </div>
    );
  }

  if (!hero) {
    return (
      <div className="flex min-h-screen flex-col items-center justify-center bg-[#0A0A0B] px-6 text-center">
        <div className="flex h-16 w-16 items-center justify-center rounded-[18px] bg-white/[0.05] text-white/50">
          <Play className="h-7 w-7" />
        </div>
        <h1 className="mt-5 text-[24px] font-bold tracking-[-0.5px] text-white">
          Your library is empty
        </h1>
        <p className="mt-2 max-w-[420px] text-[14px] leading-relaxed text-white/52">
          Add a folder with your movies and shows to get started.
        </p>
        <Link
          to="/settings"
          className="mt-6 flex h-10 items-center rounded-full bg-white px-5 text-[14px] font-semibold text-[#0A0A0B] transition hover:bg-white/90"
        >
          Add Folder
        </Link>
      </div>
    );
  }

  return (
    <div className="min-h-screen bg-[#0A0A0B] pb-24">
      {/* Full-bleed hero carousel (760px — Kite 1.2 Home spec) */}
      {featuredPending ? (
        <div className="h-[760px] w-full animate-pulse bg-[#141416]" />
      ) : (
        <HeroCarousel items={heroItems} />
      )}

      {/* Main Content Rails — Exact Kite 1.2 Home Order (full-bleed edge-to-edge scroll) */}
      <div className="relative z-10 -mt-[40px] w-full space-y-12 px-6 md:px-12">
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

        {/* 3. Collections (right after Discover — exact Kite order) */}
        {collections.length > 0 && (
          <section className="w-full">
            <div className="mb-4 flex items-baseline justify-between">
              <div className="flex items-baseline gap-3">
                <h2 className="text-[19px] font-semibold tracking-[-0.02em] text-white">
                  Collections
                </h2>
                <span className="text-[13px] text-white/45">
                  Sagas &amp; directors from your library
                </span>
              </div>
              <Link
                to="/collections"
                className="text-[13px] font-medium text-white/50 transition hover:text-white"
              >
                See All
              </Link>
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
              {collections.slice(0, 4).map((collection) => {
                const colItems = collection.itemIds
                  .map((id) => mediaById.get(id))
                  .filter((m): m is NonNullable<typeof m> => Boolean(m));
                return (
                  <CollectionCard
                    key={collection.id}
                    collection={collection}
                    items={colItems}
                  />
                );
              })}
            </div>
          </section>
        )}

        {/* 4. New Movies */}
        {newMovies.length > 0 && (
          <MediaRail title="New Movies" seeAllTo="/movies">
            {newMovies.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" />
            ))}
          </MediaRail>
        )}

        {/* 5. New TV Shows */}
        {newShows.length > 0 && (
          <MediaRail title="New TV Shows" seeAllTo="/shows">
            {newShows.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" />
            ))}
          </MediaRail>
        )}
      </div>
    </div>
  );
}
