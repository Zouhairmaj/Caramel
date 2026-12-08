import { Link } from '@tanstack/react-router';
import { Check } from 'lucide-react';
import type { Collection, MediaItem } from '@/api/types';
import { getMediaPosterUrl, isItemWatched } from '@/lib/viewModel';
import { MediaArtwork } from './MediaArtwork';

interface CollectionCardProps {
  collection: Collection;
  items: MediaItem[];
}

export function CollectionCard({ collection, items }: CollectionCardProps) {
  const posters = items.slice(0, 3);
  const total = items.length;
  const watchedCount = items.filter(isItemWatched).length;
  const inProgressCount = items.filter(
    (i) => !isItemWatched(i) && (i.progressSeconds ?? 0) > 0,
  ).length;
  const allWatched = total > 0 && watchedCount === total;
  const progressPct = total > 0 ? Math.round(((watchedCount + inProgressCount * 0.4) / total) * 100) : 0;

  const isDirector =
    collection.subtitle.toLowerCase().includes('director') ||
    collection.id.includes('villeneuve') ||
    collection.id.includes('nolan');

  const countWord = items.every((i) => i.type === 'show')
    ? total === 1
      ? 'series'
      : 'series'
    : total === 1
      ? 'movie'
      : 'movies';

  const statusText = allWatched
    ? 'All watched'
    : watchedCount > 0
      ? `${watchedCount} watched`
      : inProgressCount > 0
        ? `${inProgressCount} in progress`
        : `${total} titles`;

  return (
    <Link to="/collections/$id" params={{ id: collection.id }} className="group block w-full">
      <div
        className="relative h-[198px] w-full overflow-hidden rounded-[14px] transition-transform duration-300 group-hover:scale-[1.015]"
        style={{
          background: `linear-gradient(155deg, ${collection.art.mid} 0%, ${collection.art.base} 58%, #15130F 100%)`,
        }}
      >
        {/* Subtle bottom atmospheric vignette */}
        <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-black/55 via-transparent to-black/15" />

        {isDirector && (
          <span className="absolute top-3 left-3 z-20 rounded-[5px] bg-black/65 px-2 py-0.5 text-[10px] font-bold tracking-[0.08em] text-white/90 uppercase backdrop-blur-md">
            Director
          </span>
        )}

        {allWatched && (
          <span className="absolute top-3 right-3 z-20 flex h-[22px] w-[22px] items-center justify-center rounded-full bg-[#F0A04B] text-[#0A0A0B] shadow-md">
            <Check className="h-3 w-3" strokeWidth={3} />
          </span>
        )}

        {/* Fanned posters — Kite geometry, centred in the 16:9 card */}
        <div className="relative h-full w-full">
          {posters.length >= 3 ? (
            <>
              <div className="absolute top-[49px] left-[calc(50%-100px)] h-[126px] w-[84px] -rotate-8 overflow-hidden rounded-[6px] shadow-[0_12px_28px_rgba(0,0,0,0.65)]">
                <MediaArtwork
                  src={getMediaPosterUrl(posters[0])}
                  alt={posters[0].title}
                  art={posters[0].art}
                  variant="poster"
                  title={posters[0].title}
                />
              </div>
              <div className="absolute top-[49px] left-[calc(50%+16px)] h-[126px] w-[84px] rotate-8 overflow-hidden rounded-[6px] shadow-[0_12px_28px_rgba(0,0,0,0.65)]">
                <MediaArtwork
                  src={getMediaPosterUrl(posters[2])}
                  alt={posters[2].title}
                  art={posters[2].art}
                  variant="poster"
                  title={posters[2].title}
                />
              </div>
              <div className="absolute top-[33px] left-1/2 z-10 h-[138px] w-[92px] -translate-x-1/2 overflow-hidden rounded-[7px] shadow-[0_16px_36px_rgba(0,0,0,0.8)]">
                <MediaArtwork
                  src={getMediaPosterUrl(posters[1])}
                  alt={posters[1].title}
                  art={posters[1].art}
                  variant="poster"
                  title={posters[1].title}
                />
              </div>
            </>
          ) : posters.length === 2 ? (
            <>
              <div className="absolute top-[39px] left-[calc(50%-78px)] h-[140px] w-[94px] -rotate-6 overflow-hidden rounded-[7px] shadow-[0_12px_28px_rgba(0,0,0,0.65)]">
                <MediaArtwork
                  src={getMediaPosterUrl(posters[0])}
                  alt={posters[0].title}
                  art={posters[0].art}
                  variant="poster"
                  title={posters[0].title}
                />
              </div>
              <div className="absolute top-[33px] left-[calc(50%-14px)] z-10 h-[140px] w-[94px] rotate-6 overflow-hidden rounded-[7px] shadow-[0_16px_36px_rgba(0,0,0,0.8)]">
                <MediaArtwork
                  src={getMediaPosterUrl(posters[1])}
                  alt={posters[1].title}
                  art={posters[1].art}
                  variant="poster"
                  title={posters[1].title}
                />
              </div>
            </>
          ) : posters.length === 1 ? (
            <div className="absolute top-[31px] left-1/2 z-10 h-[140px] w-[94px] -translate-x-1/2 overflow-hidden rounded-[7px] shadow-[0_16px_36px_rgba(0,0,0,0.8)]">
              <MediaArtwork
                src={getMediaPosterUrl(posters[0])}
                alt={posters[0].title}
                art={posters[0].art}
                variant="poster"
                title={posters[0].title}
              />
            </div>
          ) : null}
        </div>

        {/* Bottom progress bar */}
        <div className="absolute inset-x-3 bottom-3 z-20 h-[3px] overflow-hidden rounded-[2px] bg-white/18">
          <div
            className="h-full rounded-[2px] bg-[#F0A04B]"
            style={{ width: `${Math.min(100, progressPct)}%` }}
          />
        </div>
      </div>

      <div className="mt-2.5">
        <p className="truncate text-[15px] leading-[1.3] font-semibold text-white">
          {collection.title}
        </p>
        <p className="mt-0.5 truncate text-[12px] text-white/48">
          {total} {countWord} · {statusText}
        </p>
      </div>
    </Link>
  );
}
