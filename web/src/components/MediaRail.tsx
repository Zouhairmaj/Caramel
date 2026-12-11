import { Link } from '@tanstack/react-router';
import type { ReactNode } from 'react';

interface MediaRailProps {
  title: string;
  subtitle?: string;
  seeAllTo?: '/' | '/movies' | '/shows' | '/collections';
  /** A custom "See All" link, for a target that needs search params. */
  seeAll?: ReactNode;
  /** Wrap the cards onto several lines (same columns as the poster grids) instead of scrolling. */
  grid?: boolean;
  children: ReactNode;
}

export function MediaRail({ title, subtitle, seeAllTo, seeAll, grid = false, children }: MediaRailProps) {
  return (
    <section className="w-full">
      <div className="mb-4 flex items-baseline justify-between">
        <div className="flex items-baseline gap-3">
          <h2 className="text-[19px] font-semibold tracking-[-0.02em] text-white">{title}</h2>
          {subtitle && <span className="text-[13px] text-white/45">{subtitle}</span>}
        </div>

        {seeAll}
        {!seeAll && seeAllTo && (
          <Link
            to={seeAllTo}
            className="text-[13px] font-medium text-white/50 transition hover:text-white"
          >
            See All
          </Link>
        )}
      </div>

      {grid ? (
        <div className="grid grid-cols-3 gap-x-3 gap-y-5 sm:gap-4 md:grid-cols-5 lg:grid-cols-7">
          {children}
        </div>
      ) : (
        <div className="no-scrollbar -mx-4 flex gap-4 overflow-x-auto px-4 pb-1 md:-mx-12 md:px-12">
          {children}
        </div>
      )}
    </section>
  );
}
