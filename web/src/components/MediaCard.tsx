import { Link } from '@tanstack/react-router';
import { Layers, Play } from 'lucide-react';
import { formatRemaining, type Collection, type MediaItem } from '@/api/types';
import { MediaArtwork } from './MediaArtwork';

interface PosterCardProps {
  item: MediaItem;
  className?: string;
}

export function PosterCard({ item, className = '' }: PosterCardProps) {
  return (
    <Link
      to="/media/$id"
      params={{ id: item.id }}
      className={`group block shrink-0 transition-transform duration-300 ease-out hover:-translate-y-1 ${className}`}
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-xl border border-white/[0.08] bg-[#141416] shadow-[0_14px_36px_rgba(0,0,0,0.45)] transition-all duration-300 group-hover:border-white/25 group-hover:shadow-[0_20px_48px_rgba(0,0,0,0.65)]">
        <MediaArtwork
          src={item.posterUrl}
          alt={item.title}
          art={item.art}
          variant="poster"
          title={item.title}
          subtitle={`${item.year} · ${item.specs.resolution}`}
          className="transition-transform duration-500 ease-out group-hover:scale-[1.03]"
        />

        {/* Top subtle technical indicator */}
        <div className="absolute top-2.5 right-2.5 flex items-center gap-1.5">
          {item.specs.hdr !== 'SDR' && (
            <span className="rounded bg-black/55 px-1.5 py-0.5 text-[10px] font-semibold tracking-wider text-white/90 backdrop-blur-md">
              {item.specs.hdr === 'Dolby Vision' ? 'DV' : item.specs.hdr}
            </span>
          )}
          <span className="rounded bg-black/55 px-1.5 py-0.5 text-[10px] font-semibold tracking-wider text-white/90 backdrop-blur-md">
            {item.specs.resolution}
          </span>
        </div>

        {/* Subtle Direct Play dot */}
        {item.specs.directPlay && (
          <div
            title="Direct Play Ready"
            className="absolute top-3 left-3 h-2 w-2 rounded-full bg-[#5BC883] ring-4 ring-black/40"
          />
        )}
      </div>

      <div className="mt-2.5 px-0.5">
        <h3 className="truncate text-sm font-medium text-white/95 transition-colors group-hover:text-white">
          {item.title}
        </h3>
        <p className="mt-0.5 truncate text-xs text-white/50">
          {item.year}
          {item.type === 'show' && item.seasonCount
            ? ` · ${item.seasonCount} ${item.seasonCount === 1 ? 'Season' : 'Seasons'}`
            : ` · ${item.genres[0] ?? 'Cinema'}`}
        </p>
      </div>
    </Link>
  );
}

interface ContinueWatchingCardProps {
  item: MediaItem;
}

export function ContinueWatchingCard({ item }: ContinueWatchingCardProps) {
  const activeEpisode =
    item.type === 'show' && item.episodes && item.episodes.length > 0
      ? item.episodes.find(
          (ep) =>
            typeof ep.progressSeconds === 'number' &&
            ep.progressSeconds > 0 &&
            ep.progressSeconds < ep.durationSeconds - 60,
        ) ?? item.episodes[0]
      : undefined;

  const duration = activeEpisode?.durationSeconds ?? item.durationSeconds;
  const progress = activeEpisode?.progressSeconds ?? item.progressSeconds ?? 0;
  const pct = Math.min(98, Math.max(4, Math.round((progress / Math.max(1, duration)) * 100)));

  const episodeLabel = activeEpisode
    ? `S${activeEpisode.seasonNumber} · E${activeEpisode.episodeNumber}`
    : item.specs.resolution;

  return (
    <Link
      to="/play/$id"
      params={{ id: item.id }}
      search={activeEpisode ? { episode: activeEpisode.id } : undefined}
      className="group block w-[300px] shrink-0 sm:w-[340px]"
    >
      <div className="relative aspect-video w-full overflow-hidden rounded-xl border border-white/[0.08] bg-[#141416] shadow-[0_12px_32px_rgba(0,0,0,0.45)] transition-all duration-300 group-hover:border-white/25">
        <MediaArtwork
          src={item.backdropUrl}
          alt={item.title}
          art={item.art}
          variant="landscape"
          className="transition-transform duration-500 ease-out group-hover:scale-[1.04]"
        />

        {/* Subtle bottom gradient for legibility */}
        <div className="absolute inset-0 bg-gradient-to-t from-black/85 via-black/20 to-transparent" />

        {/* Play badge on hover */}
        <div className="absolute inset-0 flex items-center justify-center opacity-0 transition-opacity duration-200 group-hover:opacity-100">
          <div className="flex h-12 w-12 items-center justify-center rounded-full bg-white/90 text-[#0A0A0B] shadow-lg backdrop-blur-md transition-transform duration-200 group-hover:scale-105">
            <Play className="ml-0.5 h-5 w-5 fill-current" />
          </div>
        </div>

        {/* Bottom metadata + subtle #F0A04B progress bar */}
        <div className="absolute inset-x-0 bottom-0 p-3.5">
          <div className="flex items-end justify-between gap-2">
            <div className="min-w-0">
              <p className="truncate text-sm font-semibold text-white">{item.title}</p>
              <p className="mt-0.5 text-xs text-white/60">
                {episodeLabel} · {formatRemaining(duration, progress)}
              </p>
            </div>
            {item.specs.directPlay && (
              <span className="shrink-0 rounded bg-[#5BC883]/15 px-1.5 py-0.5 text-[10px] font-medium text-[#5BC883]">
                Direct Play
              </span>
            )}
          </div>

          <div className="mt-2.5 h-1 w-full overflow-hidden rounded-full bg-white/20">
            <div
              className="h-full rounded-full bg-[#F0A04B] transition-all duration-300"
              style={{ width: `${pct}%` }}
            />
          </div>
        </div>
      </div>
    </Link>
  );
}

interface CollectionCardProps {
  collection: Collection;
  onSelect: (collection: Collection) => void;
}

export function CollectionCard({ collection, onSelect }: CollectionCardProps) {
  return (
    <button
      type="button"
      onClick={() => onSelect(collection)}
      className="group relative block w-[290px] shrink-0 text-left sm:w-[330px]"
    >
      <div className="relative aspect-[16/10] w-full overflow-hidden rounded-xl border border-white/[0.08] bg-[#141416] shadow-[0_12px_32px_rgba(0,0,0,0.45)] transition-all duration-300 group-hover:-translate-y-0.5 group-hover:border-white/25">
        <MediaArtwork
          src={collection.backdropUrl}
          alt={collection.title}
          art={collection.art}
          variant="landscape"
          className="transition-transform duration-500 ease-out group-hover:scale-[1.04]"
        />
        <div className="absolute inset-0 bg-gradient-to-t from-black/90 via-black/35 to-black/10" />

        <div className="absolute top-3 left-3 inline-flex items-center gap-1.5 rounded-full border border-white/15 bg-black/45 px-2.5 py-1 text-[11px] font-medium text-white/85 backdrop-blur-md">
          <Layers className="h-3 w-3 text-[#F0A04B]" />
          Collection
        </div>

        <div className="absolute inset-x-0 bottom-0 p-4">
          <h3 className="text-base font-semibold tracking-tight text-white">
            {collection.title}
          </h3>
          <p className="mt-0.5 text-xs text-white/65">{collection.subtitle}</p>
        </div>
      </div>
    </button>
  );
}
