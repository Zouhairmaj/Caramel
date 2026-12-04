import { useNavigate } from '@tanstack/react-router';
import { Film, Layers, Search, Tv, User, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import { orderCastWithDirectorFirst, type Collection, type MediaItem } from '@/api/types';
import { MediaArtwork } from './MediaArtwork';

interface SearchModalProps {
  open: boolean;
  onClose: () => void;
}

type SearchResultEntry =
  | { kind: 'media'; id: string; item: MediaItem }
  | { kind: 'collection'; id: string; collection: Collection; firstMediaId: string }
  | {
      kind: 'person';
      id: string;
      name: string;
      role: string;
      creditTitles: string[];
      firstMediaId: string;
    };

export function SearchModal({ open, onClose }: SearchModalProps) {
  const navigate = useNavigate();
  const { data: media = [] } = useMediaList();
  const { data: collections = [] } = useCollections();

  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery('');
      setSelectedIndex(0);
      window.setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [open]);

  const results = useMemo<SearchResultEntry[]>(() => {
    const q = query.trim().toLowerCase();

    const matchingMedia = media
      .filter((item) => {
        if (!q) return true;
        return (
          item.title.toLowerCase().includes(q) ||
          item.genres.some((g) => g.toLowerCase().includes(q)) ||
          item.specs.hdr.toLowerCase().includes(q) ||
          item.specs.resolution.toLowerCase().includes(q) ||
          String(item.year).includes(q)
        );
      })
      .slice(0, q ? 8 : 5)
      .map<SearchResultEntry>((item) => ({ kind: 'media', id: `media:${item.id}`, item }));

    const matchingCollections = collections
      .filter((col) => {
        if (!q) return true;
        return (
          col.title.toLowerCase().includes(q) ||
          col.subtitle.toLowerCase().includes(q) ||
          col.description.toLowerCase().includes(q)
        );
      })
      .slice(0, q ? 4 : 2)
      .map<SearchResultEntry>((collection) => ({
        kind: 'collection',
        id: `col:${collection.id}`,
        collection,
        firstMediaId: collection.itemIds[0] ?? media[0]?.id ?? 'dune-part-two',
      }));

    // Build deduplicated cast/director index
    const personMap = new Map<
      string,
      { name: string; role: string; titles: Set<string>; firstMediaId: string }
    >();
    for (const item of media) {
      for (const member of orderCastWithDirectorFirst(item.cast)) {
        const key = member.name.toLowerCase();
        const existing = personMap.get(key);
        if (existing) {
          existing.titles.add(item.title);
        } else {
          personMap.set(key, {
            name: member.name,
            role: member.isDirectorOrCreator ? member.role : member.character ?? member.role,
            titles: new Set([item.title]),
            firstMediaId: item.id,
          });
        }
      }
    }

    const matchingPeople: SearchResultEntry[] = q
      ? Array.from(personMap.entries())
          .filter(
            ([key, val]) =>
              key.includes(q) || val.role.toLowerCase().includes(q),
          )
          .slice(0, 5)
          .map(([key, val]) => ({
            kind: 'person',
            id: `person:${key}`,
            name: val.name,
            role: val.role,
            creditTitles: Array.from(val.titles),
            firstMediaId: val.firstMediaId,
          }))
      : [];

    return [...matchingMedia, ...matchingCollections, ...matchingPeople];
  }, [collections, media, query]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  const handleSelect = (entry: SearchResultEntry) => {
    onClose();
    if (entry.kind === 'media') {
      void navigate({ to: '/media/$id', params: { id: entry.item.id } });
    } else {
      void navigate({ to: '/media/$id', params: { id: entry.firstMediaId } });
    }
  };

  useEffect(() => {
    if (!open) return;

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
      } else if (event.key === 'ArrowDown') {
        event.preventDefault();
        setSelectedIndex((prev) => (results.length === 0 ? 0 : (prev + 1) % results.length));
      } else if (event.key === 'ArrowUp') {
        event.preventDefault();
        setSelectedIndex((prev) =>
          results.length === 0 ? 0 : (prev - 1 + results.length) % results.length,
        );
      } else if (event.key === 'Enter' && document.activeElement === inputRef.current) {
        const current = results[selectedIndex];
        if (current) {
          event.preventDefault();
          handleSelect(current);
        }
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, onClose, results, selectedIndex]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/70 px-4 pt-[12vh] backdrop-blur-md"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      role="dialog"
      aria-modal="true"
      aria-label="Global Search"
    >
      <div className="w-full max-w-2xl overflow-hidden rounded-2xl border border-white/12 bg-[#141416]/95 shadow-[0_28px_80px_rgba(0,0,0,0.75)] backdrop-blur-2xl">
        {/* Search Input */}
        <div className="flex items-center gap-3 border-b border-white/[0.08] px-5 py-4">
          <Search className="h-5 w-5 shrink-0 text-white/50" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search movies, TV shows, collections, directors, or cast..."
            className="w-full bg-transparent text-base text-white placeholder:text-white/40"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery('')}
              aria-label="Clear search"
              className="rounded-full p-1 text-white/45 transition hover:bg-white/10 hover:text-white"
            >
              <X className="h-4 w-4" />
            </button>
          )}
          <button
            type="button"
            onClick={onClose}
            className="rounded-md border border-white/12 bg-white/[0.05] px-2 py-0.5 text-[11px] font-medium text-white/55 transition hover:text-white"
          >
            ESC
          </button>
        </div>

        {/* Results */}
        <div className="max-h-[60vh] overflow-y-auto p-2.5">
          {results.length === 0 ? (
            <div className="py-12 text-center">
              <p className="text-sm font-medium text-white/75">No matches for “{query}”</p>
              <p className="mt-1 text-xs text-white/45">
                Try searching by title, genre, director, actor, or format (e.g. Dolby Vision).
              </p>
            </div>
          ) : (
            <div className="space-y-1">
              {results.map((entry, idx) => {
                const isSelected = idx === selectedIndex;

                if (entry.kind === 'media') {
                  const { item } = entry;
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      onMouseEnter={() => setSelectedIndex(idx)}
                      onClick={() => handleSelect(entry)}
                      className={`flex w-full items-center gap-3.5 rounded-xl px-3 py-2.5 text-left transition ${
                        isSelected ? 'bg-white/10' : 'hover:bg-white/[0.05]'
                      }`}
                    >
                      <div className="h-12 w-9 shrink-0 overflow-hidden rounded-md border border-white/10">
                        <MediaArtwork
                          src={item.posterUrl}
                          alt={item.title}
                          art={item.art}
                          variant="landscape"
                        />
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-sm font-medium text-white">
                            {item.title}
                          </span>
                          <span className="rounded bg-white/[0.07] px-1.5 py-0.5 text-[10px] font-medium text-white/70">
                            {item.specs.resolution}
                          </span>
                          {item.specs.directPlay && (
                            <span className="h-1.5 w-1.5 rounded-full bg-[#5BC883]" />
                          )}
                        </div>
                        <p className="mt-0.5 truncate text-xs text-white/50">
                          {item.type === 'movie' ? 'Movie' : 'TV Show'} · {item.year} ·{' '}
                          {item.genres.join(', ')}
                        </p>
                      </div>
                      <div className="shrink-0 text-white/40">
                        {item.type === 'movie' ? (
                          <Film className="h-4 w-4" />
                        ) : (
                          <Tv className="h-4 w-4" />
                        )}
                      </div>
                    </button>
                  );
                }

                if (entry.kind === 'collection') {
                  const { collection } = entry;
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      onMouseEnter={() => setSelectedIndex(idx)}
                      onClick={() => handleSelect(entry)}
                      className={`flex w-full items-center gap-3.5 rounded-xl px-3 py-2.5 text-left transition ${
                        isSelected ? 'bg-white/10' : 'hover:bg-white/[0.05]'
                      }`}
                    >
                      <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-white/10 bg-white/[0.05] text-[#F0A04B]">
                        <Layers className="h-4 w-4" />
                      </div>
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-sm font-medium text-white">
                          {collection.title}
                        </p>
                        <p className="mt-0.5 truncate text-xs text-white/50">
                          Collection · {collection.subtitle}
                        </p>
                      </div>
                    </button>
                  );
                }

                return (
                  <button
                    key={entry.id}
                    type="button"
                    onMouseEnter={() => setSelectedIndex(idx)}
                    onClick={() => handleSelect(entry)}
                    className={`flex w-full items-center gap-3.5 rounded-xl px-3 py-2.5 text-left transition ${
                      isSelected ? 'bg-white/10' : 'hover:bg-white/[0.05]'
                    }`}
                  >
                    <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full border border-white/10 bg-white/[0.06] text-white/75">
                      <User className="h-4 w-4" />
                    </div>
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-sm font-medium text-white">{entry.name}</p>
                      <p className="mt-0.5 truncate text-xs text-white/50">
                        {entry.role} · {entry.creditTitles.slice(0, 3).join(', ')}
                      </p>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Footer hints */}
        <div className="flex items-center justify-between border-t border-white/[0.08] px-5 py-2.5 text-[11px] text-white/40">
          <div className="flex items-center gap-3">
            <span>↑↓ Navigate</span>
            <span>↵ Open</span>
            <span>ESC Close</span>
          </div>
          <span>Local Index · Zero Telemetry</span>
        </div>
      </div>
    </div>
  );
}
