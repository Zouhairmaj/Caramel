import { ArrowUpDown, ChevronDown, Plus, X } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useCollections, useMediaList } from '@/api/queries';
import type { Collection } from '@/api/types';
import { CollectionCard } from '@/components/CollectionCard';

export function CollectionsPage() {
  const { data: collections = [] } = useCollections();
  const { data: media = [] } = useMediaList();
  const [sortBy, setSortBy] = useState<'updated' | 'title'>('updated');
  const [customCollections, setCustomCollections] = useState<Collection[]>([]);
  const [createOpen, setCreateOpen] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newDescription, setNewDescription] = useState('');

  const mediaById = useMemo(() => new Map(media.map((m) => [m.id, m])), [media]);

  const allCollections = useMemo(() => {
    const merged = [...customCollections, ...collections];
    if (sortBy === 'title') {
      return [...merged].sort((a, b) => a.title.localeCompare(b.title));
    }
    return merged;
  }, [collections, customCollections, sortBy]);

  // Split into personal/curated ("My Collections") vs automatic ("Movie Collections")
  const myCollections = useMemo(
    () =>
      allCollections.filter(
        (c) =>
          c.id.startsWith('custom-') ||
          c.id.includes('essentials') ||
          c.id.includes('watchlist') ||
          c.id.includes('apple'),
      ),
    [allCollections],
  );

  const autoCollections = useMemo(
    () => allCollections.filter((c) => !myCollections.some((mc) => mc.id === c.id)),
    [allCollections, myCollections],
  );

  const handleCreate = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newTitle.trim()) return;
    const created: Collection = {
      id: `custom-${Date.now()}`,
      title: newTitle.trim(),
      subtitle: 'Custom Collection',
      description: newDescription.trim() || 'Hand-picked titles from your library.',
      itemIds: media.slice(0, 3).map((m) => m.id),
      art: {
        base: '#121318',
        mid: '#232530',
        highlight: '#F0A04B',
        horizon: '#F0A04B',
        motif: 'horizon',
      },
    };
    setCustomCollections((prev) => [created, ...prev]);
    setNewTitle('');
    setNewDescription('');
    setCreateOpen(false);
  };

  return (
    <div className="min-h-screen bg-[#0A0A0B] pt-[104px] pb-20">
      <div className="mx-auto w-full max-w-[1440px] px-6 md:px-12">
        {/* Header Row — exact Kite 4.1 Grid */}
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 className="text-[32px] leading-tight font-bold tracking-[-0.8px] text-white">
              Collections
            </h1>
            <p className="mt-1 text-[14px] text-white/48">
              {allCollections.length} {allCollections.length === 1 ? 'collection' : 'collections'}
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
                <option value="updated" className="bg-[#141416] text-white">
                  Recently Updated
                </option>
                <option value="title" className="bg-[#141416] text-white">
                  Title A–Z
                </option>
              </select>
              <ChevronDown className="pointer-events-none absolute right-3.5 h-3.5 w-3.5 text-white/55" />
            </label>

            <button
              type="button"
              onClick={() => setCreateOpen(true)}
              className="flex h-[38px] items-center gap-1.5 rounded-[19px] bg-white px-4 text-[13px] font-semibold text-[#0A0A0B] transition hover:bg-white/90"
            >
              <Plus className="h-4 w-4" strokeWidth={2.4} />
              <span>New Collection</span>
            </button>
          </div>
        </div>

        {/* Section 1: My Collections */}
        <section className="mt-9">
          <div className="mb-4 flex items-baseline gap-2.5">
            <h2 className="text-[18px] font-semibold tracking-[-0.02em] text-white">
              My Collections
            </h2>
            <span className="text-[13px] text-white/42">{myCollections.length}</span>
          </div>

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
            {myCollections.map((collection) => {
              const colItems = collection.itemIds
                .map((id) => mediaById.get(id))
                .filter((m): m is NonNullable<typeof m> => Boolean(m));
              return (
                <CollectionCard key={collection.id} collection={collection} items={colItems} />
              );
            })}

            {/* Dashed New Collection Tile (exact Kite 4.1) */}
            <button
              type="button"
              onClick={() => setCreateOpen(true)}
              className="group block w-full text-left"
            >
              <div className="flex h-[176px] w-full items-center justify-center rounded-[14px] border border-dashed border-white/15 bg-white/[0.02] transition group-hover:border-white/30 group-hover:bg-white/[0.04]">
                <span className="flex h-11 w-11 items-center justify-center rounded-full bg-white/[0.08] text-white/75 transition group-hover:bg-white/[0.14] group-hover:text-white">
                  <Plus className="h-5 w-5" />
                </span>
              </div>
              <div className="mt-2.5">
                <p className="text-[15px] font-semibold text-white/75 group-hover:text-white">
                  New Collection
                </p>
                <p className="mt-0.5 text-[12px] text-white/42">Group titles your way</p>
              </div>
            </button>
          </div>
        </section>

        {/* Section 2: Movie Collections */}
        {autoCollections.length > 0 && (
          <section className="mt-12">
            <div className="mb-4 flex items-baseline gap-3">
              <h2 className="text-[18px] font-semibold tracking-[-0.02em] text-white">
                Movie Collections
              </h2>
              <span className="text-[13px] text-white/42">
                Created automatically from your library
              </span>
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
              {autoCollections.map((collection) => {
                const colItems = collection.itemIds
                  .map((id) => mediaById.get(id))
                  .filter((m): m is NonNullable<typeof m> => Boolean(m));
                return (
                  <CollectionCard key={collection.id} collection={collection} items={colItems} />
                );
              })}
            </div>
          </section>
        )}
      </div>

      {/* New Collection Modal (Kite 4.4 New) */}
      {createOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#0A0A0B]/75 px-4 backdrop-blur-md"
          onClick={() => setCreateOpen(false)}
        >
          <div
            className="kite-glass-modal w-full max-w-[440px] rounded-[22px] p-6"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <h2 className="text-[18px] font-semibold text-white">New Collection</h2>
              <button
                type="button"
                onClick={() => setCreateOpen(false)}
                className="flex h-8 w-8 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <form onSubmit={handleCreate} className="mt-5 space-y-4">
              <div>
                <label className="block text-[12px] font-medium text-white/52">Name</label>
                <input
                  type="text"
                  required
                  value={newTitle}
                  onChange={(e) => setNewTitle(e.target.value)}
                  placeholder="Weekend Watchlist"
                  className="mt-1.5 h-[44px] w-full rounded-[12px] border border-white/10 bg-white/[0.06] px-4 text-[14px] text-white placeholder:text-white/30 focus:border-[#F0A04B]/60"
                />
              </div>

              <div>
                <label className="block text-[12px] font-medium text-white/52">
                  Description (optional)
                </label>
                <textarea
                  rows={3}
                  value={newDescription}
                  onChange={(e) => setNewDescription(e.target.value)}
                  placeholder="Films and shows for movie night…"
                  className="mt-1.5 w-full rounded-[12px] border border-white/10 bg-white/[0.06] p-3.5 text-[14px] text-white placeholder:text-white/30 focus:border-[#F0A04B]/60"
                />
              </div>

              <div className="flex justify-end gap-2.5 pt-2">
                <button
                  type="button"
                  onClick={() => setCreateOpen(false)}
                  className="h-10 rounded-full border border-white/12 px-4 text-[13px] font-medium text-white/80 hover:bg-white/10"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="h-10 rounded-full bg-white px-5 text-[13px] font-semibold text-[#0A0A0B] hover:bg-white/90"
                >
                  Create
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  );
}
