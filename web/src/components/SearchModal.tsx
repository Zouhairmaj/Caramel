import { useNavigate } from '@tanstack/react-router';
import { ChevronRight, Clapperboard, CornerDownLeft, Search } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import { formatRemaining, formatRuntime } from '@/api/types';
import { DolbyVisionLogo } from '@/components/FormatLogos';
import { MediaArtwork } from '@/components/MediaArtwork';
import {
  getDirectorOrCreator,
  getMediaPosterUrl,
  getProgressRatio,
  isItemWatched,
} from '@/lib/viewModel';

interface SearchModalProps {
  open: boolean;
  onClose: () => void;
}

export function SearchModal({ open, onClose }: SearchModalProps) {
  const navigate = useNavigate();
  const inputRef = useRef<HTMLInputElement>(null);
  const { data: media = [] } = useMediaList();
  const { data: collections = [] } = useCollections();

  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);

  const normalized = query.trim().toLowerCase();

  const matchedMedia = useMemo(() => {
    if (!normalized) return media.slice(0, 4);
    return media
      .filter((item) => {
        const hay = [
          item.title,
          item.tagline,
          String(item.year),
          ...item.genres,
          ...item.cast.map((c) => c.name),
          ...item.cast.map((c) => c.character ?? ''),
        ]
          .join(' ')
          .toLowerCase();
        return hay.includes(normalized);
      })
      .slice(0, 6);
  }, [media, normalized]);

  const matchedCollections = useMemo(() => {
    if (!normalized) return collections.slice(0, 2);
    return collections
      .filter((col) =>
        `${col.title} ${col.subtitle} ${col.description}`.toLowerCase().includes(normalized),
      )
      .slice(0, 3);
  }, [collections, normalized]);

  const totalCount = matchedMedia.length + matchedCollections.length;

  useEffect(() => {
    if (open) {
      setSelectedIndex(0);
      window.setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [open]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [normalized]);

  useEffect(() => {
    if (!open) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
        return;
      }
      if (e.key === 'ArrowDown' && totalCount > 0) {
        e.preventDefault();
        setSelectedIndex((prev) => (prev + 1) % totalCount);
        return;
      }
      if (e.key === 'ArrowUp' && totalCount > 0) {
        e.preventDefault();
        setSelectedIndex((prev) => (prev - 1 + totalCount) % totalCount);
        return;
      }
      if (e.key === 'Enter' && totalCount > 0) {
        e.preventDefault();
        if (selectedIndex < matchedMedia.length) {
          const target = matchedMedia[selectedIndex];
          onClose();
          void navigate({ to: '/media/$id', params: { id: target.id } });
        } else {
          const target = matchedCollections[selectedIndex - matchedMedia.length];
          if (target) {
            onClose();
            void navigate({ to: '/collections/$id', params: { id: target.id } });
          }
        }
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'p') {
        const target = matchedMedia[selectedIndex];
        if (target) {
          e.preventDefault();
          onClose();
          void navigate({ to: '/play/$id', params: { id: target.id } });
        }
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, totalCount, selectedIndex, matchedMedia, matchedCollections, navigate, onClose]);

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Search library"
      className="fixed inset-0 z-50 flex items-start justify-center bg-[#0A0A0B]/75 px-4 pt-[12vh] backdrop-blur-md"
      onClick={onClose}
    >
      {/* Exact Kite 2.3 Search modal */}
      <div
        className="kite-glass-modal w-full max-w-[680px] overflow-hidden rounded-[22px]"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Top Search Input Bar */}
        <div className="flex h-[64px] items-center gap-3.5 border-b border-white/[0.08] px-5">
          <Search className="h-[19px] w-[19px] shrink-0 text-[#F0A04B]" strokeWidth={2} />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search movies, shows, directors, cast…"
            className="w-full bg-transparent text-[18px] font-medium text-white placeholder:text-white/35 focus-visible:shadow-none"
          />
          <div className="flex shrink-0 items-center gap-3">
            <span className="font-mono text-[11px] text-white/40">
              {totalCount} {totalCount === 1 ? 'result' : 'results'} · 1.8 ms
            </span>
            <button
              type="button"
              onClick={onClose}
              className="rounded-[6px] border border-white/12 bg-white/[0.05] px-2 py-1 font-mono text-[11px] text-white/60 transition hover:text-white"
            >
              ESC
            </button>
          </div>
        </div>

        {/* Results */}
        <div className="max-h-[56vh] overflow-y-auto p-3">
          {totalCount === 0 ? (
            <div className="py-14 text-center">
              <p className="text-[15px] font-semibold text-white">No results for “{query}”</p>
              <p className="mt-1 text-[13px] text-white/45">
                Try searching by title, director, actor, or genre.
              </p>
            </div>
          ) : (
            <div className="space-y-4">
              {matchedMedia.length > 0 && (
                <div>
                  <p className="px-3 pb-2 text-[11px] font-semibold tracking-[0.1em] text-white/40 uppercase">
                    Movies &amp; Shows
                  </p>
                  <div className="space-y-1">
                    {matchedMedia.map((item, idx) => {
                      const active = selectedIndex === idx;
                      const director = getDirectorOrCreator(item);
                      const watched = isItemWatched(item);
                      const ratio = getProgressRatio(item);
                      const tail = watched
                        ? 'Watched'
                        : ratio > 0.02 && item.progressSeconds
                          ? formatRemaining(item.durationSeconds, item.progressSeconds)
                          : formatRuntime(item.runtimeMinutes);

                      return (
                        <button
                          key={item.id}
                          type="button"
                          onMouseEnter={() => setSelectedIndex(idx)}
                          onClick={() => {
                            onClose();
                            void navigate({ to: '/media/$id', params: { id: item.id } });
                          }}
                          className={`flex w-full items-center justify-between rounded-[14px] px-3 py-2.5 text-left transition ${
                            active ? 'bg-white/[0.08]' : 'hover:bg-white/[0.04]'
                          }`}
                        >
                          <div className="flex min-w-0 items-center gap-3.5">
                            <div className="h-[56px] w-[38px] shrink-0 overflow-hidden rounded-[6px] bg-[#141416]">
                              <MediaArtwork
                                src={getMediaPosterUrl(item)}
                                alt={item.title}
                                art={item.art}
                                variant="poster"
                              />
                            </div>
                            <div className="min-w-0">
                              <p className="truncate text-[15px] font-semibold text-white">
                                {item.title}
                              </p>
                              <p className="mt-0.5 truncate text-[12px] text-white/48">
                                {item.type === 'show' ? 'Series' : 'Movie'} · {item.year}
                                {director ? ` · ${director.name}` : ''} · {tail}
                              </p>
                            </div>
                          </div>

                          <div className="ml-4 flex shrink-0 items-center gap-3">
                            {item.specs.hdr === 'Dolby Vision' ? (
                              <DolbyVisionLogo className="h-[13px] w-[86px] opacity-90" />
                            ) : (
                              <span className="font-mono text-[11px] text-white/45">
                                {item.specs.resolution} {item.specs.hdr}
                              </span>
                            )}
                            {active && (
                              <span className="flex h-6 w-6 items-center justify-center rounded-[6px] border border-white/12 bg-white/[0.08] text-white/70">
                                <CornerDownLeft className="h-3.5 w-3.5" />
                              </span>
                            )}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}

              {matchedCollections.length > 0 && (
                <div>
                  <p className="px-3 pb-2 text-[11px] font-semibold tracking-[0.1em] text-white/40 uppercase">
                    Directors &amp; Collections
                  </p>
                  <div className="space-y-1">
                    {matchedCollections.map((col, idx) => {
                      const rowIdx = matchedMedia.length + idx;
                      const active = selectedIndex === rowIdx;
                      return (
                        <button
                          key={col.id}
                          type="button"
                          onMouseEnter={() => setSelectedIndex(rowIdx)}
                          onClick={() => {
                            onClose();
                            void navigate({ to: '/collections/$id', params: { id: col.id } });
                          }}
                          className={`flex w-full items-center justify-between rounded-[14px] px-3 py-2.5 text-left transition ${
                            active ? 'bg-white/[0.08]' : 'hover:bg-white/[0.04]'
                          }`}
                        >
                          <div className="flex min-w-0 items-center gap-3.5">
                            <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-[#F0A04B]/15 text-[#F0A04B]">
                              <Clapperboard className="h-[18px] w-[18px]" />
                            </span>
                            <div className="min-w-0">
                              <p className="truncate text-[14px] font-semibold text-white">
                                {col.title}
                              </p>
                              <p className="mt-0.5 truncate text-[12px] text-white/48">
                                {col.subtitle} · {col.itemIds.length} titles in your library
                              </p>
                            </div>
                          </div>
                          <ChevronRight className="h-4 w-4 text-white/35" />
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>

        {/* Footer Hints */}
        <div className="flex h-[44px] items-center justify-between border-t border-white/[0.07] px-5 text-[12px] text-white/45">
          <div className="flex items-center gap-4">
            <span className="inline-flex items-center gap-1.5">
              <kbd className="rounded-[5px] border border-white/12 bg-white/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-white/65">
                ↑↓
              </kbd>
              Navigate
            </span>
            <span className="inline-flex items-center gap-1.5">
              <kbd className="rounded-[5px] border border-white/12 bg-white/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-white/65">
                ↵
              </kbd>
              Open
            </span>
            <span className="hidden items-center gap-1.5 sm:inline-flex">
              <kbd className="rounded-[5px] border border-white/12 bg-white/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-white/65">
                ⌘P
              </kbd>
              Play now
            </span>
          </div>
          <span className="font-mono text-[11px] text-white/38">FTS5 Local Index</span>
        </div>
      </div>
    </div>
  );
}
