import { describe, expect, it } from 'vitest';
import type { WallPoster } from '@/api/types';
import { layoutPosterWall } from './PosterWall';

const poster = (title: string, fixed = false): WallPoster => ({
  title,
  url: `/api/v1/onboarding/posters/${title}.jpg`,
  fixed,
});

describe('layoutPosterWall', () => {
  it('puts the 6 fixed titles in their visible slots and fills 24 slots', () => {
    const fixed = ['Dune', 'Blade Runner 2049', 'Sinners', 'The Odyssey', "Widow's Bay", 'Spider-Noir'];
    const year = Array.from({ length: 18 }, (_, i) => poster(`Y${i}`));
    const grid = layoutPosterWall([...fixed.map((t) => poster(t, true)), ...year]);

    expect(grid).toHaveLength(4);
    expect(grid.every((col) => col.length === 6)).toBe(true);
    expect(grid[1][1]?.title).toBe('Dune');
    expect(grid[1][2]?.title).toBe('Blade Runner 2049');
    expect(grid[2][1]?.title).toBe('The Odyssey');
    expect(grid[2][2]?.title).toBe('Sinners');
    expect(grid[3][1]?.title).toBe("Widow's Bay");
    expect(grid[3][2]?.title).toBe('Spider-Noir');
    const titles = grid.flat().map((p) => p?.title);
    expect(titles.filter(Boolean)).toHaveLength(24);
    expect(new Set(titles).size).toBe(24);
  });

  it('leaves empty slots for Caramel cards when posters are missing', () => {
    expect(layoutPosterWall([]).flat().every((slot) => slot === null)).toBe(true);
    const grid = layoutPosterWall([poster('A'), poster('B')]);
    expect(grid[0][0]?.title).toBe('A');
    expect(grid[0][1]?.title).toBe('B');
    expect(grid.flat().filter(Boolean)).toHaveLength(2);
  });
});
