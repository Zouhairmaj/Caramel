import { Link } from '@tanstack/react-router';
import { ChevronRight, Info, Play, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import { formatRuntime, type Collection } from '@/api/types';
import { MediaArtwork } from '@/components/MediaArtwork';
import { CollectionCard, ContinueWatchingCard, PosterCard } from '@/components/MediaCard';
import { MediaRail } from '@/components/MediaRail';
import { TechBadge } from '@/components/TechBadge';

export function HomePage() {
  const { data: media = [] } = useMediaList();
  const { data: collections = [] } = useCollections();
  const [activeCollection, setActiveCollection] = useState<Collection | null>(null);
  const lastFocusedRef = useRef<HTMLElement | null>(null);
  const closeButtonRef = useRef<HTMLButtonElement>(null);

  const openCollection = (collection: Collection) => {
    if (document.activeElement instanceof HTMLElement) {
      lastFocusedRef.current = document.activeElement;
    }
    setActiveCollection(collection);
  };

  const closeCollection = () => {
    setActiveCollection(null);
    window.requestAnimationFrame(() => {
      lastFocusedRef.current?.focus();
    });
  };

  useEffect(() => {
    if (!activeCollection) return;
    closeButtonRef.current?.focus();

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeCollection();
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [activeCollection]);

  const heroItem = useMemo(
    () => media.find((item) => item.featured) ?? media[0],
    [media],
  );

  const continueWatching = useMemo(
    () =>
      media.filter(
        (item) =>
          typeof item.progressSeconds === 'number' &&
          item.progressSeconds > 0 &&
          item.progressSeconds < item.durationSeconds - 60,
      ),
    [media],
  );

  const recentlyAdded = useMemo(
    () =>
      [...media].sort(
        (a, b) => new Date(b.addedAt).getTime() - new Date(a.addedAt).getTime(),
      ),
    [media],
  );

  const activeCollectionItems = useMemo(() => {
    if (!activeCollection) return [];
    const ids = new Set(activeCollection.itemIds);
    return media.filter((item) => ids.has(item.id));
  }, [activeCollection, media]);

  return (
    <div className="min-h-screen bg-[#0A0A0B] pb-24">
      {/* Full-bleed Cinema Hero */}
      {heroItem && (
        <section className="relative h-[78vh] min-h-[540px] max-h-[820px] w-full overflow-hidden">
          <div className="absolute inset-0">
            <MediaArtwork
              src={heroItem.backdropUrl}
              alt={heroItem.title}
              art={heroItem.art}
              variant="backdrop"
              className="scale-[1.01]"
            />
          </div>

          {/* Subtle Apple TV+ / Infuse bottom & left cinema vignettes */}
          <div className="absolute inset-0 bg-gradient-to-t from-[#0A0A0B] via-[#0A0A0B]/35 to-black/30" />
          <div className="absolute inset-0 bg-gradient-to-r from-[#0A0A0B]/90 via-[#0A0A0B]/40 to-transparent" />

          <div className="relative mx-auto flex h-full max-w-[1600px] flex-col justify-end px-6 pb-14 sm:px-10 lg:px-14">
            <div className="max-w-2xl">
              <p className="text-xs font-medium tracking-[0.2em] text-white/60 uppercase">
                Featured in Your Library
              </p>

              <h1 className="mt-2.5 text-4xl font-semibold tracking-tight text-white sm:text-6xl">
                {heroItem.title}
              </h1>

              {/* Metadata line */}
              <div className="mt-3.5 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-sm text-white/70">
                <span>{heroItem.year}</span>
                <span className="text-white/30">·</span>
                <span>{formatRuntime(heroItem.runtimeMinutes)}</span>
                <span className="text-white/30">·</span>
                <span>{heroItem.rating}</span>
                <span className="text-white/30">·</span>
                <span>{heroItem.genres.slice(0, 2).join(', ')}</span>
              </div>

              {/* Technical badges */}
              <div className="mt-3.5 flex flex-wrap items-center gap-2">
                <TechBadge label={heroItem.specs.resolution} />
                {heroItem.specs.hdr !== 'SDR' && <TechBadge label={heroItem.specs.hdr} />}
                <TechBadge label={heroItem.specs.audioFormat} />
                {heroItem.specs.directPlay && <TechBadge label="Direct Play" variant="direct" />}
              </div>

              <p className="mt-4 line-clamp-3 max-w-xl text-sm leading-relaxed text-white/75 sm:text-[15px]">
                {heroItem.synopsis}
              </p>

              {/* Actions */}
              <div className="mt-7 flex flex-wrap items-center gap-3">
                <Link
                  to="/play/$id"
                  params={{ id: heroItem.id }}
                  className="inline-flex items-center gap-2.5 rounded-full bg-white px-7 py-3 text-sm font-semibold text-[#0A0A0B] shadow-[0_8px_28px_rgba(0,0,0,0.45)] transition hover:bg-white/90"
                >
                  <Play className="h-4 w-4 fill-current" />
                  {heroItem.progressSeconds ? 'Resume' : 'Play'}
                </Link>

                <Link
                  to="/media/$id"
                  params={{ id: heroItem.id }}
                  className="inline-flex items-center gap-2 rounded-full border border-white/15 bg-white/[0.08] px-6 py-3 text-sm font-medium text-white backdrop-blur-xl transition hover:border-white/25 hover:bg-white/14"
                >
                  <Info className="h-4 w-4" />
                  Details
                </Link>
              </div>
            </div>
          </div>
        </section>
      )}

      {/* Cinema Rails */}
      <div className="mx-auto mt-2 max-w-[1600px] space-y-12">
        {/* 1. Continue Watching */}
        {continueWatching.length > 0 && (
          <MediaRail title="Continue Watching">
            {continueWatching.map((item) => (
              <ContinueWatchingCard key={item.id} item={item} />
            ))}
          </MediaRail>
        )}

        {/* 2. Recently Added */}
        <MediaRail
          title="Recently Added"
          action={
            <Link
              to="/movies"
              className="inline-flex items-center gap-1 text-xs font-medium text-white/60 transition hover:text-white"
            >
              Browse All
              <ChevronRight className="h-3.5 w-3.5" />
            </Link>
          }
        >
          {recentlyAdded.map((item) => (
            <PosterCard key={item.id} item={item} className="w-[155px] sm:w-[180px]" />
          ))}
        </MediaRail>

        {/* 3. Collections — immediately after Recently Added */}
        <MediaRail
          title="Collections"
          subtitle="Curated sagas, directors, and reference discs"
        >
          {collections.map((collection) => (
            <CollectionCard
              key={collection.id}
              collection={collection}
              onSelect={openCollection}
            />
          ))}
        </MediaRail>
      </div>

      {/* Collection Preview Sheet */}
      {activeCollection && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-md"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) closeCollection();
          }}
          role="dialog"
          aria-modal="true"
          aria-label={activeCollection.title}
        >
          <div className="max-h-[85vh] w-full max-w-4xl overflow-y-auto rounded-2xl border border-white/12 bg-[#141416] shadow-[0_28px_80px_rgba(0,0,0,0.8)]">
            <div className="relative h-44 overflow-hidden">
              <div className="absolute inset-0">
                <MediaArtwork
                  src={activeCollection.backdropUrl}
                  alt={activeCollection.title}
                  art={activeCollection.art}
                  variant="backdrop"
                />
              </div>
              <div className="absolute inset-0 bg-gradient-to-t from-[#141416] via-[#141416]/40 to-transparent" />
              <button
                ref={closeButtonRef}
                type="button"
                onClick={closeCollection}
                aria-label="Close collection"
                className="absolute top-4 right-4 flex h-9 w-9 items-center justify-center rounded-full border border-white/15 bg-black/45 text-white/80 backdrop-blur-xl transition hover:bg-black/70 hover:text-white"
              >
                <X className="h-4 w-4" />
              </button>
              <div className="absolute inset-x-0 bottom-0 p-6">
                <p className="text-xs font-medium tracking-wider text-[#F0A04B] uppercase">
                  Collection · {activeCollection.subtitle}
                </p>
                <h2 className="mt-1 text-2xl font-semibold text-white">
                  {activeCollection.title}
                </h2>
                <p className="mt-1 text-sm text-white/65">{activeCollection.description}</p>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-4 p-6 sm:grid-cols-3 md:grid-cols-4">
              {activeCollectionItems.map((item) => (
                <div key={item.id} onClick={closeCollection}>
                  <PosterCard item={item} />
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
