import { describe, expect, it } from 'vitest';
import { POSTER_BLOCK_SIZE, POSTER_GRID_CLASSES, posterBlocks } from './PosterGrid';

describe('posterBlocks', () => {
  it('cuts a list into full blocks and keeps the rest in a last one', () => {
    const items = Array.from({ length: 2 * POSTER_BLOCK_SIZE + 30 }, (_, i) => i);
    const blocks = posterBlocks(items);
    expect(blocks.map((block) => block.length)).toEqual([POSTER_BLOCK_SIZE, POSTER_BLOCK_SIZE, 30]);
    expect(blocks.flat()).toEqual(items);
  });

  it('gives nothing for an empty list and one block for a short one', () => {
    expect(posterBlocks([])).toEqual([]);
    expect(posterBlocks([1, 2, 3])).toEqual([[1, 2, 3]]);
  });

  it('ends every full block on a full row, whatever the number of columns', () => {
    // The column counts come from the classes of the grid itself (grid-cols-2 sm:… lg:grid-cols-7).
    const columns = [...POSTER_GRID_CLASSES.matchAll(/grid-cols-(\d+)/g)].map((m) => Number(m[1]));
    expect(columns).toEqual([2, 3, 5, 7]);
    for (const count of columns) {
      expect(POSTER_BLOCK_SIZE % count).toBe(0);
    }
  });
});
