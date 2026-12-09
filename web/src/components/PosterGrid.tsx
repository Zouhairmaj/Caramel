import { type CSSProperties, useEffect, useMemo, useRef } from 'react';
import type { MediaItem } from '@/api/types';
import { MediaCard } from './MediaCard';

/**
 * Cards per block. A multiple of 2, 3, 5 and 7 (the grid's column counts), so a full block
 * always ends on a full row and the blocks read as one continuous grid at every width.
 */
export const POSTER_BLOCK_SIZE = 210;

/** The grid of one block. The stylesheet (`.poster-grid`) counts the same columns at the same widths. */
export const POSTER_GRID_CLASSES =
  'grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 md:grid-cols-5 lg:grid-cols-7';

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
  const grid = useRef<HTMLDivElement>(null);

  // A block that was on screen once keeps the height it had then while it is away, whatever
  // the stylesheet says (the browser remembers it). After the window is resized or the tablet
  // turned, that height is the one of the old width: the page would be too short or too long
  // until every block has been scrolled to again. So when the width of the grid changes, every
  // block is laid out once at the new width, which makes the browser forget the old heights.
  useEffect(() => {
    const element = grid.current;
    if (!element || typeof ResizeObserver === 'undefined') return;
    let width = element.clientWidth;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const observer = new ResizeObserver(() => {
      if (element.clientWidth === width) return;
      width = element.clientWidth;
      clearTimeout(timer);
      // Once the resize has settled, not at every step of it.
      timer = setTimeout(() => {
        const laidOut = element.querySelectorAll<HTMLElement>('.poster-block');
        for (const block of laidOut) block.style.contentVisibility = 'visible';
        void element.offsetHeight;
        for (const block of laidOut) block.style.contentVisibility = '';
      }, 150);
    });
    observer.observe(element);
    return () => {
      clearTimeout(timer);
      observer.disconnect();
    };
  }, []);

  return (
    <div
      ref={grid}
      className={['poster-grid flex flex-col gap-7', className].filter(Boolean).join(' ')}
      // The stylesheet works the height of a block out of its number of cards.
      style={{ '--poster-block': POSTER_BLOCK_SIZE } as CSSProperties}
    >
      {blocks.map((block, index) => (
        <div
          key={index}
          className={
            block.length === POSTER_BLOCK_SIZE
              ? `${POSTER_GRID_CLASSES} poster-block`
              : POSTER_GRID_CLASSES
          }
        >
          {block.map((item) => (
            <MediaCard key={item.id} item={item} variant="poster" fluid />
          ))}
        </div>
      ))}
    </div>
  );
}
