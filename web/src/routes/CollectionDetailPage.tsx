import { Link, useParams } from '@tanstack/react-router';
import { Check, MoreHorizontal, Play, ServerOff } from 'lucide-react';
import { useMemo } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import { formatRemaining, formatRuntime } from '@/api/types';
import { AlertCard } from '@/components/AlertCard';
import { MediaArtwork } from '@/components/MediaArtwork';
import {
  getMediaBackdropUrl,
  getMediaPosterUrl,
  getProgressRatio,
  isItemWatched,
} from '@/lib/viewModel';

export function CollectionDetailPage() {
  const { id } = useParams({ strict: false }) as { id: string };
  const { data: collections = [], isPending, isError } = useCollections();
  const { data: media = [] } = useMediaList();

  const collection = useMemo(
    () => collections.find((c) => c.id === id),
    [collections, id],
  );

  const items = useMemo(() => {
    if (!collection) return [];
    const byId = new Map(media.map((m) => [m.id, m]));
    return collection.itemIds
      .map((itemId) => byId.get(itemId))
      .filter((m): m is NonNullable<typeof m> => Boolean(m))
      .sort((a, b) => a.year - b.year);
  }, [collection, media]);

  if (!collection) {
    return (
      <div className="flex min-h-screen flex-col items-center justify-center gap-4 bg-[#141110] px-6 text-center">
        {!isPending && (
          <>
            {isError ? (
              <AlertCard icon={ServerOff} title="Can’t reach Caramel" className="w-full max-w-[360px]">
                The server isn’t answering. Check that it’s running, then reload the page.
              </AlertCard>
            ) : (
              <p className="text-[18px] font-semibold text-white">Collection not found</p>
            )}
            <Link
              to="/collections"
              className="h-10 rounded-full border border-white/12 px-5 text-[13px] leading-10 font-medium text-white/80 hover:bg-white/10"
            >
              Back to Collections
            </Link>
          </>
        )}
      </div>
    );
  }

  const watchedCount = items.filter(isItemWatched).length;
  const totalMinutes = items.reduce((acc, item) => acc + item.runtimeMinutes, 0);
  const years =
    items.length > 1
      ? `${items[0].year} – ${items[items.length - 1].year}`
      : items[0]
        ? String(items[0].year)
        : '';

  const nextToPlay = items.find((item) => !isItemWatched(item)) ?? items[0];
  const progressPct = items.length > 0 ? Math.round((watchedCount / items.length) * 100) : 0;

  return (
    <div className="min-h-screen bg-[#141110] pb-24">
      {/* Full-bleed Hero (exact Kite 4.3 Detail) */}
      <section className="relative h-[640px] w-full overflow-hidden">
        <div className="absolute inset-0">
          <MediaArtwork
            src={collection.backdropUrl ?? (nextToPlay ? getMediaBackdropUrl(nextToPlay) : undefined)}
            alt={collection.title}
            art={collection.art}
            variant="backdrop"
            objectPosition="center 25%"
          />
        </div>
        <div className="kite-veil-left pointer-events-none absolute inset-0" />
        <div className="kite-veil-bottom pointer-events-none absolute inset-0" />

        <div className="relative mx-auto h-full w-full max-w-[1440px] px-4 md:px-12">
          <div className="flex max-w-[620px] flex-col items-start pt-[112px] md:pt-[168px]">
            <p className="text-[11px] font-bold tracking-[0.14em] text-[#F0854C] uppercase">
              Movie Collection
            </p>
            <h1 className="mt-2 text-[48px] leading-[1.06] font-bold tracking-[-0.03em] text-white">
              {collection.title}
            </h1>
            <p className="mt-3 text-[14px] text-white/65">
              {items.length} {items.length === 1 ? 'movie' : 'movies'}
              {years ? ` · ${years}` : ''} · {formatRuntime(totalMinutes)} total
            </p>
            <p className="mt-4 max-w-[540px] text-[15px] leading-[1.55] text-white/75">
              {collection.description}
            </p>

            <div className="mt-5 flex items-center gap-3">
              <div className="h-1 w-[180px] overflow-hidden rounded-[2px] bg-white/20">
                <div
                  className="h-full rounded-[2px] bg-[#E25B13]"
                  style={{ width: `${progressPct}%` }}
                />
              </div>
              <span className="text-[13px] text-white/60">
                {watchedCount} of {items.length} watched
              </span>
            </div>

            {nextToPlay && (
              <div className="mt-6 flex items-center gap-3">
                <Link
                  to="/play/$id"
                  params={{ id: nextToPlay.id }}
                  className="flex h-[46px] items-center gap-2.5 rounded-[23px] bg-white px-6 text-[14px] font-semibold text-[#141110] transition hover:bg-white/92"
                >
                  <Play className="h-4 w-4 fill-current" />
                  <span>
                    {getProgressRatio(nextToPlay) > 0.02
                      ? `Resume ${nextToPlay.title}`
                      : `Play ${nextToPlay.title}`}
                  </span>
                </Link>

                <button
                  type="button"
                  aria-label="Collection actions"
                  className="kite-glass-btn flex h-[46px] w-[46px] items-center justify-center rounded-full text-white"
                >
                  <MoreHorizontal className="h-5 w-5" />
                </button>
              </div>
            )}
          </div>
        </div>
      </section>

      {/* In This Collection list */}
      <section className="relative z-10 mx-auto -mt-[48px] w-full max-w-[1440px] px-4 md:px-12">
        <div className="mb-4 flex items-baseline gap-3">
          <h2 className="text-[18px] font-semibold tracking-[-0.02em] text-white">
            In This Collection
          </h2>
          <span className="text-[13px] text-white/45">Release order</span>
        </div>

        <div className="space-y-3">
          {items.map((item, idx) => {
            const watched = isItemWatched(item);
            const ratio = getProgressRatio(item);

            return (
              <div
                key={item.id}
                className="flex h-[112px] items-center justify-between rounded-[14px] border border-white/[0.07] bg-white/[0.03] px-5 transition hover:border-white/[0.12] hover:bg-white/[0.05]"
              >
                <Link
                  to="/media/$id"
                  params={{ id: item.id }}
                  className="flex min-w-0 flex-1 items-center gap-5"
                >
                  <span className="w-5 text-center text-[14px] font-medium text-white/38">
                    {idx + 1}
                  </span>
                  <div className="squircle squircle-xs h-[84px] w-[56px] shrink-0 overflow-hidden bg-[#1E1916]">
                    <MediaArtwork
                      src={getMediaPosterUrl(item)}
                      alt={item.title}
                      art={item.art}
                      variant="poster"
                    />
                  </div>
                  <div className="min-w-0">
                    <p className="truncate text-[15px] font-semibold text-white">{item.title}</p>
                    <p className="mt-1 text-[13px] text-white/48">
                      {item.year} · {formatRuntime(item.runtimeMinutes)} · {item.rating}
                    </p>
                  </div>
                </Link>

                <div className="flex items-center gap-4">
                  {watched ? (
                    <span className="inline-flex items-center gap-1.5 rounded-full bg-[#E25B13]/15 px-3 py-1 text-[12px] font-semibold text-[#F0854C]">
                      <Check className="h-3.5 w-3.5" strokeWidth={2.6} />
                      Watched
                    </span>
                  ) : ratio > 0.02 && item.progressSeconds ? (
                    <div className="hidden flex-col items-end gap-1.5 sm:flex">
                      <span className="text-[12px] text-white/55">
                        {formatRemaining(item.durationSeconds, item.progressSeconds)}
                      </span>
                      <div className="h-[3px] w-[140px] overflow-hidden rounded-[2px] bg-white/18">
                        <div
                          className="h-full rounded-[2px] bg-[#E25B13]"
                          style={{ width: `${Math.round(ratio * 100)}%` }}
                        />
                      </div>
                    </div>
                  ) : null}

                  {!watched && (
                    <Link
                      to="/play/$id"
                      params={{ id: item.id }}
                      aria-label={`Play ${item.title}`}
                      className="flex h-10 w-10 items-center justify-center rounded-full bg-white text-[#141110] transition hover:bg-white/90"
                    >
                      <Play className="ml-0.5 h-4 w-4 fill-current" />
                    </Link>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </section>
    </div>
  );
}
