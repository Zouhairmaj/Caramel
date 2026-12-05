import { Link } from '@tanstack/react-router';
import { Check, Info, Play, Plus } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import { formatRemaining, formatRuntime } from '@/api/types';
import { CollectionCard } from '@/components/CollectionCard';
import { FormatStrip, RatingsStrip } from '@/components/FormatLogos';
import { MediaArtwork } from '@/components/MediaArtwork';
import { MediaCard } from '@/components/MediaCard';
import { MediaRail } from '@/components/MediaRail';
import { getMediaBackdropUrl, getProgressRatio, getRatings } from '@/lib/viewModel';

export function HomePage() {
  const { data: media = [], isLoading } = useMediaList();
  const { data: collections = [] } = useCollections();
  const [inMyList, setInMyList] = useState(false);

  const hero = useMemo(() => {
    if (media.length === 0) return undefined;
    return media.find((item) => item.featured) ?? media[0];
  }, [media]);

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

  const heroRatings = getRatings(hero);
  const heroRatio = getProgressRatio(hero);
  const heroHasProgress = heroRatio > 0.02 && heroRatio < 0.94;
  const heroActiveEp = hero.episodes?.find(
    (ep) => ep.progressSeconds && ep.progressSeconds < ep.durationSeconds * 0.92,
  );

  const heroEyebrow =
    hero.type === 'show'
      ? `Series · ${hero.seasonCount ?? 1} ${(hero.seasonCount ?? 1) === 1 ? 'season' : 'seasons'} · ${hero.year}`
      : `Movie · ${hero.year} · ${formatRuntime(hero.runtimeMinutes)}`;

  const heroProgressLabel = heroActiveEp
    ? `S${heroActiveEp.seasonNumber} · E${heroActiveEp.episodeNumber} — ${heroActiveEp.title} · ${formatRemaining(
        heroActiveEp.durationSeconds,
        heroActiveEp.progressSeconds ?? 0,
      )}`
    : hero.progressSeconds
      ? formatRemaining(hero.durationSeconds, hero.progressSeconds)
      : undefined;

  return (
    <div className="min-h-screen bg-[#0A0A0B] pb-24">
      {/* Full-bleed Hero (760px — exact Kite 1.2 Home spec) */}
      <section className="relative h-[760px] w-full overflow-hidden">
        <div className="absolute inset-0">
          <MediaArtwork
            src={getMediaBackdropUrl(hero)}
            alt={hero.title}
            art={hero.art}
            variant="backdrop"
            objectPosition="center 25%"
          />
        </div>
        <div className="kite-veil-left pointer-events-none absolute inset-0" />
        <div className="kite-veil-bottom pointer-events-none absolute inset-0" />

        <div className="relative mx-auto h-full w-full max-w-[1440px] px-6 md:px-12">
          <div className="flex max-w-[600px] flex-col items-start pt-[150px]">
            <p className="text-[12px] font-semibold tracking-[0.12em] text-white/70 uppercase">
              {heroEyebrow}
            </p>

            <h1 className="mt-[18px] text-[52px] leading-[1.03] font-extrabold tracking-[-0.04em] text-white sm:text-[64px]">
              {hero.title}
            </h1>

            <div className="mt-[26px]">
              <RatingsStrip {...heroRatings} />
            </div>

            <div className="mt-4">
              <FormatStrip
                resolution={hero.specs.resolution}
                hdr={hero.specs.hdr}
                audio={hero.specs.audioFormat}
                extraText={
                  hero.audioTracks[0]?.language
                    ? `${hero.audioTracks[0].language} · CC`
                    : 'English · CC'
                }
              />
            </div>

            <p className="mt-[18px] line-clamp-3 max-w-[520px] text-[16px] leading-[1.55] text-white/78">
              {hero.synopsis}
            </p>

            {heroHasProgress && heroProgressLabel && (
              <div className="mt-[22px] flex items-center gap-3">
                <div className="h-1 w-[180px] overflow-hidden rounded-[2px] bg-white/22">
                  <div
                    className="h-full rounded-[2px] bg-[#F0A04B]"
                    style={{ width: `${Math.max(5, Math.round(heroRatio * 100))}%` }}
                  />
                </div>
                <span className="text-[13px] text-white/60">{heroProgressLabel}</span>
              </div>
            )}

            <div className="mt-6 flex items-center gap-3">
              <Link
                to="/play/$id"
                params={{ id: hero.id }}
                search={heroActiveEp ? { episode: heroActiveEp.id } : {}}
                className="flex h-[46px] items-center gap-2.5 rounded-[23px] bg-white px-6 text-[15px] font-semibold text-[#0A0A0B] transition hover:bg-white/92"
              >
                <Play className="h-[17px] w-[17px] fill-current" />
                <span>{heroHasProgress ? 'Resume' : 'Play'}</span>
              </Link>

              <Link
                to="/media/$id"
                params={{ id: hero.id }}
                className="kite-glass-btn flex h-[46px] items-center gap-2 rounded-[23px] px-5 text-[15px] font-semibold text-white transition"
              >
                <Info className="h-[17px] w-[17px]" strokeWidth={1.9} />
                <span>More Info</span>
              </Link>

              <button
                type="button"
                onClick={() => setInMyList((v) => !v)}
                aria-label={inMyList ? 'Remove from My List' : 'Add to My List'}
                className={`kite-glass-btn flex h-[46px] w-[46px] items-center justify-center rounded-full transition ${
                  inMyList ? 'border-[#F0A04B]/60 text-[#F0A04B]' : 'text-white'
                }`}
              >
                {inMyList ? <Check className="h-5 w-5" /> : <Plus className="h-5 w-5" />}
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* Main Content Rails — Exact Kite 1.2 Home Order */}
      <div className="relative z-10 mx-auto -mt-[40px] w-full max-w-[1440px] space-y-12 px-6 md:px-12">
        {/* 1. Continue Watching */}
        {continueWatching.length > 0 && (
          <MediaRail title="Continue Watching" seeAllTo="/movies">
            {continueWatching.map((item) => (
              <MediaCard key={item.id} item={item} variant="landscape" />
            ))}
          </MediaRail>
        )}

        {/* 2. Recently Added */}
        {recentlyAdded.length > 0 && (
          <MediaRail title="Recently Added" seeAllTo="/movies">
            {recentlyAdded.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" />
            ))}
          </MediaRail>
        )}

        {/* 3. Collections (right after Recently Added — exact Kite order) */}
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
