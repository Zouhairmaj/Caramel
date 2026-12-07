import { Link } from '@tanstack/react-router';
import type { ReactNode } from 'react';

interface MediaRailProps {
  title: string;
  subtitle?: string;
  seeAllTo?: '/' | '/movies' | '/shows' | '/collections';
  /** A custom "See All" link, for a target that needs search params. */
  seeAll?: ReactNode;
  children: ReactNode;
}

export function MediaRail({ title, subtitle, seeAllTo, seeAll, children }: MediaRailProps) {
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

      <div className="no-scrollbar -mx-6 flex gap-4 overflow-x-auto px-6 pb-1 md:-mx-12 md:px-12">
        {children}
      </div>
    </section>
  );
}
