import { Link } from '@tanstack/react-router';
import type { Category, CategoryTab } from '@/lib/categories';
import { CategoryCard } from './CategoryCard';
import { MediaRail } from './MediaRail';

interface CategoryRailProps {
  categories: Category[];
  subtitle: string;
  /** `titles` on Home and Collections (movies and series mixed), `split` elsewhere. */
  label?: 'titles' | 'split';
  /** Optional: See All and the cards keep that type (movies or series only). */
  tab?: CategoryTab;
  /** `grid` wraps the cards onto several lines (Collections); `row` scrolls sideways (Home). */
  layout?: 'grid' | 'row';
}

/** The "Categories" section: genre colour cards, largest genre first. */
export function CategoryRail({ categories, subtitle, label, tab, layout = 'grid' }: CategoryRailProps) {
  if (categories.length === 0) return null;
  return (
    <MediaRail
      grid={layout === 'grid'}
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
        <CategoryCard key={category.slug} category={category} label={label} tab={tab} fluid={layout === 'grid'} />
      ))}
    </MediaRail>
  );
}
