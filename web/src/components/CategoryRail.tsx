import { Link } from '@tanstack/react-router';
import type { Category, CategoryTab } from '@/lib/categories';
import { CategoryCard } from './CategoryCard';
import { MediaRail } from './MediaRail';

interface CategoryRailProps {
  categories: Category[];
  subtitle: string;
  /** `titles` on Collections (movies and series mixed), `split` elsewhere. */
  label?: 'titles' | 'split';
  /** On Movies / TV Shows: See All and the cards keep that type. */
  tab?: CategoryTab;
}

/** The "Categories" section: genre colour cards, largest genre first, wrapped in a grid. */
export function CategoryRail({ categories, subtitle, label, tab }: CategoryRailProps) {
  if (categories.length === 0) return null;
  return (
    <MediaRail
      grid
      title="Categories"
      subtitle={subtitle}
      seeAll={
        <Link
          to="/categories"
          search={tab && tab !== 'unwatched' ? { tab } : {}}
          className="text-[13px] font-medium text-white/50 transition hover:text-white"
        >
          See All
        </Link>
      }
    >
      {categories.map((category) => (
        <CategoryCard key={category.slug} category={category} label={label} tab={tab} fluid />
      ))}
    </MediaRail>
  );
}
