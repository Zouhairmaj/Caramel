import { type CSSProperties, useMemo } from 'react';
import type { MediaItem } from '@/api/types';
import { MediaCard } from './MediaCard';

/**
 * Cards per block. A multiple of 2, 3, 5 and 7 (the grid's column counts), so a full block
 * always ends on a full row and the blocks read as one continuous grid at every width.
 */
export const POSTER_BLOCK_SIZE = 210;

const GRID = 'grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 md:grid-cols-5 lg:grid-cols-7';

/** Cuts the list into full blocks, the rest in a last shorter one. */
export function posterBlocks<T>(items: T[], size: number = POSTER_BLOCK_SIZE): T[][] {
  const blocks: T[][] = [];
  for (let start = 0; start < items.length; start += size) {
    blocks.push(items.slice(start, start + size));
  }
  return blocks;
}

interface PosterGridProps {
  items: MediaItem[];
  className?: string;
}

/**
 * The poster grid of a whole list (Movies, Series, a category).
 *
 * A library can hold thousands of titles. The grid is cut into blocks, and the browser
 * leaves the blocks far from the screen alone (see `.poster-block` in app.css): it lays out
 * and paints the block being looked at, not the whole library, when the page opens and when
 * the sort order or the filter changes. Every title stays in the page, so the scroll bar,
 * "find in page" and the keyboard work as before.
 */
export function PosterGrid({ items, className = '' }: PosterGridProps) {
  const blocks = useMemo(() => posterBlocks(items), [items]);
  return (
    <div
      className={`poster-grid flex flex-col gap-7 ${className}`}
      // The stylesheet works the height of a block out of its number of cards.
      style={{ '--poster-block': POSTER_BLOCK_SIZE } as CSSProperties}
    >
      {blocks.map((block, index) => (
        <div
          key={index}
          className={`${GRID} ${block.length === POSTER_BLOCK_SIZE ? 'poster-block' : ''}`}
        >
          {block.map((item) => (
            <MediaCard key={item.id} item={item} variant="poster" fluid />
          ))}
        </div>
      ))}
    </div>
  );
}
