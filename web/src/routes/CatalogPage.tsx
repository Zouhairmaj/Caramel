import { ArrowUpDown } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useMediaList } from '@/api/queries';
import type { MediaType } from '@/api/types';
import { PosterCard } from '@/components/MediaCard';

interface CatalogPageProps {
  type: MediaType;
}

type SortKey = 'recent' | 'title' | 'year' | 'score';
type FormatFilter = 'All' | '4K' | 'Dolby Vision' | 'HDR10' | 'HEVC' | 'AV1';

const FORMAT_FILTERS: FormatFilter[] = ['All', '4K', 'Dolby Vision', 'HDR10', 'HEVC', 'AV1'];

export function CatalogPage({ type }: CatalogPageProps) {
  const { data: items = [], isLoading } = useMediaList(type);
  const [selectedGenre, setSelectedGenre] = useState<string>('All');
  const [selectedFormat, setSelectedFormat] = useState<FormatFilter>('All');
  const [sortBy, setSortBy] = useState<SortKey>('recent');

  const genres = useMemo(() => {
    const set = new Set<string>();
    for (const item of items) {
      for (const genre of item.genres) {
        set.add(genre);
      }
    }
    return ['All', ...Array.from(set).sort()];
  }, [items]);

  const filtered = useMemo(() => {
    const list = items.filter((item) => {
      const genreOk = selectedGenre === 'All' || item.genres.includes(selectedGenre);
      const formatOk =
        selectedFormat === 'All' ||
        item.specs.resolution === selectedFormat ||
        item.specs.hdr === selectedFormat ||
        item.specs.videoCodec === selectedFormat;
      return genreOk && formatOk;
    });

    return [...list].sort((a, b) => {
      if (sortBy === 'title') return a.title.localeCompare(b.title);
      if (sortBy === 'year') return b.year - a.year;
      if (sortBy === 'score') return b.score - a.score;
      return new Date(b.addedAt).getTime() - new Date(a.addedAt).getTime();
    });
  }, [items, selectedGenre, selectedFormat, sortBy]);

  const title = type === 'movie' ? 'Movies' : 'TV Shows';

  return (
    <div className="min-h-screen bg-[#0A0A0B] pt-24 pb-24">
      <div className="mx-auto max-w-[1600px] px-6 sm:px-10 lg:px-14">
        {/* Header & Sort */}
        <div className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
          <div>
            <h1 className="text-3xl font-semibold tracking-tight text-white sm:text-4xl">
              {title}
            </h1>
            <p className="mt-1 text-sm text-white/50">
              {filtered.length} {filtered.length === 1 ? 'title' : 'titles'} ready for Direct Play
            </p>
          </div>

          <div className="flex items-center gap-2 self-start sm:self-auto">
            <ArrowUpDown className="h-4 w-4 text-white/45" />
            <label htmlFor="catalog-sort" className="sr-only">
              Sort by
            </label>
            <select
              id="catalog-sort"
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as SortKey)}
              className="rounded-full border border-white/10 bg-[#141416] px-4 py-2 text-xs font-medium text-white/85 transition hover:border-white/20"
            >
              <option value="recent">Recently Added</option>
              <option value="title">Title (A–Z)</option>
              <option value="year">Release Year</option>
              <option value="score">Highest Rated</option>
            </select>
          </div>
        </div>

        {/* Filter Pills: Genres + Codec/Format */}
        <div className="mt-6 flex flex-col gap-3">
          <div className="no-scrollbar flex items-center gap-2 overflow-x-auto pb-1">
            {genres.map((genre) => {
              const active = selectedGenre === genre;
              return (
                <button
                  key={genre}
                  type="button"
                  onClick={() => setSelectedGenre(genre)}
                  className={`shrink-0 rounded-full border px-3.5 py-1.5 text-xs font-medium transition ${
                    active
                      ? 'border-white bg-white text-[#0A0A0B]'
                      : 'border-white/10 bg-white/[0.04] text-white/70 hover:border-white/20 hover:text-white'
                  }`}
                >
                  {genre}
                </button>
              );
            })}
          </div>

          <div className="no-scrollbar flex items-center gap-2 overflow-x-auto pb-1">
            <span className="mr-1 text-[11px] font-medium tracking-wider text-white/40 uppercase">
              Format
            </span>
            {FORMAT_FILTERS.map((fmt) => {
              const active = selectedFormat === fmt;
              return (
                <button
                  key={fmt}
                  type="button"
                  onClick={() => setSelectedFormat(fmt)}
                  className={`shrink-0 rounded-full border px-3 py-1 text-xs font-medium transition ${
                    active
                      ? 'border-[#F0A04B]/45 bg-[#F0A04B]/15 text-[#F0A04B]'
                      : 'border-white/10 bg-white/[0.03] text-white/60 hover:border-white/20 hover:text-white/85'
                  }`}
                >
                  {fmt}
                </button>
              );
            })}
          </div>
        </div>

        {/* Responsive Poster Grid */}
        {isLoading ? (
          <div className="mt-10 grid grid-cols-2 gap-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
            {Array.from({ length: 6 }).map((_, idx) => (
              <div
                key={idx}
                className="aspect-[2/3] animate-pulse rounded-xl bg-white/[0.05]"
              />
            ))}
          </div>
        ) : filtered.length === 0 ? (
          <div className="mt-16 rounded-2xl border border-white/[0.08] bg-[#141416] p-12 text-center">
            <p className="text-base font-medium text-white/85">No titles match these filters</p>
            <p className="mt-1 text-sm text-white/50">
              Reset your genre or format filter to see all {title.toLowerCase()}.
            </p>
            <button
              type="button"
              onClick={() => {
                setSelectedGenre('All');
                setSelectedFormat('All');
              }}
              className="mt-5 rounded-full border border-white/15 bg-white/[0.06] px-5 py-2 text-xs font-medium text-white transition hover:bg-white/12"
            >
              Reset Filters
            </button>
          </div>
        ) : (
          <div className="mt-8 grid grid-cols-2 gap-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
            {filtered.map((item) => (
              <PosterCard key={item.id} item={item} />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
