import { Link, useSearch } from '@tanstack/react-router';
import { useMemo } from 'react';
import { useMediaList } from '@/api/queries';
import { CategoryCard } from '@/components/CategoryCard';
import { type CategoryTab, buildCategories } from '@/lib/categories';

type ListTab = Exclude<CategoryTab, 'unwatched'>;

/** Every category of the library (Kite "1.6 Categories — All"). */
export function CategoriesPage() {
  const { tab } = useSearch({ strict: false }) as { tab?: ListTab };
  const { data: media = [], isLoading } = useMediaList();

  const all = useMemo(() => buildCategories(media), [media]);
  const movies = useMemo(() => buildCategories(media.filter((m) => m.type === 'movie')), [media]);
  const shows = useMemo(() => buildCategories(media.filter((m) => m.type === 'show')), [media]);
  const shown = tab === 'movies' ? movies : tab === 'shows' ? shows : all;

  const tabs: { key: ListTab | undefined; label: string; count: number }[] = [
    { key: undefined, label: 'All', count: all.length },
    { key: 'movies', label: 'Movies', count: movies.length },
    { key: 'shows', label: 'Series', count: shows.length },
  ];

  return (
    <div className="min-h-screen bg-[#141110] pt-[156px] md:pt-[108px] pb-[72px]">
      <div className="w-full px-6 md:px-12">
        <div className="mb-8 flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 className="text-[36px] leading-tight font-extrabold tracking-[-0.02em] text-white">
              Categories
            </h1>
            <p className="mt-2 text-[15px] text-white/50">
              Movies and series together, the biggest genres first.
            </p>
          </div>

          <div className="flex gap-2">
            {tabs.map(({ key, label, count }) => {
              const active = tab === key;
              return (
                <Link
                  key={label}
                  to="/categories"
                  search={key ? { tab: key } : {}}
                  replace
                  className={`flex h-9 items-center gap-2 rounded-[18px] border px-4 text-[14px] font-semibold whitespace-nowrap transition ${
                    active
                      ? 'border-white bg-white text-[#141110]'
                      : 'border-white/10 bg-white/[0.06] text-white hover:bg-white/[0.1]'
                  }`}
                >
                  {label}
                  <span className={`font-medium ${active ? 'text-[#141110]/55' : 'text-white/45'}`}>
                    {count}
                  </span>
                </Link>
              );
            })}
          </div>
        </div>

        {isLoading && media.length === 0 ? (
          <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-5 lg:grid-cols-7">
            {Array.from({ length: 14 }).map((_, i) => (
              <div
                key={i}
                className="squircle squircle-card h-[220px] animate-pulse bg-white/[0.05]"
              />
            ))}
          </div>
        ) : shown.length === 0 ? (
          <div className="mt-20 text-center">
            <p className="text-[16px] font-semibold text-white">No categories yet</p>
            <p className="mx-auto mt-1 max-w-[420px] text-[13px] text-white/48">
              Categories come from the genres of your titles. They appear once Caramel has
              matched your library.
            </p>
          </div>
        ) : (
          <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-5 lg:grid-cols-7">
            {shown.map((category) => (
              <CategoryCard key={category.slug} category={category} tab={tab} fluid />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
