import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { POSTER_BLOCK_SIZE, posterBlocks } from './PosterGrid';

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
    // The grid has 2, 3, 5 or 7 columns (grid-cols-2 sm:3 md:5 lg:7).
    for (const columns of [2, 3, 5, 7]) {
      expect(POSTER_BLOCK_SIZE % columns).toBe(0);
    }
  });

  it('is the block size the stylesheet works the height of a block from', () => {
    const css = readFileSync(new URL('../styles/app.css', import.meta.url), 'utf8');
    expect(css).toContain(`--poster-rows: calc(${POSTER_BLOCK_SIZE} / var(--poster-cols));`);
  });
});
