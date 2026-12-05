import { Link } from '@tanstack/react-router';
import { Check } from 'lucide-react';
import { formatRemaining, type MediaItem } from '@/api/types';
import {
  getMediaBackdropUrl,
  getMediaPosterUrl,
  getProgressRatio,
  isItemWatched,
} from '@/lib/viewModel';
import { MediaArtwork } from './MediaArtwork';

interface MediaCardProps {
  item: MediaItem;
  variant?: 'poster' | 'landscape';
  showTypeBadge?: boolean;
  fluid?: boolean;
}

export function MediaCard({
  item,
  variant = 'poster',
  showTypeBadge = false,
  fluid = false,
}: MediaCardProps) {
  const ratio = getProgressRatio(item);
  const watched = isItemWatched(item);
  const inProgress = ratio > 0.02 && !watched;

  if (variant === 'landscape') {
    const activeEp = item.episodes?.find(
      (ep) => ep.progressSeconds && ep.progressSeconds < ep.durationSeconds * 0.92,
    );
    const epRatio =
      activeEp && activeEp.progressSeconds
        ? Math.min(1, activeEp.progressSeconds / activeEp.durationSeconds)
        : ratio;

    const subtitle = activeEp
      ? `S${activeEp.seasonNumber} · E${activeEp.episodeNumber} · ${formatRemaining(
          activeEp.durationSeconds,
          activeEp.progressSeconds ?? 0,
        )}`
      : item.progressSeconds
        ? formatRemaining(item.durationSeconds, item.progressSeconds)
        : `${item.year}`;

    return (
      <Link
        to="/play/$id"
        params={{ id: item.id }}
        search={activeEp ? { episode: activeEp.id } : {}}
        className="group block w-[300px] shrink-0"
      >
        <div className="relative h-[169px] w-[300px] overflow-hidden rounded-[11px] bg-[#141416] transition-transform duration-300 group-hover:scale-[1.02]">
          <MediaArtwork
            src={getMediaBackdropUrl(item)}
            alt={item.title}
            art={item.art}
            variant="landscape"
          />
          <div className="pointer-events-none absolute inset-x-0 bottom-0 h-[60px] bg-gradient-to-t from-black/75 to-transparent" />
          <div className="absolute inset-x-3 bottom-2.5 h-[3px] overflow-hidden rounded-[2px] bg-white/22">
            <div
              className="h-full rounded-[2px] bg-[#F0A04B]"
              style={{ width: `${Math.max(4, Math.round(epRatio * 100))}%` }}
            />
          </div>
        </div>

        <div className="mt-2.5">
          <p className="truncate text-[14px] leading-[1.3] font-semibold text-white group-hover:text-white">
            {item.title}
          </p>
          <p className="mt-0.5 truncate text-[12px] text-white/48">{subtitle}</p>
        </div>
      </Link>
    );
  }

  const unwatchedCount =
    item.type === 'show' && item.episodeCount && !watched ? item.episodeCount : undefined;

  const metaLine =
    item.type === 'show'
      ? `Series · ${item.seasonCount ?? 1} ${(item.seasonCount ?? 1) === 1 ? 'season' : 'seasons'}`
      : `Movie · ${item.year}`;

  return (
    <Link
      to="/media/$id"
      params={{ id: item.id }}
      className={`group block ${fluid ? 'w-full' : 'w-[168px] shrink-0'}`}
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-[10px] bg-[#141416] transition-transform duration-300 group-hover:scale-[1.02]">
        <MediaArtwork
          src={getMediaPosterUrl(item)}
          alt={item.title}
          art={item.art}
          variant="poster"
          title={item.title}
          subtitle={String(item.year)}
        />

        {showTypeBadge && item.type === 'show' && (
          <span className="absolute top-2 left-2 rounded-[5px] bg-black/65 px-1.5 py-0.5 text-[10px] font-bold tracking-[0.06em] text-white/90 uppercase backdrop-blur-md">
            Series
          </span>
        )}

        {watched && (
          <span
            title="Watched"
            className="absolute top-2 right-2 flex h-[22px] w-[22px] items-center justify-center rounded-full bg-[#F0A04B] text-[#0A0A0B] shadow-md"
          >
            <Check className="h-3 w-3" strokeWidth={3} />
          </span>
        )}

        {!watched && unwatchedCount && unwatchedCount > 0 && item.type === 'show' && (
          <span className="absolute top-2 right-2 flex h-[22px] min-w-[22px] items-center justify-center rounded-full bg-[#141416]/85 px-1.5 text-[11px] font-semibold text-white backdrop-blur-md">
            {unwatchedCount}
          </span>
        )}

        {inProgress && (
          <>
            <div className="pointer-events-none absolute inset-x-0 bottom-0 h-[56px] bg-gradient-to-t from-black/75 to-transparent" />
            <div className="absolute inset-x-2.5 bottom-2.5 h-[3px] overflow-hidden rounded-[2px] bg-white/22">
              <div
                className="h-full rounded-[2px] bg-[#F0A04B]"
                style={{ width: `${Math.max(5, Math.round(ratio * 100))}%` }}
              />
            </div>
          </>
        )}
      </div>

      <div className="mt-2.5">
        <p className="truncate text-[14px] leading-[1.3] font-semibold text-white">{item.title}</p>
        <p className="mt-0.5 truncate text-[12px] text-white/48">{metaLine}</p>
      </div>
    </Link>
  );
}
