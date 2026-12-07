import { ArrowUpDown, ChevronDown } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useMediaList } from '@/api/queries';
import type { MediaType } from '@/api/types';
import { CategoryRail } from '@/components/CategoryRail';
import { MediaCard } from '@/components/MediaCard';
import { buildCategories, tabForType } from '@/lib/categories';
import { compareByReleaseDateDesc, getProgressRatio, isItemWatched } from '@/lib/viewModel';

interface CatalogPageProps {
  type: MediaType;
}

type SortKey = 'recent' | 'title' | 'released' | 'rating';

export function CatalogPage({ type }: CatalogPageProps) {
  const { data: items = [], isLoading } = useMediaList(type);
  const [activeFilter, setActiveFilter] = useState<string>('All');
  const [sortBy, setSortBy] = useState<SortKey>('recent');

  const topGenres = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of items) {
      for (const genre of item.genres) {
        counts.set(genre, (counts.get(genre) ?? 0) + 1);
      }
    }
    return [...counts.entries()]
      .sort((a, b) => b[1] - a[1])
      .slice(0, 4)
      .map(([g]) => g);
  }, [items]);

  // Categories of this page only: a card counts the movies (or the series) alone.
  const categories = useMemo(() => buildCategories(items), [items]);

  const filterChips = useMemo(
    () => ['All', 'Unwatched', 'In Progress', '4K Dolby Vision', ...topGenres],
    [topGenres],
  );

  const unwatchedCount = useMemo(
    () => items.filter((item) => !isItemWatched(item)).length,
    [items],
  );

  const filtered = useMemo(() => {
    const base = items.filter((item) => {
      if (activeFilter === 'All') return true;
      if (activeFilter === 'Unwatched') return !isItemWatched(item);
      if (activeFilter === 'In Progress') {
        const r = getProgressRatio(item);
        return r > 0.02 && r < 0.94;
      }
      if (activeFilter === '4K Dolby Vision') {
        return item.specs.resolution === '4K' && item.specs.hdr === 'Dolby Vision';
      }
      return item.genres.includes(activeFilter);
    });

    return [...base].sort((a, b) => {
      if (sortBy === 'title') return a.title.localeCompare(b.title);
      if (sortBy === 'released') return compareByReleaseDateDesc(a, b);
      if (sortBy === 'rating') return b.score - a.score;
      return b.addedAt.localeCompare(a.addedAt);
    });
  }, [items, activeFilter, sortBy]);

  const heading = type === 'movie' ? 'Movies' : 'TV Shows';
  const unit = type === 'movie' ? 'movies' : 'shows';

  return (
    <div className="min-h-screen bg-[#0A0A0B] pt-[104px] pb-20">
      <div className="mx-auto w-full max-w-[1440px] px-6 md:px-12">
        {/* Header Row — exact Kite 2.1 Movies / 2.2 TV Shows */}
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 className="text-[32px] leading-tight font-bold tracking-[-0.8px] text-white">
              {heading}
            </h1>
            <p className="mt-1 text-[14px] text-white/48">
              {items.length} {unit} · {unwatchedCount} unwatched
            </p>
          </div>

          <label className="relative flex h-[38px] items-center gap-2 rounded-[19px] border border-white/10 bg-white/[0.05] px-4 text-[13px] font-medium text-white/90 transition hover:bg-white/[0.09]">
            <ArrowUpDown className="h-3.5 w-3.5 text-white/55" />
            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as SortKey)}
              aria-label="Sort order"
              className="cursor-pointer appearance-none bg-transparent pr-5 text-[13px] font-medium text-white"
            >
              <option value="recent" className="bg-[#141416] text-white">
                Recently Added
              </option>
              <option value="title" className="bg-[#141416] text-white">
                Title A–Z
              </option>
              <option value="released" className="bg-[#141416] text-white">
                Release Date
              </option>
              <option value="rating" className="bg-[#141416] text-white">
                Top Rated
              </option>
            </select>
            <ChevronDown className="pointer-events-none absolute right-3.5 h-3.5 w-3.5 text-white/55" />
          </label>
        </div>

        {/* Filter Chips */}
        <div className="mt-5 flex flex-wrap items-center gap-2">
          {filterChips.map((chip) => {
            const active = activeFilter === chip;
            return (
              <button
                key={chip}
                type="button"
                onClick={() => setActiveFilter(chip)}
                className={`flex h-[34px] items-center rounded-[17px] px-[14px] text-[13px] whitespace-nowrap transition ${
                  active
                    ? 'bg-white font-semibold text-[#0A0A0B]'
                    : 'border border-white/[0.08] bg-white/[0.05] font-medium text-white/72 hover:bg-white/[0.1] hover:text-white'
                }`}
              >
                {chip}
              </button>
            );
          })}
        </div>

        {/* 7-column Poster Grid */}
        {isLoading && items.length === 0 ? (
          <div className="mt-7 grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 md:grid-cols-5 lg:grid-cols-7">
            {Array.from({ length: 14 }).map((_, i) => (
              <div key={i} className="squircle aspect-[2/3] animate-pulse bg-white/[0.05]" />
            ))}
          </div>
        ) : filtered.length === 0 ? (
          <div className="mt-20 text-center">
            <p className="text-[16px] font-semibold text-white">No titles match this filter</p>
            <p className="mt-1 text-[13px] text-white/48">
              Try another category or reset to All.
            </p>
            <button
              type="button"
              onClick={() => setActiveFilter('All')}
              className="mt-5 h-9 rounded-full bg-white px-4 text-[13px] font-semibold text-[#0A0A0B]"
            >
              Show All
            </button>
          </div>
        ) : (
          <div className="mt-7 grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 md:grid-cols-5 lg:grid-cols-7">
            {filtered.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" fluid />
            ))}
          </div>
        )}

        {/* Categories, at the bottom of the page (Kite 2.1 Movies / 2.2 TV Shows) */}
        <div className="mt-12">
          <CategoryRail
            categories={categories}
            subtitle={`Browse ${unit} by genre`}
            tab={tabForType(type)}
          />
        </div>
      </div>
    </div>
  );
}
