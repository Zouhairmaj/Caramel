import { useState } from 'react';
import type { WallPoster } from '@/api/types';

/**
 * Posters per column (Kite « Onboarding », option C), plus a 5th column so the top
 * right corner of wide screens is not left empty: 30 posters.
 */
const PER_COLUMN = 6;
const COLUMNS = 5;
/** Kite offsets: the columns start at different heights. */
const COLUMN_OFFSETS = [60, -80, 20, -140, -40];
/**
 * Slots of the fixed titles (column, row), the ones visible first (Kite option C):
 * Dune and Blade Runner 2049 in column 2, The Odyssey and Sinners in column 3, Widow's Bay
 * and Spider-Noir in column 4.
 */
const FIXED_SLOTS: [number, number][] = [
  [1, 1],
  [1, 2],
  [2, 2],
  [2, 1],
  [3, 1],
  [3, 2],
];

/** Cards in Caramel colours, shown without TMDB (no key, no Internet) or while loading. */
const FALLBACK_FILLS = [
  'linear-gradient(160deg, #E25B13 0%, #8A3208 100%)',
  'linear-gradient(160deg, #2E231D 0%, #1C1613 100%)',
  'linear-gradient(160deg, #F0854C 0%, #B5470E 100%)',
  'linear-gradient(160deg, #3A2A20 0%, #241D19 100%)',
  'linear-gradient(160deg, #C2551A 0%, #5A2410 100%)',
  'linear-gradient(160deg, #241D19 0%, #171210 100%)',
];

type Slot = WallPoster | null;

/**
 * Places the posters in 5 × 6 slots: fixed titles in their slots, then the year's titles
 * in order, empty slots left for Caramel cards.
 */
export function layoutPosterWall(posters: WallPoster[]): Slot[][] {
  const grid: Slot[][] = Array.from({ length: COLUMNS }, () =>
    Array.from({ length: PER_COLUMN }, () => null),
  );
  const fixed = posters.filter((p) => p.fixed);
  const others = posters.filter((p) => !p.fixed);
  fixed.slice(0, FIXED_SLOTS.length).forEach((poster, i) => {
    const [col, row] = FIXED_SLOTS[i];
    grid[col][row] = poster;
  });
  let next = 0;
  for (let col = 0; col < COLUMNS; col += 1) {
    for (let row = 0; row < PER_COLUMN; row += 1) {
      if (grid[col][row] === null && next < others.length) {
        grid[col][row] = others[next];
        next += 1;
      }
    }
  }
  return grid;
}

function PosterCard({ poster, fill }: { poster: Slot; fill: string }) {
  const [broken, setBroken] = useState(false);
  const [loaded, setLoaded] = useState(false);
  return (
    <div
      className="relative h-[285px] w-[190px] shrink-0 overflow-hidden rounded-[10px]"
      style={{ backgroundImage: fill }}
    >
      {poster && !broken && (
        <img
          src={poster.url}
          alt=""
          draggable={false}
          decoding="async"
          onLoad={() => setLoaded(true)}
          onError={() => setBroken(true)}
          className={`absolute inset-0 h-full w-full object-cover transition-opacity duration-700 ease-out motion-reduce:transition-none ${
            loaded ? 'opacity-100' : 'opacity-0'
          }`}
        />
      )}
    </div>
  );
}

/**
 * Welcome screen poster wall: 5 tilted columns of 6 posters that scroll slowly in a loop,
 * neighbouring columns in opposite directions (pure CSS, still with reduced motion).
 */
export function PosterWall({ posters }: { posters: WallPoster[] }) {
  const grid = layoutPosterWall(posters);
  return (
    <div
      aria-hidden="true"
      className="pointer-events-none absolute flex h-[1300px] w-[1098px] gap-[18px] select-none"
      style={{
        left: 'calc(50% - 20px)',
        top: 'calc(50% - 620px)',
        transform: 'rotate(-8deg)',
        opacity: 0.9,
      }}
    >
      {grid.map((column, col) => (
        <div
          key={col}
          className="w-[190px] shrink-0"
          style={{ marginTop: `${COLUMN_OFFSETS[col]}px` }}
        >
          <div
            className={col % 2 === 0 ? 'caramel-wall-up' : 'caramel-wall-down'}
            style={{ ['--wall-duration' as string]: `${150 + col * 12}s` }}
          >
            {/* Twice the same posters: the loop moves by exactly one copy. */}
            {[0, 1].map((copy) =>
              column.map((poster, row) => (
                <div key={`${copy}-${row}`} className="pb-[18px]">
                  <PosterCard
                    poster={poster}
                    fill={FALLBACK_FILLS[(col * 2 + row * 3) % FALLBACK_FILLS.length]}
                  />
                </div>
              )),
            )}
          </div>
        </div>
      ))}
    </div>
  );
}
