import { ArrowUpDown, ChevronDown } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import { CategoryRail } from '@/components/CategoryRail';
import { CollectionCard } from '@/components/CollectionCard';
import { buildCategories } from '@/lib/categories';

export function CollectionsPage() {
  const { data: collections = [], isPending, isError, refetch } = useCollections();
  const { data: media = [] } = useMediaList();
  const [sortBy, setSortBy] = useState<'updated' | 'title'>('updated');

  const mediaById = useMemo(() => new Map(media.map((m) => [m.id, m])), [media]);
  // Genres of the whole library, movies and series mixed, largest first.
  const categories = useMemo(() => buildCategories(media), [media]);

  const sortedCollections = useMemo(() => {
    if (sortBy === 'title') {
      return [...collections].sort((a, b) => a.title.localeCompare(b.title));
    }
    // Newest first; ISO 8601 timestamps sort lexically. Collections without one keep server order.
    return [...collections].sort((a, b) => (b.updatedAt ?? '').localeCompare(a.updatedAt ?? ''));
  }, [collections, sortBy]);

  return (
    <div className="min-h-screen bg-[#141110] pt-[152px] md:pt-[104px] pb-20">
      <div className="w-full px-6 md:px-12">
        {/* Header Row — exact Kite 4.1 Grid */}
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 className="text-[32px] leading-tight font-bold tracking-[-0.8px] text-white">
              Collections
            </h1>
            <p className="mt-1 text-[14px] text-white/48">
              {collections.length} {collections.length === 1 ? 'collection' : 'collections'}
            </p>
          </div>

          <div className="flex items-center gap-3">
            <label className="relative flex h-[38px] items-center gap-2 rounded-[19px] border border-white/10 bg-white/[0.05] px-4 text-[13px] font-medium text-white/90 transition hover:bg-white/[0.09]">
              <ArrowUpDown className="h-3.5 w-3.5 text-white/55" />
              <select
                value={sortBy}
                onChange={(e) => setSortBy(e.target.value as 'updated' | 'title')}
                aria-label="Sort collections"
                className="cursor-pointer appearance-none bg-transparent pr-5 text-[13px] font-medium text-white"
              >
                <option value="updated" className="bg-[#1E1916] text-white">
                  Recently Updated
                </option>
                <option value="title" className="bg-[#1E1916] text-white">
                  Title A–Z
                </option>
              </select>
              <ChevronDown className="pointer-events-none absolute right-3.5 h-3.5 w-3.5 text-white/55" />
            </label>
          </div>
        </div>

        {/* Movie Collections, built by the server from .nfo <set> and TMDB metadata */}
        <section className="mt-9">
          <div className="mb-4 flex items-baseline gap-3">
            <h2 className="text-[18px] font-semibold tracking-[-0.02em] text-white">
              Movie Collections
            </h2>
            <span className="text-[13px] text-white/42">
              Created automatically from your library
            </span>
          </div>

          {isError ? (
            <div className="flex flex-col items-center gap-4 rounded-[14px] border border-dashed border-white/15 bg-white/[0.02] px-6 py-10 text-center">
              <p className="text-[14px] text-white/55">Couldn&apos;t reach the Caramel server.</p>
              <button
                type="button"
                onClick={() => void refetch()}
                className="h-10 rounded-full border border-white/12 px-5 text-[13px] font-medium text-white/80 hover:bg-white/10"
              >
                Try again
              </button>
            </div>
          ) : sortedCollections.length > 0 ? (
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
              {sortedCollections.map((collection) => {
                const colItems = collection.itemIds
                  .map((id) => mediaById.get(id))
                  .filter((m): m is NonNullable<typeof m> => Boolean(m));
                return (
                  <CollectionCard key={collection.id} collection={collection} items={colItems} />
                );
              })}
            </div>
          ) : (
            !isPending && (
              <p className="rounded-[14px] border border-dashed border-white/15 bg-white/[0.02] px-6 py-10 text-center text-[14px] text-white/55">
                No collections yet. Caramel groups films into collections when their metadata names
                one (a TMDB collection or an .nfo &lt;set&gt;).
              </p>
            )
          )}
        </section>

        {/* Categories, last section of the page */}
        <div className="mt-12">
          <CategoryRail categories={categories} subtitle="Genres from your library" label="titles" />
        </div>
      </div>
    </div>
  );
}
