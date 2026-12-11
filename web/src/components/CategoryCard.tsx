import { Link } from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import {
  type Category,
  type CategoryTab,
  categoryCountLabel,
  categoryTitlesLabel,
} from '@/lib/categories';
import { getMediaPosterUrl } from '@/lib/viewModel';

interface CategoryCardProps {
  category: Category;
  /** `titles`: "87 titles" (Collections). `split`: "31 movies · 14 series". */
  label?: 'titles' | 'split';
  /** Tab to open on the category page (Movies / TV Shows pages keep their type). */
  tab?: CategoryTab;
  /** Fill the grid cell instead of the fixed rail width. */
  fluid?: boolean;
}

/**
 * Colour card of a genre (Kite "Card — <genre>"): the genre colour, the poster of its best
 * rated title tilted and tinted in that colour, the name and the number of titles.
 */
export function CategoryCard({ category, label = 'split', tab, fluid = false }: CategoryCardProps) {
  const posterUrl = getMediaPosterUrl(category.top);
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [posterUrl]);

  return (
    <Link
      to="/categories/$slug"
      params={{ slug: category.slug }}
      search={tab ? { tab } : {}}
      aria-label={`${category.name}, ${categoryCountLabel(category)}`}
      className={`group block ${fluid ? 'w-full' : 'w-[168px] shrink-0'}`}
    >
      <div
        className="squircle squircle-card relative isolate flex h-[220px] w-full flex-col justify-end overflow-hidden py-[14px] pr-[14px] pl-4 transition-transform duration-300 group-hover:scale-[1.02]"
        style={{ backgroundColor: category.color }}
      >
        {posterUrl && !failed && (
          <img
            src={posterUrl}
            alt=""
            loading="lazy"
            decoding="async"
            onError={() => setFailed(true)}
            className="pointer-events-none absolute top-[-10px] left-[17%] aspect-[2/3] w-[94%] max-w-none rotate-[8deg] object-cover opacity-45 mix-blend-luminosity"
          />
        )}
        <div className="pointer-events-none absolute inset-0 bg-[linear-gradient(180deg,rgba(20,17,16,0)_30%,rgba(20,17,16,0.78)_100%)]" />
        <p className="relative text-[18px] leading-[1.1] break-words hyphens-auto sm:text-[21px] font-extrabold tracking-[-0.01em] text-white">
          {category.name}
        </p>
        <p className="relative mt-1.5 truncate text-[12px] text-white/72">
          {label === 'titles' ? categoryTitlesLabel(category) : categoryCountLabel(category)}
        </p>
      </div>
    </Link>
  );
}
